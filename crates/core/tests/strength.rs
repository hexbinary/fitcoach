//! Strength and physio sessions from logs and the watch (ADR-0004). All
//! values are invented.

// clippy.toml allows this in `#[test]` functions, but not in their helpers.
#![allow(clippy::unwrap_used)]

use fitcoach_core::{Raw, Records, Sport, StrengthSession, clean};
use serde_json::{Value, json};

/// A Garmin activity starting at 18:00 UTC plus `minute`, seven hours
/// behind UTC.
fn garmin(id: &str, sport: &str, minute: i64, minutes: f64) -> (String, Value) {
    let time = |hour: i64| {
        format!(
            "2030-03-04T{:02}:{:02}:00.0",
            hour + minute.div_euclid(60),
            minute.rem_euclid(60)
        )
    };
    let value = json!({
        "activityName": "Strength",
        "activityTypeDTO": { "typeKey": sport },
        "isMultiSportParent": false,
        "summaryDTO": {
            "startTimeGMT": time(18),
            "startTimeLocal": time(11),
            "duration": minutes * 60.0,
            "elapsedDuration": minutes * 60.0,
            "averageHR": 110.0,
            "maxHR": 140.0,
        }
    });
    (id.to_owned(), value)
}

/// When `minute` after 18:00 UTC is.
fn at(minute: i64) -> String {
    let base = "2030-03-04T18:00:00Z".parse::<jiff::Timestamp>().unwrap();
    base.checked_add(jiff::SignedDuration::from_mins(minute))
        .unwrap()
        .to_string()
}

fn exercise(id: &str, mode: &str, unilateral: bool, garmin: Option<&str>) -> (String, Value) {
    let mut value = json!({
        "format": 1, "by": "athlete", "name": id, "mode": mode,
        "load": if mode == "reps" { "per_hand" } else { "none" }, "unilateral": unilateral,
    });
    if let Some(garmin) = garmin {
        value["ids"] = json!({ "garmin": garmin });
    }
    (id.to_owned(), value)
}

/// A bench press log with a set at each minute after 18:00 UTC.
fn lift(id: &str, minutes: &[i64]) -> (String, Value) {
    let sets: Vec<Value> = minutes
        .iter()
        .map(|m| json!({ "at": at(*m), "weight": 40.0, "unit": "lb", "reps": 10, "rir": 2 }))
        .collect();
    let value = json!({
        "format": 1, "by": "athlete", "utc_offset_s": -25200,
        "exercises": [{ "exercise": "bench", "sets": sets }],
    });
    (id.to_owned(), value)
}

fn physio(id: &str, minutes: &[i64]) -> (String, Value) {
    let sets: Vec<Value> = minutes
        .iter()
        .map(|m| json!({ "at": at(*m), "side": "right", "hold_s": 20 }))
        .collect();
    let value = json!({
        "format": 1, "by": "athlete", "kind": "physio", "utc_offset_s": -25200,
        "exercises": [{ "exercise": "side-plank", "sets": sets }],
    });
    (id.to_owned(), value)
}

fn build(garmin: Vec<(String, Value)>, logs: Vec<(String, Value)>) -> Records {
    clean(&Raw {
        garmin_activities: garmin,
        entered_exercises: vec![
            exercise(
                "bench",
                "reps",
                false,
                Some("BENCH_PRESS/DUMBBELL_BENCH_PRESS"),
            ),
            exercise("side-plank", "hold", true, None),
        ],
        entered_logs: logs,
        ..Raw::default()
    })
}

fn session<'a>(records: &'a Records, id: &str) -> &'a StrengthSession {
    records
        .strength_sessions
        .iter()
        .find(|s| s.id == id)
        .unwrap()
}

fn doubts(records: &Records, about: &str) -> Vec<String> {
    let found = records.issues.iter().filter(|i| i.about == about);
    found.map(|i| i.reason.clone()).collect()
}

