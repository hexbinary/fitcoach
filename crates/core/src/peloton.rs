//! Peloton workouts.

use std::collections::BTreeMap;

use jiff::Timestamp;
use jiff::tz::Offset;
use serde_json::Value;

use crate::json::{positive, text};
use crate::merge::Session;
use crate::{Raw, Records, Sport};

pub(crate) fn sessions(raw: &Raw, records: &mut Records) -> Vec<Session> {
    let graphs: BTreeMap<&str, &Value> = raw
        .peloton_graphs
        .iter()
        .map(|(item, value)| (item.as_str(), value))
        .collect();
    let mut sessions = Vec::new();
    for (item, value) in &raw.peloton_workouts {
        // Still going on. A later sync brings the finished one.
        if value["status"] == "IN_PROGRESS" {
            continue;
        }
        let id = format!("peloton:{item}");
        let graph = graphs.get(item.as_str()).copied().unwrap_or(&Value::Null);
        match session(id.clone(), value, graph) {
            Ok(mut session) => {
                if let Some((zone, offset)) = zone_offset(value, session.start)
                    && offset != session.offset
                {
                    let apart = (session.offset.seconds() - offset.seconds()).abs() / 60;
                    records.doubt(
                        &id,
                        "utc_offset_s",
                        &format!("the bike's clock was {apart} minutes off its time zone, {zone}"),
                    );
                    session.offset = offset;
                }
                sessions.push(session);
            }
            Err(why) => records.cannot_read(id, "recording", why),
        }
    }
    sessions
}

fn session(id: String, value: &Value, graph: &Value) -> Result<Session, &'static str> {
    let start = seconds(&value["start_time"]).ok_or("no start time")?;
    let end = seconds(&value["end_time"]).ok_or("no end time")?;
    let elapsed_s = end.duration_since(start).as_secs_f64();
    if elapsed_s < 0.0 {
        return Err("it ends before it starts");
    }
    let source_sport = text(&value["fitness_discipline"]).ok_or("no sport")?;
    let metric = |name: &str, field: &str| {
        let metrics = graph["metrics"].as_array()?;
        let metric = metrics.iter().find(|m| m["slug"] == name)?;
        positive(&metric[field])
    };
    Ok(Session {
        id,
        source: "peloton",
        sport: Sport::from_source(&source_sport),
        source_sport,
        indoor: value["is_outdoor"].as_bool().map(|outdoors| !outdoors),
        title: text(&value["ride"]["title"]).or_else(|| text(&value["name"])),
        start,
        offset: offset(value).ok_or("no local time")?,
        elapsed_s,
        duration_s: positive(&value["pause_time_elapsed"])
            .filter(|paused| *paused < elapsed_s)
            .map_or(elapsed_s, |paused| elapsed_s - paused),
        moving_s: None,
        distance_m: distance(graph),
        climb_m: None,
        avg_hr: metric("heart_rate", "average_value"),
        max_hr: metric("heart_rate", "max_value"),
        avg_power_w: metric("output", "average_value"),
        multisport: false,
    })
}

fn seconds(value: &Value) -> Option<Timestamp> {
    Timestamp::from_second(value.as_i64()?).ok()
}

/// The offset from the time zone the workout names, which doesn't depend
/// on the bike's clock being right. `Etc/UTC` is what a workout says when
/// it knows nothing better, so it counts as no zone.
fn zone_offset(value: &Value, at: Timestamp) -> Option<(&str, Offset)> {
    let name = value["timezone"].as_str()?;
    if matches!(name, "Etc/UTC" | "UTC" | "Etc/GMT" | "GMT") {
        return None;
    }
    let zone = jiff::tz::TimeZone::get(name).ok()?;
    Some((name, zone.to_offset(at)))
}

/// The bike says what its own clock showed when the workout was made. The
/// two are written up to a second apart, so it is rounded to the minute.
fn offset(value: &Value) -> Option<Offset> {
    let there = value["device_time_created_at"].as_i64()?;
    let apart = there.checked_sub(value["created_at"].as_i64()?)?;
    let minutes = apart.checked_add(30)?.div_euclid(60);
    Offset::from_seconds(i32::try_from(minutes.checked_mul(60)?).ok()?).ok()
}

/// In the unit of the athlete's own settings.
fn distance(graph: &Value) -> Option<f64> {
    let summaries = graph["summaries"].as_array()?;
    let distance = summaries.iter().find(|s| s["slug"] == "distance")?;
    let metres = match distance["display_unit"].as_str()? {
        "km" => 1000.0,
        "mi" => 1609.344,
        _ => return None,
    };
    Some(positive(&distance["value"])? * metres)
}
