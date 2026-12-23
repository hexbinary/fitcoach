//! The iPhone app's Rust core (ADR-0006): the session being logged, saved
//! after every change; the last answer from `fitcoach serve`, so logging
//! works with no signal; and the queue of what is not sent yet.
//!
//! It never touches the network or reads the clock. The app sends the
//! requests this core gives it and hands back the answers, and passes the
//! time with every call that needs one. That keeps everything here tested
//! with the rest of fitcoach.

mod session;
mod store;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read as _;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use fitcoach_api::{Exercise, Fatigue, Kind, PlannedSession, SetKind, Unit, read};
use fitcoach_core::check::{self, Known};
use jiff::Timestamp;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use crate::session::{Attached, Before, NotDone, Session, Values};
use crate::store::{Store, StoreError};

uniffi::setup_scaffolding!();

/// Why something was not done.
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum MobileError {
    /// What was asked for can't be done, with each problem by its field.
    #[error("{message}")]
    Refused {
        /// What was refused.
        message: String,
        /// Each problem, as `field: what is wrong`.
        problems: Vec<String>,
    },
    /// The phone's own file or folder failed.
    #[error("{message}")]
    Failed {
        /// What failed.
        message: String,
    },
}

impl From<StoreError> for MobileError {
    fn from(err: StoreError) -> Self {
        Self::Failed { message: err.0 }
    }
}

impl From<NotDone> for MobileError {
    fn from(err: NotDone) -> Self {
        refused(err.0)
    }
}

fn refused(message: impl Into<String>) -> MobileError {
    MobileError::Refused {
        message: message.into(),
        problems: Vec::new(),
    }
}

/// The day the last answer was for, and how old it is.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TodayInfo {
    /// The day, `YYYY-MM-DD`.
    pub date: String,
    /// When the phone got it, in milliseconds since 1970.
    pub fetched_ms: i64,
    /// `lb` or `kg`.
    pub unit: String,
    /// Whether the computer's records had everything in them.
    pub up_to_date: bool,
}

/// A session that can be started.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PlanChoice {
    /// The plan's id.
    pub id: String,
    /// Its name, such as "Upper A".
    pub name: String,
    /// The day it was planned for.
    pub date: String,
    /// `strength` or `physio`.
    pub kind: String,
    /// Planned for the day asked about, not an earlier one.
    pub today: bool,
    /// How many exercises.
    pub exercises: u32,
}

/// One exercise of the catalog, to pick from.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CatalogEntry {
    /// Its id.
    pub id: String,
    /// Its name.
    pub name: String,
    /// `reps`, `hold` or `to_fatigue`.
    pub mode: String,
    /// Done one side at a time.
    pub unilateral: bool,
}

/// One set on the screen. Empty is not filled in, never zero.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SetView {
    /// `left` or `right`, for exercises done one side at a time.
    pub side: Option<String>,
    /// `warmup`, `working`, `dropset` or `failure`.
    pub kind: String,
    /// In the session's unit.
    pub weight: Option<f64>,
    /// Repetitions.
    pub reps: Option<u32>,
    /// Reps in reserve.
    pub rir: Option<u8>,
    /// Seconds held.
    pub hold_s: Option<u32>,
    /// `none`, `some`, `fatigued` or `form_lost`.
    pub fatigue: Option<String>,
    /// Marked done.
    pub done: bool,
    /// Files attached to it.
    pub files: u32,
}

