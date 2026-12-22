//! Garmin activities, and suggestions from Garmin's exercise list.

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

/// Garmin exercises whose names share the most words with `name`, best
/// first: `(CATEGORY/NAME, display name)`. From Garmin's exercise list as
/// connectstack reads it. Only a suggestion: a person chooses.
#[must_use]
pub fn suggestions(name: &str, catalog: &Value, most: usize) -> Vec<(String, String)> {
    let words: Vec<String> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 1)
        .map(str::to_lowercase)
        .collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<(usize, usize, String, String)> = catalog["exercises"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|exercise| {
            let category = exercise["category"].as_str()?;
            let key = exercise["name"].as_str()?;
            let shown = text(&exercise["display_name"]).unwrap_or_else(|| key.replace('_', " "));
            let haystack: Vec<String> = shown
                .split(|c: char| !c.is_alphanumeric())
                .map(str::to_lowercase)
                .collect();
            let score = words.iter().filter(|w| haystack.contains(w)).count();
            (score > 0).then(|| (score, shown.len(), format!("{category}/{key}"), shown))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    scored
        .into_iter()
        .take(most)
        .map(|(_, _, id, shown)| (id, shown))
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn suggestions_rank_by_shared_words_then_brevity() {
        let catalog = json!({ "exercises": [
            { "category": "BENCH_PRESS", "name": "BARBELL_BENCH_PRESS", "display_name": "Barbell Bench Press" },
            { "category": "BENCH_PRESS", "name": "DUMBBELL_BENCH_PRESS", "display_name": "Dumbbell Bench Press" },
            { "category": "BENCH_PRESS", "name": "INCLINE_DUMBBELL_BENCH_PRESS", "display_name": "Incline Dumbbell Bench Press" },
            { "category": "SQUAT", "name": "GOBLET_SQUAT", "display_name": null },
        ]});
        let found = suggestions("Dumbbell bench press", &catalog, 2);
        assert_eq!(
            found,
            [
                (
                    "BENCH_PRESS/DUMBBELL_BENCH_PRESS".to_owned(),
                    "Dumbbell Bench Press".to_owned()
                ),
                (
                    "BENCH_PRESS/INCLINE_DUMBBELL_BENCH_PRESS".to_owned(),
                    "Incline Dumbbell Bench Press".to_owned()
                ),
            ]
        );
        assert_eq!(
            suggestions("goblet squat", &catalog, 5)[0].1,
            "GOBLET SQUAT"
        );
        assert_eq!(suggestions("", &catalog, 5), []);
    }
}
