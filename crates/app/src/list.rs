//! Short lists of activities and days, small enough for a conversation.

use clap::Args;
use fitcoach_core::{RULES, Sport};
use fitcoach_store::{ActivityRow, DataFolder, DayRow, Range, RawStore, RecordReader};
use jiff::civil::Date;
use serde_json::{Value, json};

use crate::fail::AppError;
use crate::rebuild;

/// Unless the person says how many: about a month of training, two weeks of
/// days.
const ACTIVITIES: u32 = 20;
const DAYS: u32 = 14;

/// Which rows the person asked for.
#[derive(Debug, Args)]
pub(crate) struct Asked {
    /// Nothing before this day.
    #[arg(long, value_name = "YYYY-MM-DD")]
    since: Option<Date>,
    /// Nothing after this day.
    #[arg(long, value_name = "YYYY-MM-DD")]
    until: Option<Date>,
    /// At most this many, up to 100. Otherwise 20 activities or 14 days.
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=100))]
    limit: Option<u32>,
}

impl Asked {
    pub(crate) fn range(&self, otherwise: u32) -> Result<Range, AppError> {
        if let (Some(since), Some(until)) = (self.since, self.until)
            && since > until
        {
            return Err(AppError::invalid("--since is after --until"));
        }
        Ok(Range {
            since: self.since,
            until: self.until,
            limit: self.limit.unwrap_or(otherwise),
        })
    }
}

pub(crate) fn sport(name: &str) -> Result<Sport, String> {
    let found = Sport::ALL.into_iter().find(|s| s.name() == name);
    found.ok_or_else(|| format!("it is one of {}", Sport::ALL.map(Sport::name).join(", ")))
}

pub(crate) fn activities(
    folder: &DataFolder,
    asked: &Asked,
    sport: Option<Sport>,
) -> Result<Value, AppError> {
    let range = asked.range(ACTIVITIES)?;
    let (reader, up_to_date) = open(folder)?;
    let listed = reader.activities(range, sport.map(Sport::name))?;
    Ok(json!({
        "up_to_date": up_to_date,
        "found": listed.found,
        "shown": listed.rows.len(),
        "activities": listed.rows.iter().map(activity).collect::<Vec<_>>(),
    }))
}

pub(crate) fn days(folder: &DataFolder, asked: &Asked) -> Result<Value, AppError> {
    let range = asked.range(DAYS)?;
    let (reader, up_to_date) = open(folder)?;
    let listed = reader.days(range)?;
    Ok(json!({
        "up_to_date": up_to_date,
        "found": listed.found,
        "shown": listed.rows.len(),
        "days": listed.rows.iter().map(day).collect::<Vec<_>>(),
    }))
}

/// The records, and whether they match the original data.
pub(crate) fn open(folder: &DataFolder) -> Result<(RecordReader, bool), AppError> {
    let reader = RecordReader::open(folder)?
        .ok_or_else(|| AppError::invalid("there are no records yet: run `fitcoach rebuild`"))?;
    // Other rules can mean other tables.
    if reader.built().rules != RULES {
        return Err(AppError::invalid(
            "the records were made by another version: run `fitcoach rebuild`",
        ));
    }
    let raw = RawStore::open_existing(folder)?;
    let up_to_date = rebuild::up_to_date(&reader, raw.as_ref())?;
    Ok((reader, up_to_date))
}

pub(crate) fn activity(row: &ActivityRow) -> Value {
    let mut value = json!({
        "id": row.id,
        "start_local": row.start_local,
        "sport": row.sport,
        "title": row.title,
        "indoor": row.indoor,
        "minutes": row.duration_s.map(|s| rounded(s / 60.0, 0)),
        "km": row.distance_m.map(|m| rounded(m / 1000.0, 1)),
        "climb_m": row.climb_m.map(|m| rounded(m, 0)),
        "avg_hr": row.avg_hr.map(|hr| rounded(hr, 0)),
        "max_hr": row.max_hr.map(|hr| rounded(hr, 0)),
        "avg_power_w": row.avg_power_w.map(|w| rounded(w, 0)),
    });
    if !row.also.is_empty() {
        value["also_recorded_as"] = json!(row.also);
    }
    with_issues(value, &row.issues)
}

fn day(row: &DayRow) -> Value {
    let minutes = |seconds: Option<i64>| seconds.map(|s| (s + 30) / 60);
    let value = json!({
        "date": row.date,
        "has_watch_data": row.has_watch_data,
        "sleep_min": minutes(row.sleep_s),
        "deep_min": minutes(row.deep_s),
        "rem_min": minutes(row.rem_s),
        "awake_min": minutes(row.awake_s),
        "hrv_ms": row.hrv_ms.map(|ms| rounded(ms, 0)),
        "resting_hr": row.resting_hr,
        "steps": row.steps,
        "weight_kg": row.weight_kg.map(|kg| rounded(kg, 1)),
    });
    with_issues(value, &row.issues)
}

/// Only there when something is doubtful.
fn with_issues(mut value: Value, issues: &[String]) -> Value {
    if !issues.is_empty() {
        value["issues"] = json!(issues);
    }
    value
}

/// Whole numbers are written without `.0`.
pub(crate) fn rounded(number: f64, places: usize) -> Value {
    serde_json::from_str(&format!("{number:.places$}")).unwrap_or_default()
}