/// One exercise on the screen, with what to know while doing it.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct ExerciseView {
    /// Its catalog id.
    pub id: String,
    /// Its name.
    pub name: String,
    /// `reps`, `hold` or `to_fatigue`.
    pub mode: String,
    /// `per_hand`, `total`, `bodyweight_plus` or `none`.
    pub load: String,
    /// Done one side at a time.
    pub unilateral: bool,
    /// The coach's cues.
    pub cues: Vec<String>,
    /// The usual setup.
    pub setup: Option<String>,
    /// A clinician's instruction, word for word.
    pub clinician: Option<String>,
    /// Who gave it, and when.
    pub clinician_from: Option<String>,
    /// The plan's note for today.
    pub note: Option<String>,
    /// The last sessions, each as `date: set, set`.
    pub history: Vec<String>,
    /// The suggested next weight and why, a default.
    pub next: Option<String>,
    /// Seconds to rest after each set.
    pub rest_s: u32,
    /// Its pictures and videos on the server, as `<sha256>.<ext>`.
    pub pictures: Vec<String>,
    /// Files attached to it today.
    pub files: u32,
    /// The sets.
    pub sets: Vec<SetView>,
}

/// The session being logged.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SessionView {
    /// Its name.
    pub name: String,
    /// `strength` or `physio`.
    pub kind: String,
    /// The plan it came from.
    pub planned: Option<String>,
    /// `lb` or `kg`.
    pub unit: String,
    /// Notes for the coach.
    pub notes: Option<String>,
    /// Sets marked done.
    pub done_sets: u32,
    /// Sets in all.
    pub total_sets: u32,
    /// The exercises, in order.
    pub exercises: Vec<ExerciseView>,
}

/// What a set should be after a change: every field.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SetValues {
    /// In the session's unit.
    pub weight: Option<f64>,
    /// Repetitions.
    pub reps: Option<u32>,
    /// Reps in reserve, 0 to 5.
    pub rir: Option<u8>,
    /// Seconds held.
    pub hold_s: Option<u32>,
    /// `none`, `some`, `fatigued` or `form_lost`.
    pub fatigue: Option<String>,
    /// `warmup`, `working`, `dropset` or `failure`.
    pub kind: String,
}

/// A request for the app to send to `fitcoach serve`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Request {
    /// Which queued item it is: give it back with the answer.
    pub item: i64,
    /// `PUT`.
    pub method: String,
    /// Such as `/api/logs/log-20300304T180500-000`.
    pub path: String,
    /// The body's type.
    pub content_type: String,
    /// The body.
    pub body: Vec<u8>,
}

/// One item not sent yet.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct QueueItem {
    /// Its place in the queue.
    pub item: i64,
    /// `log`, `plan` or `media`.
    pub what: String,
    /// Its id or file name.
    pub name: String,
    /// The server said no: see `message` and `problems`.
    pub refused: bool,
    /// Why it was refused.
    pub message: Option<String>,
    /// Each problem, by its field.
    pub problems: Vec<String>,
    /// Times tried.
    pub attempts: u32,
    /// What went wrong the last time it didn't get there.
    pub last_error: Option<String>,
}

/// How the queue stands, for the line at the bottom of the screen.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct QueueStatus {
    /// Waiting to be sent.
    pub waiting: u32,
    /// Refused by the server, kept for the athlete.
    pub refused: u32,
    /// What went wrong the last time something didn't get there.
    pub last_error: Option<String>,
}

/// The last answer from the server, read.
#[derive(Debug)]
struct Today {
    date: String,
    unit: Unit,
    up_to_date: bool,
    fetched_ms: i64,
    plans: Vec<(String, PlannedSession, bool)>,
    catalog: BTreeMap<String, Exercise>,
    pictures: BTreeMap<String, Vec<String>>,
    history: BTreeMap<String, Vec<Before>>,
    lines: BTreeMap<String, Vec<String>>,
    next: BTreeMap<String, String>,
}

#[derive(Debug)]
struct Inner {
    store: Store,
    session: Option<Session>,
    today: Option<Today>,
}

/// The core: one per app, opened on the app's own folder.
#[derive(Debug, uniffi::Object)]
pub struct Core {
    inner: Mutex<Inner>,
}

