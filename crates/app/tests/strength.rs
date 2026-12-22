//! Entering exercises, plans and logs, as a person or Claude does it. All
//! values are invented.

// clippy.toml allows this in `#[test]` functions, but not in their helpers.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};

fn fitcoach(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fitcoach"))
        .args(args)
        .env("FITCOACH_HOME", home)
        .output()
        .unwrap()
}

fn out(output: &Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn err(output: &Output) -> Value {
    assert_eq!(output.status.code(), Some(2));
    serde_json::from_slice(&output.stderr).unwrap()
}

struct Athlete {
    _tmp: tempfile::TempDir,
    home: PathBuf,
    files: PathBuf,
    versions: std::cell::Cell<i64>,
}

impl Athlete {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("data");
        let files = tmp.path().join("files");
        std::fs::create_dir(&files).unwrap();
        Self {
            _tmp: tmp,
            home,
            files,
            versions: std::cell::Cell::new(0),
        }
    }

    fn run(&self, args: &[&str]) -> Output {
        fitcoach(&self.home, args)
    }

    /// Writes `value` to a file and runs the command with `--file` added,
    /// saved a second after the last one on 4 March 2030.
    fn with(&self, args: &[&str], value: &Value) -> Output {
        let file = self.files.join("input.json");
        std::fs::write(&file, value.to_string()).unwrap();
        let n = self.versions.get() + 1;
        self.versions.set(n);
        let saved_at = format!("2030-03-04T19:{:02}:{:02}Z", n / 60, n % 60);
        let mut all: Vec<&str> = args.to_vec();
        all.extend(["--file", file.to_str().unwrap(), "--saved-at", &saved_at]);
        self.run(&all)
    }

    fn catalog(&self) {
        let bench = json!({
            "format": 1, "by": "athlete", "name": "Dumbbell bench press", "mode": "reps",
            "load": "per_hand", "unilateral": false,
            "ids": { "garmin": "BENCH_PRESS/DUMBBELL_BENCH_PRESS" },
        });
        out(&self.with(&["exercise", "add", "bench"], &bench));
        let plank = json!({
            "format": 1, "by": "athlete", "name": "Side plank", "mode": "hold",
            "load": "none", "unilateral": true,
        });
        out(&self.with(&["exercise", "add", "side-plank"], &plank));
    }
}

fn log(minutes: &[i64]) -> Value {
    let sets: Vec<Value> = minutes
        .iter()
        .map(|m| {
            json!({
                "at": format!("2030-03-04T18:{m:02}:00Z"), "weight": 40.0, "unit": "lb",
                "reps": 10, "rir": 2,
            })
        })
        .collect();
    json!({
        "format": 1, "by": "athlete", "utc_offset_s": -25200,
        "exercises": [{ "exercise": "bench", "sets": sets }],
    })
}

#[test]
fn a_log_is_kept_once_however_often_it_is_sent() {
    let athlete = Athlete::new();
    athlete.catalog();
    let first = out(&athlete.with(&["log"], &log(&[5, 10])));
    assert_eq!(first["outcome"], "new");
    let id = first["id"].as_str().unwrap().to_owned();
    assert!(id.starts_with("log-20300304T180500-"), "{id}");
    assert_eq!(first["records"]["strength_sessions"], 1);
    // The phone lost the answer and sent it again.
    let again = out(&athlete.with(&["log"], &log(&[5, 10])));
    assert_eq!(
        (&again["id"], &again["outcome"]),
        (&json!(id), &json!("unchanged"))
    );
    let status = out(&athlete.run(&["status"]));
    assert_eq!(status["raw"]["sources"]["entered"]["fetches"], 3);
}

#[test]
fn a_correction_replaces_the_log_and_keeps_the_old_version() {
    let athlete = Athlete::new();
    athlete.catalog();
    out(&athlete.with(&["log", "upper"], &log(&[5])));
    let fixed = out(&athlete.with(&["log", "upper"], &log(&[5, 10, 15])));
    assert_eq!(fixed["outcome"], "new");
    let shown = out(&athlete.run(&["strength"]));
    assert_eq!(shown["sessions"][0]["sets"], 3);
    let status = out(&athlete.run(&["status"]));
    assert_eq!(status["raw"]["sources"]["entered"]["fetches"], 4);
}

#[test]
fn a_withdrawn_log_no_longer_counts() {
    let athlete = Athlete::new();
    athlete.catalog();
    out(&athlete.with(&["log", "upper"], &log(&[5])));
    let withdrawn = out(&athlete.run(&["withdraw", "log", "upper", "--by", "athlete"]));
    assert_eq!(withdrawn["records"]["strength_sessions"], 0);
    let missing = err(&athlete.run(&["withdraw", "log", "nope", "--by", "athlete"]));
    assert_eq!(missing["message"], "there is no strength_log nope");
}

