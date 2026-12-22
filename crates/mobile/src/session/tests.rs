//! Filling in a session and turning it into a log. All values invented.

#![allow(clippy::unwrap_used)]

use fitcoach_api::read;
use serde_json::json;

use super::*;

fn catalog() -> BTreeMap<String, Exercise> {
    let mut catalog = BTreeMap::new();
    for (id, value) in [
        (
            "bench",
            json!({ "format": 1, "by": "athlete", "name": "Bench", "mode": "reps",
                    "load": "per_hand", "unilateral": false }),
        ),
        (
            "row",
            json!({ "format": 1, "by": "athlete", "name": "Row", "mode": "reps",
                    "load": "per_hand", "unilateral": true }),
        ),
        (
            "side-plank",
            json!({ "format": 1, "by": "athlete", "name": "Side plank", "mode": "hold",
                    "load": "none", "unilateral": true, "start_side": "left" }),
        ),
    ] {
        catalog.insert(id.to_owned(), read(&value).unwrap());
    }
    catalog
}

fn plan() -> PlannedSession {
    read(&json!({
        "format": 1, "by": "claude", "date": "2030-03-04", "name": "Upper A", "rest_s": 120,
        "exercises": [
            { "exercise": "bench", "sets": 2, "reps": 10, "weight": 40.0, "unit": "lb" },
            { "exercise": "row", "sets": 2, "reps": 12 },
            { "exercise": "side-plank", "sets": 1, "hold_s": 20, "rest_s": 30 },
        ],
    }))
    .unwrap()
}

fn history() -> BTreeMap<String, Vec<Before>> {
    let before = |side, weight| Before {
        kind: Some("working".to_owned()),
        side: Some(side),
        weight: Some(weight),
        reps: Some(12),
        hold_s: None,
    };
    BTreeMap::from([(
        "row".to_owned(),
        vec![before(Side::Right, 35.0), before(Side::Left, 30.0)],
    )])
}

const START: i64 = 1_898_272_800_000; // 2030-02-25T18:00:00Z

fn session() -> Session {
    Session::from_plan(
        "plan-a",
        &plan(),
        &catalog(),
        &history(),
        Unit::Lb,
        START,
        -25_200,
    )
    .unwrap()
}

#[test]
fn a_plan_fills_every_set_with_last_time_where_it_gives_no_weight() {
    let s = session();
    let bench = &s.exercises[0].sets;
    assert_eq!(bench.len(), 2);
    assert!(
        bench
            .iter()
            .all(|x| x.weight == Some(40.0) && x.reps == Some(10))
    );
    // One side after the other, right first unless the exercise says.
    let row: Vec<_> = s.exercises[1]
        .sets
        .iter()
        .map(|x| (x.side, x.weight))
        .collect();
    assert_eq!(
        row,
        [
            (Some(Side::Right), Some(35.0)),
            (Some(Side::Left), Some(30.0)),
            (Some(Side::Right), Some(35.0)),
            (Some(Side::Left), Some(30.0)),
        ]
    );
    let plank = &s.exercises[2].sets;
    assert_eq!(plank[0].side, Some(Side::Left));
    assert_eq!(
        (plank[0].hold_s, plank[0].weight, plank[0].reps),
        (Some(20), None, None)
    );
    assert_eq!((s.rest(0), s.rest(2)), (120, 30));
}

#[test]
fn a_plan_in_kilograms_is_shown_in_pounds() {
    let mut plan = plan();
    plan.exercises[0].weight = Some(20.0);
    plan.exercises[0].unit = Some(Unit::Kg);
    let s = Session::from_plan("p", &plan, &catalog(), &history(), Unit::Lb, START, 0).unwrap();
    assert_eq!(s.exercises[0].sets[0].weight, Some(44.1));
}

#[test]
fn a_new_weight_carries_to_the_sets_still_to_do_on_that_side() {
    let mut s = session();
    s.confirm(1, 0, Some(START + 60_000)).unwrap();
    let heavier = Values {
        weight: Some(40.0),
        reps: Some(12),
        rir: Some(2),
        ..Values::default()
    };
    // The right side's second set: the first is done and stays as it was.
    s.edit(1, 2, heavier).unwrap();
    let row: Vec<_> = s.exercises[1].sets.iter().map(|x| x.weight).collect();
    assert_eq!(row, [Some(35.0), Some(30.0), Some(40.0), Some(30.0)]);
    let reps = Values {
        weight: Some(30.0),
        reps: Some(10),
        ..Values::default()
    };
    s.edit(1, 1, reps).unwrap();
    assert_eq!(s.exercises[1].sets[3].weight, Some(30.0));
    assert_eq!(s.exercises[1].sets[3].reps, Some(12));
}

#[test]
fn the_log_has_only_done_sets_each_at_its_own_time() {
    let mut s = session();
    s.confirm(0, 0, Some(START + 60_000)).unwrap();
    s.confirm(0, 1, Some(START + 240_000)).unwrap();
    s.confirm(2, 0, Some(START + 600_000)).unwrap();
    s.attach(
        0,
        Some(1),
        Attached {
            hash: "a".repeat(64),
            ext: "mov".to_owned(),
        },
    )
    .unwrap();
    let log = s.to_log(&catalog());
    let kept = fitcoach_api::kept(&log).unwrap();
    assert_eq!(
        kept,
        json!({
            "format": 1, "by": "athlete", "kind": "strength", "utc_offset_s": -25200,
            "planned": "plan-a",
            "exercises": [
                { "exercise": "bench", "sets": [
                    { "at": "2030-02-25T18:01:00Z", "weight": 40.0, "unit": "lb", "reps": 10 },
                    { "at": "2030-02-25T18:04:00Z", "weight": 40.0, "unit": "lb", "reps": 10,
                      "media": [{ "media": "a".repeat(64), "role": "form_check" }] },
                ]},
                { "exercise": "side-plank", "sets": [
                    { "at": "2030-02-25T18:10:00Z", "side": "left", "hold_s": 20 },
                ]},
            ],
        })
    );
    assert_eq!(s.files().len(), 1);
    assert_eq!(s.log_id(), "log-20300225T180000-000");
}

#[test]
fn sets_are_added_and_removed_but_a_done_one_stays() {
    let mut s = session();
    s.add_set(1).unwrap();
    assert_eq!(s.exercises[1].sets.len(), 6);
    assert_eq!(s.exercises[1].sets[4].side, Some(Side::Right));
    s.confirm(0, 0, Some(START)).unwrap();
    assert!(s.remove_set(0, 0).is_err());
    s.remove_set(0, 1).unwrap();
    assert_eq!(s.exercises[0].sets.len(), 1);
    assert!(s.edit(9, 0, Values::default()).is_err());
}

#[test]
fn an_added_exercise_starts_from_its_last_session() {
    let catalog = catalog();
    let mut s = Session::empty("Extra", Kind::Strength, Unit::Lb, START, 0);
    s.add_exercise("row", &catalog["row"], &history()["row"]);
    s.add_exercise("bench", &catalog["bench"], &[]);
    let row: Vec<_> = s.exercises[0]
        .sets
        .iter()
        .map(|x| (x.side, x.weight, x.reps))
        .collect();
    assert_eq!(
        row,
        [
            (Some(Side::Right), Some(35.0), Some(12)),
            (Some(Side::Left), Some(30.0), Some(12)),
        ]
    );
    assert_eq!(s.exercises[1].sets.len(), 1);
    assert_eq!(s.exercises[1].sets[0].weight, None);
}