// Values from Swift arrive owned.
#[uniffi::export]
#[allow(clippy::needless_pass_by_value)]
impl Core {
    /// Opens or makes the phone's file in `dir`, with any session that was
    /// open when the app last closed.
    ///
    /// # Errors
    ///
    /// If the folder or the file can't be used.
    #[uniffi::constructor]
    pub fn open(dir: String) -> Result<Arc<Self>, MobileError> {
        let store = Store::open(Path::new(&dir))?;
        let session = store.draft()?;
        let today = match store.today()? {
            Some((body, at)) => read_today(&body, at).ok(),
            None => None,
        };
        Ok(Arc::new(Self {
            inner: Mutex::new(Inner {
                store,
                session,
                today,
            }),
        }))
    }

    /// The path to ask the server for a day's plans and catalog.
    #[must_use]
    pub fn today_path(&self, date: String) -> String {
        format!("/api/today?date={date}")
    }

    /// Keeps the server's answer to [`Core::today_path`], for logging with
    /// no signal.
    ///
    /// # Errors
    ///
    /// If it isn't an answer this version can read.
    pub fn set_today(&self, body: Vec<u8>, now_ms: i64) -> Result<TodayInfo, MobileError> {
        let value: Value = serde_json::from_slice(&body)
            .map_err(|err| refused(format!("the server's answer is not JSON: {err}")))?;
        let today = read_today(&value, now_ms).map_err(refused)?;
        let mut inner = self.lock()?;
        inner.store.save_today(&value, now_ms)?;
        let info = info(&today);
        inner.today = Some(today);
        Ok(info)
    }

    /// The day the kept answer is for, if there is one.
    #[must_use]
    pub fn today(&self) -> Option<TodayInfo> {
        self.lock().ok()?.today.as_ref().map(info)
    }

    /// Sessions to start: today's plans first, then recent ones.
    #[must_use]
    pub fn plans(&self) -> Vec<PlanChoice> {
        let Ok(inner) = self.lock() else {
            return Vec::new();
        };
        let Some(today) = &inner.today else {
            return Vec::new();
        };
        today
            .plans
            .iter()
            .map(|(id, plan, is_today)| PlanChoice {
                id: id.clone(),
                name: plan.name.clone(),
                date: plan.date.to_string(),
                kind: name_of(&plan.kind),
                today: *is_today,
                exercises: u32::try_from(plan.exercises.len()).unwrap_or(u32::MAX),
            })
            .collect()
    }

    /// The catalog, by name.
    #[must_use]
    pub fn catalog(&self) -> Vec<CatalogEntry> {
        let Ok(inner) = self.lock() else {
            return Vec::new();
        };
        let Some(today) = &inner.today else {
            return Vec::new();
        };
        let mut entries: Vec<CatalogEntry> = today
            .catalog
            .iter()
            .map(|(id, e)| CatalogEntry {
                id: id.clone(),
                name: e.name.clone(),
                mode: name_of(&e.mode),
                unilateral: e.unilateral,
            })
            .collect();
        entries.sort_by_key(|e| e.name.to_lowercase());
        entries
    }

    /// The session being logged, if one is open.
    #[must_use]
    pub fn session(&self) -> Option<SessionView> {
        let inner = self.lock().ok()?;
        let session = inner.session.as_ref()?;
        Some(view(session, inner.today.as_ref()))
    }

    /// Starts a planned session, filled in from the plan.
    ///
    /// # Errors
    ///
    /// If a session is already open, or the plan isn't known.
    pub fn start_plan(
        &self,
        plan_id: String,
        now_ms: i64,
        utc_offset_s: i32,
    ) -> Result<SessionView, MobileError> {
        let mut inner = self.lock()?;
        open_already(&inner)?;
        let today = inner
            .today
            .as_ref()
            .ok_or_else(|| refused("no plans yet: connect to the computer once"))?;
        let (_, plan, _) = today
            .plans
            .iter()
            .find(|(id, _, _)| *id == plan_id)
            .ok_or_else(|| refused(format!("there is no plan {plan_id}")))?;
        let session = Session::from_plan(
            &plan_id,
            plan,
            &today.catalog,
            &today.history,
            today.unit,
            now_ms,
            utc_offset_s,
        )?;
        inner.replace(session)
    }