#[test]
fn every_problem_is_named_and_nothing_is_kept() {
    let athlete = Athlete::new();
    athlete.catalog();
    let mut wrong = log(&[5]);
    wrong["exercises"][0]["sets"][0]["unit"] = Value::Null;
    wrong["exercises"].as_array_mut().unwrap().push(json!({
        "exercise": "side-plank", "sets": [{ "at": "2030-03-04T18:06:00Z", "hold_s": 20 }],
    }));
    let refused = err(&athlete.with(&["log", "upper"], &wrong));
    assert_eq!(refused["message"], "the strength log was not kept");
    assert_eq!(
        refused["problems"],
        json!([
            "exercises[0].sets[0].unit: needed with a weight",
            "exercises[1].sets[0].side: needed for a unilateral exercise",
        ])
    );
    let typo = err(&athlete.with(
        &["log"],
        &json!({ "format": 1, "by": "athlete", "oops": 1 }),
    ));
    assert!(
        typo["problems"][0]
            .as_str()
            .unwrap()
            .contains("unknown field")
    );
    let status = out(&athlete.run(&["status"]));
    assert_eq!(status["raw"]["sources"]["entered"]["fetches"], 2);
}

#[test]
fn the_catalog_keeps_its_ids_and_retires_instead_of_deleting() {
    let athlete = Athlete::new();
    athlete.catalog();
    let twice = err(&athlete.with(
        &["exercise", "add", "bench"],
        &json!({ "format": 1, "by": "athlete", "name": "x", "mode": "reps", "load": "total", "unilateral": false }),
    ));
    assert_eq!(twice["message"], "exercise bench already exists");
    let missing = err(&athlete.with(
        &["exercise", "change", "squat"],
        &json!({ "format": 1, "by": "athlete", "name": "x", "mode": "reps", "load": "total", "unilateral": false }),
    ));
    assert_eq!(missing["message"], "there is no exercise squat");
    out(&athlete.with(&["log", "upper"], &log(&[5])));
    out(&athlete.run(&["exercise", "retire", "bench", "--by", "claude"]));
    let listed = out(&athlete.run(&["exercise", "list"]));
    assert_eq!(listed["exercises"].as_array().unwrap().len(), 1);
    let all = out(&athlete.run(&["exercise", "list", "--retired"]));
    assert_eq!(all["exercises"][0]["id"], "bench");
    assert_eq!(all["exercises"][0]["retired"], true);
    // The old log still reads.
    assert_eq!(out(&athlete.run(&["strength"]))["sessions"][0]["sets"], 1);
}

#[test]
fn a_plan_and_its_log_are_linked_and_shown_in_pounds() {
    let athlete = Athlete::new();
    athlete.catalog();
    let plan = json!({
        "format": 1, "by": "claude", "date": "2030-03-04", "name": "Upper A",
        "exercises": [{ "exercise": "bench", "sets": 3, "reps": 10, "weight": 40.0, "unit": "lb" }],
    });
    let planned = out(&athlete.with(&["plan-session"], &plan));
    let plan_id = planned["id"].as_str().unwrap().to_owned();
    assert!(plan_id.starts_with("plan-20300304-"), "{plan_id}");
    let mut done = log(&[5, 10, 15]);
    done["planned"] = json!(plan_id);
    out(&athlete.with(&["log", "upper"], &done));
    out(&athlete.run(&["settings", "--weight-unit", "lb", "--by", "athlete"]));
    let shown = out(&athlete.run(&["strength"]));
    let session = &shown["sessions"][0];
    assert_eq!(
        session["planned"],
        json!({ "id": plan_id, "name": "Upper A" })
    );
    assert_eq!(
        session["exercises"][0],
        json!({ "exercise": "bench", "name": "Dumbbell bench press", "sets": ["40 lb × 10 @2", "40 lb × 10 @2", "40 lb × 10 @2"] })
    );
    let unknown = err(&athlete.with(
        &["log"],
        &json!({ "format": 1, "by": "athlete", "utc_offset_s": 0, "planned": "nope",
                 "exercises": [{ "exercise": "bench", "sets": [{ "at": "2030-03-04T18:00:00Z", "reps": 5 }] }] }),
    ));
    assert_eq!(
        unknown["problems"],
        json!(["planned: nope is not a planned session"])
    );
}

#[test]
fn the_default_answer_stays_small() {
    let athlete = Athlete::new();
    athlete.catalog();
    for day in 1..=12 {
        let mut session = log(&[5, 8, 11, 14, 17, 20]);
        for set in session["exercises"][0]["sets"].as_array_mut().unwrap() {
            let at = set["at"]
                .as_str()
                .unwrap()
                .replace("03-04", &format!("02-{day:02}"));
            set["at"] = at.into();
        }
        out(&athlete.with(&["log"], &session));
    }
    let output = athlete.run(&["strength"]);
    let shown = out(&output);
    assert_eq!((&shown["found"], &shown["shown"]), (&json!(12), &json!(10)));
    assert!(output.stdout.len() < 5_000, "{} bytes", output.stdout.len());
}
