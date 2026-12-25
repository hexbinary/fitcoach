//! What the training adds up to (ADR-0009), worked out when asked.

use std::collections::{BTreeMap, BTreeSet};

use clap::Args;
use fitcoach_core::Sport;
use fitcoach_core::gaps::{self, Gap};
use fitcoach_core::recovery::{Recovery, recovery};
use fitcoach_core::weeks::{self, Session, Total, Week};
use fitcoach_store::{DataFolder, RawStore, RecordReader, Source};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use serde_json::{Map, Value, json};

use crate::fail::AppError;
use crate::{list, sync};

/// Unless the person says how many: about two months.
const WEEKS: usize = 8;
const GAPS: usize = 10;

/// How far back to look, and from when.
#[derive(Debug, Args)]
pub(crate) struct Asked {
    /// As of this day. Otherwise today.
    #[arg(long, value_name = "YYYY-MM-DD")]
    date: Option<Date>,
    /// At most this many, up to 100. Otherwise 8 weeks or 10 gaps.
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=100))]
    limit: Option<u32>,
}

/// The last day anything is known about, up to `today`: the day the list of
/// activities was last read, of the source read longest ago. A source that
/// was never used does not count.
fn known_through(raw: Option<&RawStore>, today: Date, zone: &TimeZone) -> Result<Date, AppError> {
    let Some(raw) = raw else { return Ok(today) };
    let mut known = today;
    for (source, list, one) in [
        (Source::Garmin, "activity_pages", "activity"),
        (Source::Peloton, "workout_pages", "workout"),
    ] {
        // The first page has the newest. Files brought in by hand come
        // without a list, so then the newest file says it.
        let listed = raw.last_fetches(source, list)?.get("0").copied();
        let read = match listed {
            Some(at) => Some(at),
            None => raw.last_fetches(source, one)?.into_values().max(),
        };
        if let Some(at) = read {
            known = known.min(at.to_zoned_datetime(zone.clone()).date());
        }
    }
    Ok(known)
}

/// The sources whose last sync did not get to everything.
fn unfinished(folder: &DataFolder) -> Vec<String> {
    let Value::Object(results) = sync::last(folder) else {
        return Vec::new();
    };
    let finished = |result: &Value| {
        result.is_null()
            || (result["outcome"] == "complete" && result["failed"].as_u64().unwrap_or(0) == 0)
    };
    results
        .into_iter()
        .filter(|(_, result)| !finished(result))
        .map(|(source, _)| source)
        .collect()
}

fn sessions(reader: &RecordReader, until: Date) -> Result<Vec<Session>, AppError> {
    let unreadable = |what: &str| AppError::internal(format!("a record has an unknown {what}"));
    reader
        .sessions(until)?
        .into_iter()
        .map(|row| {
            Ok(Session {
                date: row.local_date.parse().map_err(|_| unreadable("date"))?,
                sport: list::sport(&row.sport).map_err(|_| unreadable("sport"))?,
                seconds: row.duration_s,
                moving: row.moving_s,
                physio: row.physio,
                possible_duplicate: row.possible_duplicate,
            })
        })
        .collect()
}

fn watch_days(reader: &RecordReader, until: Date) -> Result<BTreeSet<Date>, AppError> {
    let days = reader.watch_days(until)?;
    days.iter()
        .map(|day| day.parse())
        .collect::<Result<_, _>>()
        .map_err(|_| AppError::internal("a record has an unknown date"))
}

/// What every answer here starts from.
struct Known {
    up_to_date: bool,
    through: Date,
    sessions: Vec<Session>,
    watch: BTreeSet<Date>,
}

impl Known {
    fn look(folder: &DataFolder, day: Date, zone: &TimeZone) -> Result<Self, AppError> {
        let (reader, up_to_date) = list::open(folder)?;
        Ok(Self {
            up_to_date,
            through: known_through(RawStore::open_existing(folder)?.as_ref(), day, zone)?,
            sessions: sessions(&reader, day)?,
            watch: watch_days(&reader, day)?,
        })
    }

    /// The newest of what was found, under `name`.
    fn answer(&self, folder: &DataFolder, name: &str, found: usize, shown: Vec<Value>) -> Value {
        let mut value = json!({
            "up_to_date": self.up_to_date,
            "known_through": self.through,
            "found": found,
            "shown": shown.len(),
        });
        value[name] = shown.into();
        let unfinished = unfinished(folder);
        if !unfinished.is_empty() {
            value["last_sync_unfinished"] = json!(unfinished);
        }
        value
    }
}

/// Training by week, newest first.
pub(crate) fn weeks(
    folder: &DataFolder,
    asked: &Asked,
    today: Date,
    zone: &TimeZone,
) -> Result<Value, AppError> {
    let known = Known::look(folder, asked.date.unwrap_or(today), zone)?;
    let found = weeks::weeks(&known.sessions, &known.watch, known.through);
    let limit = asked.limit.map_or(WEEKS, |n| n as usize);
    let shown = found.iter().rev().take(limit).map(week).collect();
    Ok(known.answer(folder, "weeks", found.len(), shown))
}