    /// Starts a session with nothing in it, to add exercises to.
    ///
    /// # Errors
    ///
    /// If a session is already open, or `kind` is not `strength` or
    /// `physio`.
    pub fn start_empty(
        &self,
        name: String,
        kind: String,
        now_ms: i64,
        utc_offset_s: i32,
    ) -> Result<SessionView, MobileError> {
        let kind: Kind = parse(&kind, "kind")?;
        let mut inner = self.lock()?;
        open_already(&inner)?;
        let unit = inner.today.as_ref().map_or(Unit::Kg, |t| t.unit);
        inner.replace(Session::empty(&name, kind, unit, now_ms, utc_offset_s))
    }

    /// Adds an exercise at the end, filled in from its last session.
    ///
    /// # Errors
    ///
    /// If no session is open, or the exercise isn't in the catalog.
    pub fn add_exercise(&self, exercise: String) -> Result<SessionView, MobileError> {
        self.change(|session, today| {
            let today = today.ok_or_else(|| refused("no catalog yet"))?;
            let found = today
                .catalog
                .get(&exercise)
                .ok_or_else(|| refused(format!("{exercise} is not in the catalog")))?;
            let before = today.history.get(&exercise).map_or(&[][..], Vec::as_slice);
            session.add_exercise(&exercise, found, before);
            Ok(())
        })
    }

    /// Changes a set. A new weight carries to the sets still to do on the
    /// same side.
    ///
    /// # Errors
    ///
    /// If there is no such set, or a value isn't one of its kind.
    pub fn edit_set(
        &self,
        exercise: u32,
        set: u32,
        values: SetValues,
    ) -> Result<SessionView, MobileError> {
        let fatigue: Option<Fatigue> = values
            .fatigue
            .as_deref()
            .map(|f| parse(f, "fatigue"))
            .transpose()?;
        let kind: SetKind = parse(&values.kind, "kind")?;
        let values = Values {
            weight: values.weight,
            reps: values.reps,
            rir: values.rir,
            hold_s: values.hold_s,
            fatigue,
            kind,
        };
        self.change(|session, _| Ok(session.edit(index(exercise), index(set), values)?))
    }

    /// Marks a set done now. Its time is what joins it to the watch's
    /// recording.
    ///
    /// # Errors
    ///
    /// If there is no such set.
    pub fn confirm_set(
        &self,
        exercise: u32,
        set: u32,
        now_ms: i64,
    ) -> Result<SessionView, MobileError> {
        self.change(|session, _| Ok(session.confirm(index(exercise), index(set), Some(now_ms))?))
    }

    /// Marks a set not done again.
    ///
    /// # Errors
    ///
    /// If there is no such set.
    pub fn undo_set(&self, exercise: u32, set: u32) -> Result<SessionView, MobileError> {
        self.change(|session, _| Ok(session.confirm(index(exercise), index(set), None)?))
    }

    /// One more set like the last.
    ///
    /// # Errors
    ///
    /// If there is no such exercise.
    pub fn add_set(&self, exercise: u32) -> Result<SessionView, MobileError> {
        self.change(|session, _| Ok(session.add_set(index(exercise))?))
    }

    /// Takes away a set that isn't done.
    ///
    /// # Errors
    ///
    /// If there is no such set, or it is done.
    pub fn remove_set(&self, exercise: u32, set: u32) -> Result<SessionView, MobileError> {
        self.change(|session, _| Ok(session.remove_set(index(exercise), index(set))?))
    }

    /// Notes for the coach, or none.
    ///
    /// # Errors
    ///
    /// If no session is open.
    pub fn set_notes(&self, notes: Option<String>) -> Result<SessionView, MobileError> {
        self.change(|session, _| {
            session.notes = notes.filter(|n| !n.trim().is_empty());
            Ok(())
        })
    }

