//! Garmin activities.

use jiff::Timestamp;
use jiff::civil::DateTime;
use jiff::tz::Offset;
use serde_json::Value;

use crate::json::{positive, text};
use crate::merge::Session;
use crate::{Raw, Records, Sport};

pub(crate) fn sessions(raw: &Raw, records: &mut Records) -> Vec<Session> {
    let mut sessions = Vec::new();
    for (item, value) in &raw.garmin_activities {
        let id = format!("garmin:{item}");
        match session(id.clone(), value) {
            Ok(session) => sessions.push(session),
            Err(why) => records.cannot_read(id, "recording", why),
        }
    }
    sessions
}

fn session(id: String, value: &Value) -> Result<Session, &'static str> {
    let summary = &value["summaryDTO"];
    let start = local(&summary["startTimeGMT"]).ok_or("no start time")?;
    let start = Offset::UTC
        .to_timestamp(start)
        .map_err(|_| "its start time is out of range")?;
    let there = local(&summary["startTimeLocal"]).ok_or("no local start time")?;
    let offset = offset(start, there).ok_or("its local start time is out of range")?;
    let duration_s = summary["duration"]
        .as_f64()
        .filter(|s| s.is_finite() && *s >= 0.0)
        .ok_or("no duration")?;
    let source_sport = text(&value["activityTypeDTO"]["typeKey"]).ok_or("no sport")?;
    let indoors = ["indoor", "treadmill", "virtual", "lap_swimming"]
        .iter()
        .any(|part| source_sport.contains(part));
    let indoor = if indoors {
        Some(true)
    } else {
        // A position means outdoors. Without one it can be either.
        summary["startLatitude"].is_number().then_some(false)
    };
    let sport = Sport::from_source(&source_sport);
    Ok(Session {
        id,
        source: "garmin",
        sport,
        source_sport,
        indoor,
        title: text(&value["activityName"]),
        start,
        offset,
        elapsed_s: positive(&summary["elapsedDuration"])
            .unwrap_or(duration_s)
            .max(duration_s),
        duration_s,
        moving_s: positive(&summary["movingDuration"]),
        distance_m: positive(&summary["distance"]),
        // Zero metres climbed is a real answer: a flat run. At a resort the
        // lifts did most of it, and how much is not known.
        climb_m: summary["elevationGain"]
            .as_f64()
            .filter(|_| sport != Sport::Ski),
        avg_hr: positive(&summary["averageHR"]),
        max_hr: positive(&summary["maxHR"]),
        avg_power_w: positive(&summary["averagePower"]),
        multisport: value["isMultiSportParent"] == true,
    })
}

fn local(value: &Value) -> Option<DateTime> {
    value.as_str()?.parse().ok()
}

fn offset(start: Timestamp, there: DateTime) -> Option<Offset> {
    let there = Offset::UTC.to_timestamp(there).ok()?;
    let seconds = there.as_second() - start.as_second();
    Offset::from_seconds(i32::try_from(seconds).ok()?).ok()
}
