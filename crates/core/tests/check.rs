//! Whether entered data is accepted. All values are invented.

// clippy.toml allows this in `#[test]` functions, but not in their helpers.
#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, BTreeSet};

use fitcoach_api::{Exercise, Media, PlannedSession, StrengthLog, read};
use fitcoach_core::check::{self, Known};
use serde_json::{Value, json};

const PHOTO: &str = "0000000000000000000000000000000000000000000000000000000000000001";

fn catalog() -> BTreeMap<String, Exercise> {
    let entry = |name: &str, mode: &str, load: &str, unilateral: bool| -> Exercise {
        read(&json!({
            "format": 1, "by": "athlete", "name": name, "mode": mode, "load": load,
            "unilateral": unilateral,
        }))
        .unwrap()
    };
    let mut retired = entry("Old curl", "reps", "per_hand", false);
    retired.retired = true;
    BTreeMap::from([
        (
            "bench".to_owned(),
            entry("Dumbbell bench press", "reps", "per_hand", false),
        ),
        (
            "split-squat".to_owned(),
            entry("Split squat", "reps", "per_hand", true),
        ),
        (
            "side-plank".to_owned(),
            entry("Side plank", "hold", "none", true),
        ),
        (
            "clam".to_owned(),
            entry("Clamshell", "to_fatigue", "none", true),
        ),
        ("old-curl".to_owned(), retired),
    ])
}

fn problems(value: &Value) -> Vec<String> {
    let exercises = catalog();
    let planned = BTreeSet::from(["upper-a".to_owned()]);
    let media = BTreeSet::from([PHOTO.to_owned()]);
    let known = Known {
        exercises: &exercises,
        planned: &planned,
        media: &media,
        saved_at: "2030-03-04T19:00:00Z".parse().unwrap(),
    };
    let log: StrengthLog = read(value).unwrap();
    check::log(&log, &known)
}

fn log(exercise: &str, set: &Value) -> Value {
    json!({
        "format": 1, "by": "athlete", "utc_offset_s": -25200,
        "exercises": [{ "exercise": exercise, "sets": [set] }],
    })
}

#[test]
fn a_plain_log_is_accepted() {
    let set =
        json!({ "at": "2030-03-04T18:05:00Z", "weight": 40.0, "unit": "lb", "reps": 10, "rir": 2 });
    assert_eq!(problems(&log("bench", &set)), Vec::<String>::new());
    let mut planned = log(
        "bench",
        &json!({ "at": "2030-03-04T18:05:00Z", "reps": 10 }),
    );
    planned["planned"] = json!("upper-a");
    planned["media"] = json!([{ "media": PHOTO, "role": "form_check" }]);
    assert_eq!(problems(&planned), Vec::<String>::new());
}

#[test]
fn each_mode_needs_its_own_measure() {
    let at = "2030-03-04T18:05:00Z";
    let cases = [
        (log("bench", &json!({ "at": at })), "reps needed"),
        (
            log(
                "side-plank",
                &json!({ "at": at, "side": "left", "reps": 3 }),
            ),
            "hold_s needed",
        ),
        (
            log(
                "side-plank",
                &json!({ "at": at, "side": "left", "hold_s": 20, "rir": 1 }),
            ),
            "rir: only for a reps",
        ),
        (
            log("clam", &json!({ "at": at, "side": "right" })),
            "reps or fatigue needed",
        ),
        (
            log("bench", &json!({ "at": at, "reps": 8, "fatigue": "some" })),
            "fatigue: only",
        ),
        (
            log("bench", &json!({ "at": at, "reps": 8, "hold_s": 10 })),
            "hold_s: only for a hold",
        ),
        (
            log("bench", &json!({ "at": at, "reps": 8, "rir": 9 })),
            "rir: 0 to 5",
        ),
    ];
    for (value, expected) in cases {
        let found = problems(&value);
        assert!(
            found.iter().any(|p| p.contains(expected)),
            "{expected}: {found:?}"
        );
    }
    let fine = log(
        "clam",
        &json!({ "at": at, "side": "right", "fatigue": "form_lost" }),
    );
    assert_eq!(problems(&fine), Vec::<String>::new());
}

#[test]
fn sides_belong_to_unilateral_exercises_only() {
    let at = "2030-03-04T18:05:00Z";
    let missing = problems(&log("split-squat", &json!({ "at": at, "reps": 8 })));
    assert_eq!(
        missing,
        ["exercises[0].sets[0].side: needed for a unilateral exercise"]
    );
    let extra = problems(&log(
        "bench",
        &json!({ "at": at, "reps": 8, "side": "left" }),
    ));
    assert_eq!(
        extra,
        ["exercises[0].sets[0].side: only for a unilateral exercise"]
    );
}