    /// Attaches a photo or video, such as a form check, to a set or to the
    /// exercise. It is copied into the app's folder and sent with the log.
    ///
    /// # Errors
    ///
    /// If the file can't be read, isn't an image or video, or there is no
    /// such set.
    pub fn attach(
        &self,
        exercise: u32,
        set: Option<u32>,
        path: String,
    ) -> Result<SessionView, MobileError> {
        let path = Path::new(&path);
        let file = checksum(path)?;
        {
            let inner = self.lock()?;
            inner.store.keep_file(path, &file)?;
        }
        self.change(|session, _| Ok(session.attach(index(exercise), set.map(index), file)?))
    }

    /// Seconds to rest after a set of this exercise.
    #[must_use]
    pub fn rest_s(&self, exercise: u32) -> u32 {
        self.lock()
            .ok()
            .and_then(|inner| inner.session.as_ref().map(|s| s.rest(index(exercise))))
            .unwrap_or(0)
    }

    /// Ends the session: its log, checked here first, goes in the queue
    /// with its files, and the session closes. Returns the log's id.
    ///
    /// # Errors
    ///
    /// If no session is open, nothing is marked done, or the log has
    /// problems: each is named, and the session stays open.
    pub fn finish(&self, now_ms: i64) -> Result<String, MobileError> {
        let mut inner = self.lock()?;
        let session = inner
            .session
            .clone()
            .ok_or_else(|| refused("no session is open"))?;
        let empty = BTreeMap::new();
        let catalog = inner.today.as_ref().map_or(&empty, |t| &t.catalog);
        let log = session.to_log(catalog);
        if log.exercises.is_empty() {
            return Err(refused("no set is marked done"));
        }
        let saved_at = Timestamp::from_millisecond(now_ms)
            .map_err(|err| refused(format!("the time: {err}")))?;
        let files = session.files();
        let planned: BTreeSet<String> = session.planned.iter().cloned().collect();
        let media: BTreeSet<String> = files.iter().map(|f| f.hash.clone()).collect();
        // Checked against what the phone knows: the server checks again.
        if !catalog.is_empty() {
            let problems = check::log(
                &log,
                &Known {
                    exercises: catalog,
                    planned: &planned,
                    media: &media,
                    saved_at,
                },
            );
            if !problems.is_empty() {
                return Err(MobileError::Refused {
                    message: "the log was not finished".to_owned(),
                    problems,
                });
            }
        }
        let id = session.log_id();
        let body = json!({ "saved_at": saved_at, "value": log });
        inner.store.finish(&files, &id, &body)?;
        inner.session = None;
        Ok(id)
    }

    /// Closes the session without keeping it.
    ///
    /// # Errors
    ///
    /// If the phone's file fails.
    pub fn discard(&self) -> Result<(), MobileError> {
        let mut inner = self.lock()?;
        inner.store.clear_draft()?;
        inner.session = None;
        Ok(())
    }

    /// The next thing to send, oldest first, or nothing. Refused items are
    /// skipped until retried.
    ///
    /// # Errors
    ///
    /// If the phone's file fails, or a queued file has gone.
    pub fn next_request(&self) -> Result<Option<Request>, MobileError> {
        let inner = self.lock()?;
        let Some(next) = inner.store.outbox()?.into_iter().find(|w| !w.refused) else {
            return Ok(None);
        };
        let request = match next.what.as_str() {
            "media" => {
                let name = next.file.unwrap_or_default();
                let path = inner.store_file(&name);
                let body = std::fs::read(&path).map_err(|err| MobileError::Failed {
                    message: format!("{name}: {err}"),
                })?;
                Request {
                    item: next.seq,
                    method: "PUT".to_owned(),
                    path: format!("/api/media/{name}"),
                    content_type: "application/octet-stream".to_owned(),
                    body,
                }
            }
            what => Request {
                item: next.seq,
                method: "PUT".to_owned(),
                path: format!("/api/{what}s/{}", next.item),
                content_type: "application/json".to_owned(),
                body: next.body.unwrap_or_default().into_bytes(),
            },
        };
        Ok(Some(request))
    }

