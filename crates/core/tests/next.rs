//! Worked examples of the suggested next weight. All values are invented.

#![allow(clippy::unwrap_used, clippy::float_cmp)]

use fitcoach_api::{Exercise, Side, Unit, read};
use fitcoach_core::next::{Asked, DoneSet, Last, Next, Step, next};
use jiff::civil::{Date, date};
use serde_json::{Value, json};

const DONE: Date = date(2030, 3, 4);
const SOON: Date = date(2030, 3, 7);

fn exercise(change: impl FnOnce(&mut Value)) -> Exercise {
    let mut value = json!({
        "format": 1, "by": "athlete", "name": "Press", "mode": "reps",
        "load": "per_hand", "unilateral": false,
    });
    change(&mut value);
    read(&value).unwrap()
}

fn set(weight: f64, reps: u32, rir: Option<u8>) -> DoneSet {
    DoneSet {
        side: None,
        weight: Some(weight),
        reps: Some(reps),
        rir,
    }
}

fn on(side: Side, set: DoneSet) -> DoneSet {
    DoneSet {
        side: Some(side),
        ..set
    }
}

/// Two sets of ten were planned.
fn after(exercise: &Exercise, sets: &[DoneSet], today: Date, unit: Unit) -> Option<Next> {
    let asked = Some(Asked { sets: 2, reps: 10 });
    next(
        exercise,
        &Last {
            date: DONE,
            sets,
            asked,
        },
        today,
        unit,
    )
}

#[test]
fn the_rule_s_table() {
    let press = exercise(|_| {});
    // weight, reps of the last set, its reserve: what comes next.
    let cases = [
        (20.0, 10, Some(0), Step::Stay, 20.0),
        (20.0, 10, Some(1), Step::Raise, 22.5),
        (25.0, 10, Some(2), Step::Raise, 27.5),
        (30.0, 10, Some(2), Step::Raise, 35.0),
        (20.0, 10, Some(3), Step::Raise, 25.0),
        (30.0, 10, Some(4), Step::Raise, 40.0),
        (30.0, 9, Some(2), Step::Stay, 30.0),
        (30.0, 9, Some(3), Step::Stay, 30.0),
        (30.0, 10, None, Step::Stay, 30.0),
    ];
    for (weight, reps, rir, step, expected) in cases {
        let sets = [set(weight, 10, None), set(weight, reps, rir)];
        let found = after(&press, &sets, SOON, Unit::Lb).unwrap();
        assert_eq!(
            (found.step, found.weight),
            (step, Some(expected)),
            "{weight} × {reps} @{rir:?}"
        );
    }
    let sets = [set(12.0, 10, None), set(12.0, 10, Some(2))];
    assert_eq!(
        after(&press, &sets, SOON, Unit::Kg).unwrap().weight,
        Some(13.0)
    );
}

#[test]
fn what_is_not_known_never_raises_it() {
    let press = exercise(|_| {});
    let good = [set(30.0, 10, None), set(30.0, 10, Some(2))];
    let unplanned = Last {
        date: DONE,
        sets: &good,
        asked: None,
    };
    assert_eq!(
        next(&press, &unplanned, SOON, Unit::Lb).unwrap().step,
        Step::Stay
    );
    // A set short, reps not recorded, and a lighter last set.
    let no_reps = DoneSet {
        reps: None,
        ..set(30.0, 10, None)
    };
    for sets in [
        vec![set(30.0, 10, Some(2))],
        vec![no_reps, set(30.0, 10, Some(2))],
        vec![set(30.0, 10, Some(1)), set(20.0, 10, Some(3))],
    ] {
        let found = after(&press, &sets, SOON, Unit::Lb).unwrap();
        assert_eq!(
            (found.step, found.weight),
            (Step::Stay, Some(30.0)),
            "{sets:?}"
        );
    }
}

#[test]
fn the_harder_side_decides() {
    let row = exercise(|e| e["unilateral"] = json!(true));
    let sets = |left: Option<u8>, right: Option<u8>| {
        [
            on(Side::Right, set(30.0, 10, None)),
            on(Side::Left, set(30.0, 10, None)),
            on(Side::Right, set(30.0, 10, right)),
            on(Side::Left, set(30.0, 10, left)),
        ]
    };
    let step = |sets: &[DoneSet]| after(&row, sets, SOON, Unit::Lb).unwrap();
    assert_eq!(step(&sets(Some(1), Some(3))).weight, Some(35.0));
    assert_eq!(step(&sets(Some(3), Some(0))).step, Step::Stay);
    assert_eq!(step(&sets(None, Some(3))).step, Step::Stay);
    assert_eq!(step(&sets(Some(2), Some(2))[..3]).step, Step::Stay);
    let one_side = [on(Side::Right, set(30.0, 10, Some(2)))];
    assert_eq!(step(&one_side).step, Step::Stay);
}

#[test]
fn after_three_weeks_away_it_says_nothing() {
    let press = exercise(|_| {});
    let sets = [set(30.0, 10, None), set(30.0, 10, Some(3))];
    let at = |today| after(&press, &sets, today, Unit::Lb).unwrap();
    assert_eq!(at(date(2030, 3, 25)).step, Step::Raise);
    let late = at(date(2030, 5, 4));
    assert_eq!((late.step, late.weight), (Step::Unknown, None));
    assert!(late.why.contains("61 days"), "{}", late.why);
}

#[test]
fn a_clinician_s_exercise_and_one_without_weight_get_none() {
    let sets = [set(30.0, 10, None), set(30.0, 10, Some(3))];
    let given = exercise(|e| {
        e["clinician"] =
            json!({ "text": "Stay light.", "who": "the physio", "date": "2030-01-05" });
    });
    let hold = exercise(|e| e["mode"] = json!("hold"));
    let band = exercise(|e| e["load"] = json!("none"));
    for one in [given, hold, band] {
        assert_eq!(after(&one, &sets, SOON, Unit::Lb), None);
    }
    let bodyweight = DoneSet {
        weight: None,
        ..sets[1]
    };
    assert_eq!(
        after(&exercise(|_| {}), &[bodyweight], SOON, Unit::Lb),
        None
    );
}