/// Breaks in training, newest first.
pub(crate) fn gaps(
    folder: &DataFolder,
    asked: &Asked,
    sport: Option<Sport>,
    min_days: Option<u32>,
    today: Date,
    zone: &TimeZone,
) -> Result<Value, AppError> {
    let known = Known::look(folder, asked.date.unwrap_or(today), zone)?;
    let min_days = min_days.map_or(gaps::MIN_DAYS, i64::from);
    let found = gaps::gaps(
        &known.sessions,
        &known.watch,
        known.through,
        sport,
        min_days,
    );
    let limit = asked.limit.map_or(GAPS, |n| n as usize);
    let shown = found.iter().rev().take(limit).map(gap).collect();
    let mut value = known.answer(folder, "gaps", found.len(), shown);
    value["min_days"] = json!(min_days);
    Ok(value)
}

fn gap(gap: &Gap) -> Value {
    let mut value = json!({
        "last_session": gap.last,
        "next_session": gap.next,
        "ongoing": gap.ongoing,
        "days": gap.days,
        "watch_days": gap.watch_days,
        "weekly_before": gap.before.as_ref().map(weekly),
        "weeks_after": gap.after.iter().map(|sum| sum.as_ref().map(total)).collect::<Vec<_>>(),
    });
    // Only there when something was done.
    if !gap.inside.is_empty() {
        value["inside"] = by_sport(&gap.inside);
    }
    // Nothing to say yet, rather than four times unknown.
    if gap.next.is_none() {
        value["weeks_after"] = Value::Null;
    }
    value
}

/// The average week of a longer time.
#[allow(clippy::cast_precision_loss, reason = "it is four")]
fn weekly(sum: &Total) -> Value {
    let weeks = gaps::BLOCKS as f64;
    let mut value = json!({
        "sessions": list::rounded(f64::from(sum.sessions) / weeks, 1),
        "minutes": sum.known_seconds().map(|s| list::rounded(s / 60.0 / weeks, 0)),
    });
    if sum.without_time > 0 {
        value["without_time"] = list::rounded(f64::from(sum.without_time) / weeks, 1);
    }
    value
}

/// The last nights next to the usual ones.
pub(crate) fn nights(folder: &DataFolder, day: Date, zone: &TimeZone) -> Result<Value, AppError> {
    let (reader, up_to_date) = list::open(folder)?;
    let (mut sleep, mut hrv, mut resting) = (BTreeMap::new(), BTreeMap::new(), BTreeMap::new());
    for night in reader.nights(day)? {
        let date: Date = night
            .date
            .parse()
            .map_err(|_| AppError::internal("a record has an unknown date"))?;
        sleep.extend(night.sleep_s.map(|s| (date, whole(s) / 60.0)));
        hrv.extend(night.hrv_ms.map(|ms| (date, ms)));
        resting.extend(night.resting_hr.map(|hr| (date, whole(hr))));
    }
    // Nights come from Garmin alone.
    let asked = match RawStore::open_existing(folder)? {
        Some(raw) => raw
            .last_fetches(Source::Garmin, "daily_summary")?
            .into_values()
            .max(),
        None => None,
    };
    let known = asked.map(|at| at.to_zoned_datetime(zone.clone()).date().min(day));
    let mut value = json!({
        "up_to_date": up_to_date,
        "date": day,
        "known_through": known,
        "last_watch_day": watch_days(&reader, day)?.last(),
        "sleep_min": night(&recovery(&sleep, day)),
        "hrv_ms": night(&recovery(&hrv, day)),
        "resting_hr": night(&recovery(&resting, day)),
    });
    if unfinished(folder).iter().any(|source| source == "garmin") {
        value["last_sync_unfinished"] = json!(["garmin"]);
    }
    Ok(value)
}

#[allow(
    clippy::cast_precision_loss,
    reason = "seconds in a night, or a heart rate"
)]
const fn whole(number: i64) -> f64 {
    number as f64
}

fn night(found: &Recovery) -> Value {
    let short = |value: f64| list::rounded(value, 0);
    json!({
        "latest": found.latest.map(|(date, value)| json!({ "date": date, "value": short(value) })),
        "recent": { "nights": found.recent_nights, "median": found.recent.map(short) },
        "usual": {
            "nights": found.usual_nights,
            "median": found.usual.map(|usual| short(usual.median)),
            "low": found.usual.map(|usual| short(usual.low)),
            "high": found.usual.map(|usual| short(usual.high)),
        },
    })
}

fn by_sport(sports: &BTreeMap<Sport, Total>) -> Value {
    let sports: Map<String, Value> = sports
        .iter()
        .map(|(sport, sum)| {
            let mut value = total(sum);
            // Not in the total of all sports: most have none.
            let travels = !matches!(sport, Sport::Strength | Sport::Mobility | Sport::Cardio);
            if travels && sum.moving > 0.0 {
                value["garmin_moving_minutes"] = list::rounded(sum.moving / 60.0, 0);
                if sum.without_moving > 0 {
                    value["without_moving"] = json!(sum.without_moving);
                }
            }
            (sport.name().to_owned(), value)
        })
        .collect();
    sports.into()
}

fn week(week: &Week) -> Value {
    let mut value = total(&week.total);
    value["monday"] = json!(week.monday);
    value["complete"] = json!(week.complete);
    value["watch_days"] = json!(week.watch_days);
    value["sports"] = by_sport(&week.sports);
    if week.possible_duplicates > 0 {
        value["possible_duplicates"] = json!(week.possible_duplicates);
    }
    value
}

fn total(sum: &Total) -> Value {
    let mut value = json!({
        "sessions": sum.sessions,
        "minutes": sum.known_seconds().map(|s| list::rounded(s / 60.0, 0)),
    });
    // Only there when some are.
    if sum.without_time > 0 {
        value["without_time"] = json!(sum.without_time);
    }
    value
}