    /// What the server answered to a request: kept on `200`, set aside
    /// with its problems on a refusal, tried again later otherwise.
    ///
    /// # Errors
    ///
    /// If the phone's file fails.
    pub fn answered(
        &self,
        item: i64,
        status: u16,
        body: Vec<u8>,
    ) -> Result<QueueStatus, MobileError> {
        let inner = self.lock()?;
        let answer: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        let message = answer["message"].as_str().map(str::to_owned);
        match status {
            200..=299 => inner.store.sent(item)?,
            422 => {
                let problems: Vec<String> = answer["problems"]
                    .as_array()
                    .map(|p| {
                        p.iter()
                            .filter_map(|x| x.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default();
                inner
                    .store
                    .refused(item, message.as_deref().unwrap_or("refused"), &problems)?;
            }
            403 => inner.store.not_sent(
                item,
                &format!(
                    "not let in: {}",
                    message.as_deref().unwrap_or("check the Tailscale login")
                ),
            )?,
            other => inner.store.not_sent(
                item,
                &format!(
                    "the computer answered {other}: {}",
                    message.unwrap_or_default()
                ),
            )?,
        }
        status_of(&inner.store)
    }

    /// The request didn't get there, such as no signal or the computer off.
    ///
    /// # Errors
    ///
    /// If the phone's file fails.
    pub fn not_sent(&self, item: i64, error: String) -> Result<QueueStatus, MobileError> {
        let inner = self.lock()?;
        inner.store.not_sent(item, &error)?;
        status_of(&inner.store)
    }

    /// Sends a refused item again, as it is.
    ///
    /// # Errors
    ///
    /// If the phone's file fails.
    pub fn retry(&self, item: i64) -> Result<QueueStatus, MobileError> {
        let inner = self.lock()?;
        inner.store.retry(item)?;
        status_of(&inner.store)
    }

    /// Everything not sent yet.
    ///
    /// # Errors
    ///
    /// If the phone's file fails.
    pub fn queue(&self) -> Result<Vec<QueueItem>, MobileError> {
        let inner = self.lock()?;
        Ok(inner
            .store
            .outbox()?
            .into_iter()
            .map(|w| QueueItem {
                item: w.seq,
                what: w.what,
                name: w.item,
                refused: w.refused,
                message: w.message,
                problems: w.problems,
                attempts: w.attempts,
                last_error: w.last_error,
            })
            .collect())
    }

    /// How the queue stands.
    ///
    /// # Errors
    ///
    /// If the phone's file fails.
    pub fn status(&self) -> Result<QueueStatus, MobileError> {
        let inner = self.lock()?;
        status_of(&inner.store)
    }
}

impl Core {
    fn lock(&self) -> Result<MutexGuard<'_, Inner>, MobileError> {
        self.inner.lock().map_err(|_| MobileError::Failed {
            message: "an earlier call failed part way".to_owned(),
        })
    }

    /// Changes the open session and saves it before answering.
    fn change(
        &self,
        work: impl FnOnce(&mut Session, Option<&Today>) -> Result<(), MobileError>,
    ) -> Result<SessionView, MobileError> {
        let mut inner = self.lock()?;
        let Inner {
            store,
            session,
            today,
        } = &mut *inner;
        let session = session
            .as_mut()
            .ok_or_else(|| refused("no session is open"))?;
        let mut changed = session.clone();
        work(&mut changed, today.as_ref())?;
        store.save_draft(&changed)?;
        *session = changed;
        Ok(view(session, today.as_ref()))
    }
}

impl Inner {
    fn replace(&mut self, session: Session) -> Result<SessionView, MobileError> {
        self.store.save_draft(&session)?;
        let shown = view(&session, self.today.as_ref());
        self.session = Some(session);
        Ok(shown)
    }

    fn store_file(&self, name: &str) -> std::path::PathBuf {
        let (hash, ext) = name.split_once('.').unwrap_or((name, ""));
        self.store.file_path(&Attached {
            hash: hash.to_owned(),
            ext: ext.to_owned(),
        })
    }
}

fn open_already(inner: &Inner) -> Result<(), MobileError> {
    if inner.session.is_some() {
        return Err(refused("a session is open: finish or discard it first"));
    }
    Ok(())
}

fn status_of(store: &Store) -> Result<QueueStatus, MobileError> {
    let all = store.outbox()?;
    let count = |refused: bool| {
        u32::try_from(all.iter().filter(|w| w.refused == refused).count()).unwrap_or(u32::MAX)
    };
    Ok(QueueStatus {
        waiting: count(false),
        refused: count(true),
        last_error: all.iter().rev().find_map(|w| w.last_error.clone()),
    })
}

fn info(today: &Today) -> TodayInfo {
    TodayInfo {
        date: today.date.clone(),
        fetched_ms: today.fetched_ms,
        unit: today.unit.name().to_owned(),
        up_to_date: today.up_to_date,
    }
}

fn index(number: u32) -> usize {
    usize::try_from(number).unwrap_or(usize::MAX)
}

/// A format's name for a value, such as `to_fatigue`.
fn name_of<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// A value from its name in the formats.
fn parse<T: serde::de::DeserializeOwned>(name: &str, field: &str) -> Result<T, MobileError> {
    serde_json::from_value(Value::String(name.to_owned()))
        .map_err(|_| refused(format!("{field}: {name} is not one of its values")))
}

/// Reads the server's answer to `/api/today`.
fn read_today(value: &Value, fetched_ms: i64) -> Result<Today, String> {
    let unit: Unit = serde_json::from_value(value["weight_unit"].clone())
        .map_err(|_| "the answer has no weight unit".to_owned())?;
    let date = value["date"].as_str().unwrap_or_default().to_owned();
    let mut plans = Vec::new();
    for (list, is_today) in [("planned", true), ("recent", false)] {
        for item in value[list].as_array().into_iter().flatten() {
            let mut plan = item.clone();
            let id = plan
                .as_object_mut()
                .and_then(|o| o.remove("id"))
                .and_then(|id| id.as_str().map(str::to_owned))
                .ok_or("a plan has no id")?;
            let plan: PlannedSession = read(&plan).map_err(|err| format!("plan {id}: {err}"))?;
            plans.push((id, plan, is_today));
        }
    }
    let mut catalog = BTreeMap::new();
    let mut pictures = BTreeMap::new();
    let mut history = BTreeMap::new();
    let mut lines = BTreeMap::new();
    for (id, item) in value["exercises"].as_object().into_iter().flatten() {
        let mut exercise = item.clone();
        let object = exercise
            .as_object_mut()
            .ok_or("an exercise is not an object")?;
        let past = object.remove("history").unwrap_or(Value::Null);
        let files = object.remove("pictures").unwrap_or(Value::Null);
        let exercise: Exercise = read(&exercise).map_err(|err| format!("exercise {id}: {err}"))?;
        let sessions = past.as_array().cloned().unwrap_or_default();
        if let Some(last) = sessions.first() {
            let sets: Vec<Before> =
                serde_json::from_value(last["sets"].clone()).unwrap_or_default();
            history.insert(id.clone(), sets);
        }
        lines.insert(
            id.clone(),
            sessions
                .iter()
                .map(|s| {
                    let sets: Vec<&str> = s["lines"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .collect();
                    format!("{}: {}", s["date"].as_str().unwrap_or("?"), sets.join(", "))
                })
                .collect(),
        );
        pictures.insert(
            id.clone(),
            serde_json::from_value(files).unwrap_or_default(),
        );
        catalog.insert(id.clone(), exercise);
    }
    Ok(Today {
        date,
        unit,
        up_to_date: value["up_to_date"].as_bool().unwrap_or(false),
        fetched_ms,
        plans,
        catalog,
        pictures,
        history,
        lines,
        // Not there from a server before this.
        next: serde_json::from_value(value["next"].clone()).unwrap_or_default(),
    })
}

/// The session as the screen shows it.
fn view(session: &Session, today: Option<&Today>) -> SessionView {
    let (done, all) = session.progress();
    let exercises = session
        .exercises
        .iter()
        .enumerate()
        .map(|(at, doing)| {
            let found = today.and_then(|t| t.catalog.get(&doing.exercise));
            let get = |map: Option<&BTreeMap<String, Vec<String>>>| {
                map.and_then(|m| m.get(&doing.exercise))
                    .cloned()
                    .unwrap_or_default()
            };
            ExerciseView {
                id: doing.exercise.clone(),
                name: found.map_or_else(|| doing.exercise.clone(), |e| e.name.clone()),
                mode: found.map(|e| name_of(&e.mode)).unwrap_or_default(),
                load: found.map(|e| name_of(&e.load)).unwrap_or_default(),
                unilateral: found.is_some_and(|e| e.unilateral),
                cues: found.map(|e| e.cues.clone()).unwrap_or_default(),
                setup: found.and_then(|e| e.setup.clone()),
                clinician: found.and_then(|e| e.clinician.as_ref().map(|c| c.text.clone())),
                clinician_from: found.and_then(|e| {
                    e.clinician
                        .as_ref()
                        .map(|c| format!("{}, {}", c.who, c.date))
                }),
                note: doing.note.clone(),
                history: get(today.map(|t| &t.lines)),
                next: today.and_then(|t| t.next.get(&doing.exercise)).cloned(),
                rest_s: session.rest(at),
                pictures: get(today.map(|t| &t.pictures)),
                files: u32::try_from(doing.media.len()).unwrap_or(u32::MAX),
                sets: doing
                    .sets
                    .iter()
                    .map(|set| SetView {
                        side: set.side.as_ref().map(name_of),
                        kind: name_of(&set.kind),
                        weight: set.weight,
                        reps: set.reps,
                        rir: set.rir,
                        hold_s: set.hold_s,
                        fatigue: set.fatigue.as_ref().map(name_of),
                        done: set.done_ms.is_some(),
                        files: u32::try_from(set.media.len()).unwrap_or(u32::MAX),
                    })
                    .collect(),
            }
        })
        .collect();
    SessionView {
        name: session.name.clone(),
        kind: name_of(&session.kind),
        planned: session.planned.clone(),
        unit: session.unit.name().to_owned(),
        notes: session.notes.clone(),
        done_sets: done,
        total_sets: all,
        exercises,
    }
}

/// A file's checksum and extension, read in pieces so a long video is
/// never all in memory.
fn checksum(path: &Path) -> Result<Attached, MobileError> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_lowercase)
        .filter(|e| {
            matches!(
                e.as_str(),
                "jpg" | "jpeg" | "heic" | "png" | "mov" | "mp4" | "m4v"
            )
        })
        .ok_or_else(|| refused("only photos and videos: jpg, heic, png, mov or mp4"))?;
    let mut file = std::fs::File::open(path).map_err(|err| MobileError::Failed {
        message: format!("{}: {err}", path.display()),
    })?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 1 << 16];
    loop {
        let read = file.read(&mut buffer).map_err(|err| MobileError::Failed {
            message: format!("{}: {err}", path.display()),
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let hash = hasher.finalize().iter().fold(String::new(), |mut text, b| {
        use std::fmt::Write as _;
        let _ = write!(text, "{b:02x}");
        text
    });
    Ok(Attached { hash, ext })
}

#[cfg(test)]
mod tests;
