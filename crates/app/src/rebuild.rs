//! Makes the clean records again from the original data (ADR-0003).

use std::collections::BTreeMap;

use fitcoach_api::kind;
use fitcoach_core::{RULES, Raw, RawItem, Records};
use fitcoach_store::{Content, DataFolder, RawStore, RecordReader, RecordStore, Source};
use jiff::Timestamp;
use serde_json::{Value, json};

use crate::fail::AppError;
use crate::library;

/// At most this many are named in the result; the rest are counted.
const NAMED: usize = 20;

/// Rebuilds everything. The result, and whether all the original data could
/// be read.
pub(crate) fn rebuild(folder: &DataFolder, raw: &RawStore) -> Result<(Value, bool), AppError> {
    let mut store = RecordStore::open(folder)?;
    let rebuild = store.rebuild()?;
    // Counted first: what a sync adds from here on shows as not yet built.
    let fetches = fetches(raw)?;
    let records = fitcoach_core::clean(&read(raw)?);
    rebuild.finish(&records, Timestamp::now(), fetches, RULES)?;
    drop(store);
    let mut value = told(&records);
    let read = library::refresh(folder, raw)?;
    value["documents"] = read.documents.into();
    value["documents_without_text"] = read.without_text.into();
    let good = records.unreadable.is_empty() && read.complete;
    Ok((value, good))
}

/// The last rebuild, and whether it still matches the original data.
pub(crate) fn last(folder: &DataFolder, raw: Option<&RawStore>) -> Result<Value, AppError> {
    let Some(reader) = RecordReader::open(folder)? else {
        return Ok(Value::Null);
    };
    let built = reader.built();
    Ok(json!({
        "built_at": built.at,
        "up_to_date": up_to_date(&reader, raw)?,
        "activities": built.activities,
        "days": built.days,
        "issues": built.issues,
    }))
}

/// Whether a rebuild now would start from the same data and rules.
pub(crate) fn up_to_date(reader: &RecordReader, raw: Option<&RawStore>) -> Result<bool, AppError> {
    let built = reader.built();
    Ok(built.rules == RULES && built.raw_fetches == raw.map_or(Ok(0), fetches)?)
}

fn fetches(raw: &RawStore) -> Result<u64, AppError> {
    Ok(raw.counts()?.sources.iter().map(|s| s.fetches).sum())
}

fn read(raw: &RawStore) -> Result<Raw, AppError> {
    let all = |source, kind| -> Result<Vec<RawItem>, AppError> {
        let found = raw.latest_all(source, kind)?.into_iter();
        // These kinds are always JSON. Anything else cannot be read as one,
        // and is reported as such.
        Ok(found
            .map(|(item, content)| match content {
                Content::Json(value) => (item, value),
                Content::Fit(_) => (item, Value::Null),
            })
            .collect())
    };
    Ok(Raw {
        garmin_activities: all(Source::Garmin, "activity")?,
        garmin_days: all(Source::Garmin, "daily_summary")?,
        garmin_sleep: all(Source::Garmin, "sleep")?,
        garmin_hrv: all(Source::Garmin, "hrv")?,
        garmin_weigh_ins: all(Source::Garmin, "weigh_ins_month")?,
        peloton_workouts: all(Source::Peloton, "workout")?,
        peloton_graphs: all(Source::Peloton, "performance_graph")?,
        garmin_exercise_sets: all(Source::Garmin, "exercise_sets")?,
        entered_exercises: all(Source::Entered, kind::EXERCISE)?,
        entered_planned: all(Source::Entered, kind::PLANNED_SESSION)?,
        entered_logs: all(Source::Entered, kind::STRENGTH_LOG)?,
    })
}

fn told(records: &Records) -> Value {
    let mut sports: BTreeMap<&str, u64> = BTreeMap::new();
    for activity in &records.activities {
        *sports.entry(activity.sport.name()).or_default() += 1;
    }
    let count = |f: fn(&str) -> bool| {
        let reasons = records.recordings.iter().map(|r| r.match_reason.as_str());
        reasons.filter(|reason| f(reason)).count()
    };
    let unreadable: Vec<Value> = records
        .unreadable
        .iter()
        .take(NAMED)
        .map(|(what, why)| json!({ "what": what, "why": why }))
        .collect();
    json!({
        "recordings": records.recordings.len(),
        "merged": count(|reason| reason == "same time and sport"),
        "totals_left_out": count(|reason| reason.starts_with("total of")),
        "without_time": count(|reason| reason == "no time recorded"),
        "activities": records.activities.len(),
        "by_sport": sports,
        "days": records.days.len(),
        "weigh_ins": records.weigh_ins.len(),
        "exercises": records.exercises.len(),
        "planned_sessions": records.planned.len(),
        "strength_sessions": records.strength_sessions.len(),
        "strength_sets": records.strength_sets.len(),
        "issues": records.issues.len(),
        "unreadable": records.unreadable.len(),
        "unreadable_items": unreadable,
    })
}