#[test]
fn weights_need_a_unit_and_a_plausible_size() {
    let at = "2030-03-04T18:05:00Z";
    let cases = [
        (
            json!({ "at": at, "reps": 8, "weight": 40.0 }),
            "unit: needed",
        ),
        (
            json!({ "at": at, "reps": 8, "unit": "lb" }),
            "a unit without a weight",
        ),
        (
            json!({ "at": at, "reps": 8, "weight": 6000.0, "unit": "lb" }),
            "0 to 2500 kg",
        ),
        (
            json!({ "at": at, "reps": 8, "weight": -5.0, "unit": "kg" }),
            "0 to 2500 kg",
        ),
    ];
    for (set, expected) in cases {
        let found = problems(&log("bench", &set));
        assert!(
            found.iter().any(|p| p.contains(expected)),
            "{expected}: {found:?}"
        );
    }
    let banded = log(
        "side-plank",
        &json!({ "at": at, "side": "left", "hold_s": 20, "weight": 5.0, "unit": "lb" }),
    );
    assert!(
        problems(&banded)
            .iter()
            .any(|p| p.contains("has no weight"))
    );
}

#[test]
fn unknown_references_and_bad_times_are_named() {
    let mut value = log(
        "deadlift",
        &json!({ "at": "2030-03-04T18:05:00Z", "reps": 5 }),
    );
    value["planned"] = json!("lower-z");
    value["recording"] = json!("strava:1");
    value["utc_offset_s"] = json!(90_000);
    value["media"] = json!([{ "media": "abc", "role": "form_check" }]);
    let found = problems(&value);
    for expected in [
        "exercises[0].exercise: deadlift is not in the catalog",
        "planned: lower-z is not a planned session",
        "recording: garmin:<id> or peloton:<id>",
        "utc_offset_s: whole minutes, at most 14 hours from UTC",
        "media[0].media: a SHA-256 in lowercase hex",
    ] {
        assert!(found.iter().any(|p| p == expected), "{expected}: {found:?}");
    }
    let future = problems(&log(
        "bench",
        &json!({ "at": "2030-03-04T20:00:00Z", "reps": 5 }),
    ));
    assert_eq!(future, ["exercises[0].sets[0].at: after the log was saved"]);
    let retired_still_logs = log(
        "old-curl",
        &json!({ "at": "2030-03-04T18:05:00Z", "reps": 5 }),
    );
    assert_eq!(problems(&retired_still_logs), Vec::<String>::new());
}

#[test]
fn a_planned_session_is_checked_against_the_catalog() {
    let exercises = catalog();
    let none = BTreeSet::new();
    let known = Known {
        exercises: &exercises,
        planned: &none,
        media: &none,
        saved_at: "2030-03-04T19:00:00Z".parse().unwrap(),
    };
    let session: PlannedSession = read(&json!({
        "format": 1, "by": "claude", "date": "2030-03-05", "name": "Upper A",
        "exercises": [
            { "exercise": "bench", "sets": 3, "reps": 10, "weight": 40.0, "unit": "lb" },
            { "exercise": "side-plank", "sets": 2 },
            { "exercise": "old-curl", "sets": 0 },
        ],
    }))
    .unwrap();
    assert_eq!(
        check::planned(&session, &known),
        [
            "exercises[1].hold_s: needed for a hold",
            "exercises[2].exercise: old-curl is retired",
            "exercises[2].sets: 1 to 50",
        ]
    );
}

#[test]
fn media_from_elsewhere_needs_its_credits() {
    let from = |origin: &str| -> Media {
        read(&json!({
            "format": 1, "by": "athlete", "type": "image", "ext": "jpg", "size": 1000,
            "origin": origin,
        }))
        .unwrap()
    };
    assert_eq!(check::media(&from("own")), Vec::<String>::new());
    assert_eq!(
        check::media(&from("elsewhere")),
        [
            "licence: needed for media from elsewhere",
            "author: needed for media from elsewhere",
            "source: needed for media from elsewhere",
        ]
    );
}

#[test]
fn ids_and_garmin_names_have_one_shape() {
    for fine in ["db-bench-press", "upper_a.2030-03-05", "A1"] {
        assert!(check::id(fine).is_empty(), "{fine}");
    }
    for wrong in ["", ".hidden", "with space", "a/b", &"x".repeat(65)] {
        assert_eq!(check::id(wrong).len(), 1, "{wrong}");
    }
    let exercises = catalog();
    let none = BTreeSet::new();
    let known = Known {
        exercises: &exercises,
        planned: &none,
        media: &none,
        saved_at: "2030-03-04T19:00:00Z".parse().unwrap(),
    };
    let with_ids = |garmin: &str| -> Exercise {
        read(&json!({
            "format": 1, "by": "athlete", "name": "Bench", "mode": "reps", "load": "per_hand",
            "unilateral": false, "ids": { "garmin": garmin },
        }))
        .unwrap()
    };
    assert_eq!(
        check::exercise(&with_ids("BENCH_PRESS/DUMBBELL_BENCH_PRESS"), &known),
        Vec::<String>::new()
    );
    assert_eq!(
        check::exercise(&with_ids("BENCH_PRESS"), &known),
        Vec::<String>::new()
    );
    assert_eq!(check::exercise(&with_ids("bench press"), &known).len(), 1);
}
