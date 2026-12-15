//! Peloton: workouts, their second-by-second metrics, and the classes they
//! followed.

use std::collections::BTreeMap;
use std::future::Future;

use fitcoach_store::{Content, RawError, RawStore, Source};
use jiff::Timestamp;
use serde_json::Value;
use spinstack::ids::{RideId, WorkoutId};
use spinstack::{Client, Error};

use crate::run::{Halt, Options, ReadError, Report, Run, list, utc_day};

/// Puts each workout's class and instructor in the same answer.
const JOINS: (&str, &str) = ("joins", "ride,ride.instructor");
const PAGE: &str = "50";
/// A server that always promises another page must not keep us busy for ever.
const MOST_PAGES: u32 = 1_000;

/// Something to read from Peloton. The member's profile is not among them:
/// its answer can hold tokens for other services.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PelotonAsk {
    /// A page of the member's workouts, newest first.
    Workouts(u32),
    /// One of the member's workouts.
    Workout(WorkoutId),
    /// Its metrics, every second.
    Graph(WorkoutId),
    /// A class: its segments, cues and targets.
    Class(RideId),
}

/// Peloton, or a stand-in for tests.
pub trait Peloton {
    /// Reads one thing.
    fn read(&self, ask: PelotonAsk) -> impl Future<Output = Result<Content, ReadError>>;
}

// Plain JSON, not spinstack's types: those can change how a number is
// written (ADR-0001 §4).
impl Peloton for Client {
    async fn read(&self, ask: PelotonAsk) -> Result<Content, ReadError> {
        let json = match ask {
            PelotonAsk::Workouts(page) => {
                let path = format!("/api/user/{}/workouts", self.user_id().await?);
                let page = page.to_string();
                let query = [JOINS, ("page", page.as_str()), ("limit", PAGE)];
                self.get_json(&path, &query).await
            }
            PelotonAsk::Workout(id) => self.get_json(&format!("/api/workout/{id}"), &[JOINS]).await,
            PelotonAsk::Graph(id) => {
                let path = format!("/api/workout/{id}/performance_graph");
                self.get_json(&path, &[("every_n", "1")]).await
            }
            PelotonAsk::Class(id) => self.get_json(&format!("/api/ride/{id}/details"), &[]).await,
        };
        Ok(Content::Json(json?))
    }
}

impl From<Error> for ReadError {
    fn from(err: Error) -> Self {
        match err {
            Error::NotFound => Self::NotFound,
            Error::RateLimited { .. } => Self::RateLimited,
            Error::LoginRequired | Error::LoginCoolingDown { .. } => Self::LoginRequired,
            err => Self::Failed(err.to_string()),
        }
    }
}

/// Brings the store up to date with Peloton, newest first.
///
/// # Errors
///
/// Only if the raw store fails. Trouble with Peloton is in the [`Report`].
pub async fn sync(
    peloton: &impl Peloton,
    raw: &mut RawStore,
    options: Options,
    clock: &dyn Fn() -> Timestamp,
) -> Result<Report, RawError> {
    let mut run = Run::new(raw, Source::Peloton, options, clock);
    let result = everything(peloton, &mut run).await;
    run.finish(result)
}

async fn everything(peloton: &impl Peloton, run: &mut Run<'_>) -> Result<(), Halt> {
    let workouts = workouts(peloton, run).await?;
    run.report.history_from = workouts.keys().next().map(|(at, _)| utc_day(*at));
    for ((at, id), class) in workouts.into_iter().rev() {
        let day = utc_day(at);
        if run.options.since.is_some_and(|since| day < since) {
            break;
        }
        let item = id.to_string();
        if run.due("workout", &item, day)? {
            let read = peloton.read(PelotonAsk::Workout(id.clone()));
            run.ask("workout", &item, read).await?;
        }
        if run.due("performance_graph", &item, day)? {
            let read = peloton.read(PelotonAsk::Graph(id));
            run.ask("performance_graph", &item, read).await?;
        }
        // A class is the same for every workout that followed it.
        if let Some(class) = class {
            let item = class.to_string();
            if !run.has("ride_details", &item)? {
                let read = peloton.read(PelotonAsk::Class(class));
                run.ask("ride_details", &item, read).await?;
            }
        }
    }
    Ok(())
}

/// Every workout by start time, with its class. Reads the list until the
/// pages hold only workouts already fetched; the first time, to its end.
async fn workouts(
    peloton: &impl Peloton,
    run: &mut Run<'_>,
) -> Result<BTreeMap<(Timestamp, WorkoutId), Option<RideId>>, Halt> {
    const KIND: &str = "workout_pages";
    // Until the end was seen once, a page of known ones proves nothing.
    let complete = run.history(KIND)?.iter().any(is_last);
    for page in 0..MOST_PAGES {
        let read = peloton.read(PelotonAsk::Workouts(page));
        let Some(Content::Json(answer)) = run.ask(KIND, &page.to_string(), read).await? else {
            // As for Garmin's activities: never go on past a missed page.
            return Ok(BTreeMap::new());
        };
        if is_last(&answer) {
            break;
        }
        let mut known = true;
        for id in list(&answer["data"])
            .iter()
            .filter_map(|w| w["id"].as_str())
        {
            known &= run.has("workout", id)?;
        }
        if complete && known {
            break;
        }
    }
    let mut found = BTreeMap::new();
    for page in run.history(KIND)? {
        for entry in list(&page["data"]) {
            let id = entry["id"].as_str().and_then(|id| id.parse().ok());
            let at = entry["start_time"].as_i64();
            let at = at.and_then(|at| Timestamp::from_second(at).ok());
            if let (Some(id), Some(at)) = (id, at) {
                let class = entry["ride"]["id"].as_str();
                found.insert((at, id), class.and_then(|id| id.parse().ok()));
            }
        }
    }
    Ok(found)
}

fn is_last(page: &Value) -> bool {
    page["show_next"] != true
}