#[test]
fn a_log_joins_the_recording_at_the_same_time() {
    let records = build(
        vec![garmin("1", "strength_training", 0, 45.0)],
        vec![lift("upper", &[5, 10, 15])],
    );
    let joined = session(&records, "entered:upper");
    assert_eq!(joined.activity_id.as_deref(), Some("garmin:1"));
    assert_eq!(joined.joined, "same time");
    assert_eq!(joined.local_date.to_string(), "2030-03-04");
    assert_eq!(records.activities.len(), 1);
    let sets: Vec<_> = records
        .strength_sets
        .iter()
        .filter(|s| s.session_id == "entered:upper")
        .collect();
    assert_eq!(sets.len(), 3);
    assert_eq!((sets[0].weight, sets[0].unit), (Some(40.0), Some("lb")));
    assert!((sets[0].weight_kg.unwrap() - 18.143_694_8).abs() < 1e-9);
    assert!(records.issues.is_empty(), "{:?}", records.issues);
}

/// The earlier coach matched by date: a physio log on the day of a lift
/// was written over the lift's sets.
#[test]
fn a_physio_log_on_the_day_of_a_lift_stays_apart() {
    let records = build(
        vec![garmin("1", "strength_training", 0, 45.0)],
        // The physio session was ten hours earlier, without the watch.
        vec![
            physio("morning", &[-600, -598, -596]),
            lift("upper", &[5, 30]),
        ],
    );
    let morning = session(&records, "entered:morning");
    assert_eq!(morning.activity_id, None);
    assert_eq!(morning.kind, "physio");
    assert_eq!(
        session(&records, "entered:upper").activity_id.as_deref(),
        Some("garmin:1")
    );
    let own = records
        .activities
        .iter()
        .find(|a| a.id == "entered:morning")
        .unwrap();
    assert_eq!(own.sport, Sport::Mobility);
    assert_eq!((own.duration_s, own.elapsed_s), (None, None));
    assert_eq!(own.local_date.to_string(), "2030-03-04");
}

#[test]
fn sets_entered_hours_later_are_not_guessed() {
    let records = build(
        vec![garmin("1", "strength_training", 0, 45.0)],
        vec![lift("late", &[5, 10, 432])],
    );
    assert_eq!(session(&records, "entered:late").activity_id, None);
    let found = doubts(&records, "entered:late");
    assert!(found[0].contains("more than 3 hours"), "{found:?}");
}

#[test]
fn two_recordings_at_the_time_of_one_log_are_not_guessed() {
    let records = build(
        vec![
            garmin("1", "strength_training", 0, 30.0),
            garmin("2", "strength_training", 40, 30.0),
        ],
        vec![lift("upper", &[20, 50])],
    );
    assert_eq!(session(&records, "entered:upper").activity_id, None);
    assert!(doubts(&records, "entered:upper")[0].contains("overlaps 2 recordings"));
}

#[test]
fn two_logs_at_the_time_of_one_recording_are_not_guessed() {
    let records = build(
        vec![garmin("1", "strength_training", 0, 60.0)],
        vec![lift("a", &[5, 10]), lift("b", &[20, 25])],
    );
    for id in ["entered:a", "entered:b"] {
        assert_eq!(session(&records, id).activity_id, None);
        assert!(doubts(&records, id)[0].contains("garmin:1 is also at the time of"));
    }
}

#[test]
fn a_log_without_a_recording_is_its_own_activity() {
    let records = build(
        vec![garmin("1", "running", 0, 30.0)],
        vec![lift("home", &[100, 110])],
    );
    let home = session(&records, "entered:home");
    assert_eq!(home.activity_id, None);
    assert_eq!(home.joined, "on its own: no recording at that time");
    assert!(
        records
            .activities
            .iter()
            .any(|a| a.id == "entered:home" && a.sport == Sport::Strength)
    );
    assert_eq!(records.issues, []);
}

#[test]
fn a_recording_named_by_the_athlete_always_wins() {
    let mut named = lift("late", &[5, 10, 432]);
    named.1["recording"] = json!("garmin:1");
    let records = build(vec![garmin("1", "strength_training", 0, 45.0)], vec![named]);
    let late = session(&records, "entered:late");
    assert_eq!(late.activity_id.as_deref(), Some("garmin:1"));
    assert_eq!(late.joined, "named by the athlete");

    let mut unknown = lift("lost", &[5]);
    unknown.1["recording"] = json!("garmin:9");
    let records = build(vec![], vec![unknown]);
    assert!(doubts(&records, "entered:lost")[0].contains("garmin:9, is not known"));
}

#[test]
fn a_withdrawn_log_no_longer_counts() {
    let mut gone = lift("oops", &[5]);
    gone.1["withdrawn"] = json!(true);
    let records = build(vec![garmin("1", "strength_training", 0, 45.0)], vec![gone]);
    assert_eq!(records.strength_sessions, []);
    assert_eq!(records.strength_sets, []);
}

#[test]
fn the_watch_sets_count_when_nothing_was_logged() {
    let sets = json!({ "activityId": 1, "exerciseSets": [
        { "setType": "ACTIVE", "exercises": [{ "category": "BENCH_PRESS", "name": "DUMBBELL_BENCH_PRESS" }],
          "repetitionCount": 8, "weight": 20000.0, "startTime": "2030-03-04T18:02:00.0" },
        { "setType": "REST", "exercises": [], "startTime": "2030-03-04T18:03:00.0" },
        { "setType": "ACTIVE", "exercises": [{ "category": "SQUAT", "name": null }],
          "repetitionCount": 10, "weight": 0.0, "startTime": "2030-03-04T18:05:00.0" },
    ]});
    let raw = Raw {
        garmin_activities: vec![garmin("1", "strength_training", 0, 45.0)],
        garmin_exercise_sets: vec![("1".to_owned(), sets.clone())],
        entered_exercises: vec![exercise(
            "bench",
            "reps",
            false,
            Some("BENCH_PRESS/DUMBBELL_BENCH_PRESS"),
        )],
        ..Raw::default()
    };
    let records = clean(&raw);
    let watch = session(&records, "garmin:1");
    assert_eq!(
        (watch.source, watch.activity_id.as_deref()),
        ("watch", Some("garmin:1"))
    );
    let found = &records.strength_sets;
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].exercise_id.as_deref(), Some("bench"));
    assert_eq!(found[0].weight_kg, Some(20.0));
    assert_eq!(found[1].watch_exercise.as_deref(), Some("SQUAT"));
    assert_eq!(
        (found[1].exercise_id.as_ref(), found[1].weight_kg),
        (None, None)
    );

    // Once a log covers the session, the watch's guesses step aside.
    let logged = clean(&Raw {
        entered_logs: vec![lift("upper", &[2, 5])],
        ..raw
    });
    assert_eq!(logged.strength_sessions.len(), 1);
    assert_eq!(logged.strength_sessions[0].id, "entered:upper");
}

#[test]
fn a_plan_knows_which_log_carried_it_out() {
    let plan = json!({
        "format": 1, "by": "claude", "date": "2030-03-04", "name": "Upper A",
        "exercises": [{ "exercise": "bench", "sets": 3, "reps": 10, "weight": 40.0, "unit": "lb" }],
    });
    let mut log = lift("upper", &[5]);
    log.1["planned"] = json!("upper-a");
    let records = clean(&Raw {
        entered_exercises: vec![exercise("bench", "reps", false, None)],
        entered_planned: vec![("upper-a".to_owned(), plan)],
        entered_logs: vec![log],
        ..Raw::default()
    });
    assert_eq!(records.planned[0].done_by.as_deref(), Some("upper"));
    assert_eq!(records.planned[0].exercises[0].unit, Some("lb"));
    assert_eq!(records.exercises.len(), 1);
}

#[test]
fn the_same_data_always_gives_the_same_records() {
    let make = || {
        build(
            vec![garmin("1", "strength_training", 0, 45.0)],
            vec![lift("b", &[5, 10]), physio("a", &[-600])],
        )
    };
    assert_eq!(make(), make());
}
