//! One session in detail, efforts, body and limits, as a user or an agent
//! runs them. All values are invented.

// clippy.toml allows this in `#[test]` functions, but not in their helpers.
#![allow(clippy::unwrap_used)]

#[path = "../../core/tests/shared/fit.rs"]
mod fit;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use fit::{Moment, START_UNIX, recording};
use serde_json::{Value, json};

struct Athlete {
    tmp: tempfile::TempDir,
}

impl Athlete {
    fn new() -> Self {
        Self {
            tmp: tempfile::tempdir().unwrap(),
        }
    }

    fn landing(&self) -> PathBuf {
        self.tmp.path().join("landing")
    }

    fn put_bytes(&self, kind: &str, item: &str, ext: &str, bytes: &[u8]) {
        let folder = self.landing().join(kind).join(item);
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join(format!("2030-02-10T20-00-00.000Z.{ext}.zst"));
        std::fs::write(file, zstd::bulk::compress(bytes, 3).unwrap()).unwrap();
    }

    fn put(&self, kind: &str, item: &str, value: &Value) {
        self.put_bytes(kind, item, "json", value.to_string().as_bytes());
    }

    fn built(self) -> Self {
        let landing = self.landing();
        for args in [&["import-v2", landing.to_str().unwrap()][..], &["rebuild"]] {
            let out = self.run(args);
            assert!(out.status.success(), "{out:?}");
        }
        self
    }

    fn run(&self, args: &[&str]) -> Output {
        let home: &Path = &self.tmp.path().join("data");
        Command::new(env!("CARGO_BIN_EXE_fitcoach"))
            .args(args)
            .env("FITCOACH_HOME", home)
            .output()
            .unwrap()
    }

    /// The answer, which has to stay below this many bytes.
    fn told(&self, args: &[&str], most: usize) -> Value {
        let out = self.run(args);
        assert!(out.status.success(), "{args:?}: {out:?}");
        let size = out.stdout.len();
        assert!(size < most, "{args:?}: {size} bytes");
        serde_json::from_slice(&out.stdout).unwrap()
    }

    /// A run on this day of January, and its recording.
    fn run_on(&self, day: u32, minutes: u32, moments: &[Moment], laps: usize) {
        let time = format!("2030-01-{day:02}T00:00:00.0");
        let seconds = f64::from(minutes * 60);
        self.put(
            "garmin/activity",
            &day.to_string(),
            &json!({
                "activityName": "Run", "activityTypeDTO": { "typeKey": "trail_running" },
                "summaryDTO": {
                    "startTimeGMT": time, "startTimeLocal": time, "duration": seconds,
                    "movingDuration": seconds - 60.0, "distance": 5000.0, "averageHR": 125.0,
                    "startLatitude": 0.0,
                },
            }),
        );
        let file = recording(moments, &[]);
        self.put_bytes("garmin/activity_fit", &day.to_string(), "fit", &file);
        let lap = json!({
            "duration": 60.0, "elapsedDuration": 60.0, "distance": 150.0, "averageHR": 125.0,
            "maxHR": 130.0, "averageRunCadence": 160.0, "elevationGain": 12.0,
            "averagePower": 250.0, "intensityType": "INTERVAL",
        });
        let splits = json!({ "lapDTOs": vec![lap; laps] });
        self.put("garmin/activity_splits", &day.to_string(), &splits);
    }
}

/// Runs `on` seconds and walks 60, over and over, starting on a day.
fn intervals(day: u32, minutes: u32, on: u32) -> Vec<Moment> {
    let since = (day - 1) * 86_400;
    let moment = |second: u32| {
        let running = second % (on + 60) < on;
        Moment {
            second: since + second,
            hr: if running { 126 } else { 134 },
            steps: if running { 160 } else { 110 },
            speed: 2500,
            height: 1000,
            distance: second * 250,
        }
    };
    (0..minutes * 60).map(moment).collect()
}

#[test]
fn a_session_is_told_in_detail_and_briefly() {
    let athlete = Athlete::new();
    athlete.run_on(5, 30, &intervals(5, 30, 240), 1);
    let athlete = athlete.built();

    let told = athlete.told(&["session", "--hr", "120-130"], 3_000);
    assert_eq!(told["session"]["id"], "garmin:5");
    assert_eq!(told["garmin_moving_min"], 29);
    assert_eq!(told["measured_min"], 30);
    let hr = &told["heart_rate"];
    assert_eq!(
        (&hr["known_pct"], &hr["below_min"]),
        (&json!(100), &json!(0.0))
    );
    assert_eq!(
        (&hr["inside_min"], &hr["above_min"]),
        (&json!(24.0), &json!(6.0))
    );
    assert_eq!(hr["longest_above_min"], 1.0);
    let running = &told["running"];
    assert_eq!(
        (&running["run_bouts"], &running["longest_run_min"]),
        (&json!(6), &json!(4.0))
    );
    assert_eq!(running["while_running"]["pace_min_km"], "6:40");
    assert_eq!(running["while_running"]["left_pct"], 49.0);
    assert_eq!(
        running["bouts"][1],
        "4:00 walk 1:00, 6:40/km, hr 134, max 134, 250 W, cadence 110"
    );
    assert_eq!(told["thirds"].as_array().unwrap().len(), 3);
    assert_eq!(told.get("laps"), None, "one lap is no news");

    // Without a range of the athlete's own, that part is left out.
    let plain = athlete.told(&["session", "garmin:5"], 3_000);
    assert_eq!(plain["heart_rate"], json!({ "known_pct": 100 }));
    for wrong in [
        &["session", "garmin:99"][..],
        &["session", "--date", "2030-01-06"],
        &["session", "--hr", "130-120"],
        &["session", "--hr", "easy"],
        &["session", "garmin:5", "--sport", "run"],
        &["effort", "--sport", "run"],
        &["effort", "--sport", "strength", "--hr", "120-130"],
    ] {
        assert_eq!(athlete.run(wrong).status.code(), Some(2), "{wrong:?}");
    }
}

#[test]
fn the_longest_session_still_fits_in_a_conversation() {
    let athlete = Athlete::new();
    athlete.run_on(5, 600, &intervals(5, 600, 60), 120);
    let athlete = athlete.built();
    let told = athlete.told(&["session", "--hr", "120-130"], 8_000);
    assert_eq!(told["laps"].as_array().unwrap().len(), 30);
    assert_eq!(told["laps_left_out"], 90);
    assert_eq!(told["running"]["bouts_left_out"], 570);
    assert_eq!(told["running"]["run_bouts"], 300);
}

#[test]
fn a_recording_that_cannot_be_read_says_so() {
    let athlete = Athlete::new();
    athlete.run_on(5, 30, &intervals(5, 30, 240), 1);
    let whole = recording(&intervals(5, 30, 240), &[]);
    let cut = &whole[..whole.len() / 2];
    athlete.put_bytes("garmin/activity_fit", "5", "fit", cut);
    // A manual entry's file has nothing in it.
    athlete.run_on(6, 30, &[], 1);
    athlete.put_bytes("garmin/activity_fit", "6", "fit", &[0; 4]);
    let athlete = athlete.built();
    let told = athlete.told(&["session", "garmin:5"], 2_000);
    assert_eq!(told["unreadable"], json!(["garmin:5: it ends too early"]));
    assert_eq!(
        (&told["measured_min"], told.get("heart_rate")),
        (&json!(0), None)
    );
    let manual = athlete.told(&["session", "garmin:6"], 2_000);
    assert_eq!(
        (manual.get("unreadable"), &manual["measured_min"]),
        (None, &json!(0))
    );
}

#[test]
fn the_athletes_own_range_is_used_with_its_source() {
    let athlete = Athlete::new();
    for day in [2, 4, 6, 8] {
        athlete.run_on(day, 30, &intervals(day, 30, 240), 1);
    }
    let athlete = athlete.built();
    let set = |from: &str, value: &str| {
        let args = ["threshold", "set", "easy_hr", value, "--from", from];
        let why = [
            "--basis", "estimate", "--source", "a guess", "--by", "athlete",
        ];
        athlete.run(&[&args[..], &why].concat())
    };
    assert!(set("2030-01-01", "120-130").status.success());
    assert!(set("2030-01-07", "120-128").status.success());
    assert_eq!(
        set("2030-01-07", "128").status.code(),
        Some(2),
        "not a range"
    );
    assert_eq!(set("2030-01-07", "x").status.code(), Some(2));

    // Each session is read with the range of its own day.
    let high = |id: &str| athlete.told(&["session", id], 3_000)["heart_rate"]["range"].clone();
    assert_eq!(high("garmin:6")["high"], 130);
    assert_eq!(high("garmin:8")["high"], 128);
    assert_eq!(high("garmin:8")["from"]["source"], "a guess");

    let all = athlete.told(&["threshold", "list", "--date", "2030-01-08"], 1_000);
    let holds: Vec<&Value> = all["thresholds"].as_array().unwrap().iter().collect();
    assert_eq!(
        (&holds[0]["id"], &holds[0]["holds"]),
        (&json!("easy_hr-all-2030-01-07"), &json!(true))
    );
    assert_eq!(holds[1]["holds"], false);

    let told = athlete.told(&["effort", "--sport", "run", "--date", "2030-01-08"], 4_000);
    assert_eq!(told["range"]["high"], 128);
    assert_eq!(told["last_28_days"]["comparable_sessions"], 4);
    assert_eq!(told["last_28_days"]["median_pace_min_km"], "6:40");
    assert_eq!(told["28_days_before"]["median_pace_min_km"], Value::Null);
    let newest = &told["sessions"][0];
    assert_eq!(
        (&newest["date"], &newest["run_pct"]),
        (&json!("2030-01-08"), &json!(100))
    );
    // Fewer shown changes nothing in the medians.
    let one = athlete.told(
        &[
            "effort",
            "--sport",
            "run",
            "--date",
            "2030-01-08",
            "--limit",
            "1",
        ],
        2_000,
    );
    assert_eq!((&one["shown"], &one["found"]), (&json!(1), &json!(4)));
    assert_eq!(one["last_28_days"], told["last_28_days"]);

    let gone = athlete.run(&[
        "threshold",
        "withdraw",
        "easy_hr-all-2030-01-07",
        "--by",
        "athlete",
    ]);
    assert!(gone.status.success(), "{gone:?}");
    assert_eq!(high("garmin:8")["high"], 130);
}

#[test]
fn a_class_is_told_with_the_ride() {
    let athlete = Athlete::new();
    let seconds: Vec<i64> = (1..=1200).collect();
    let metric = |slug: &str, value: i64| json!({ "slug": slug, "values": vec![value; 1200], "average_value": value });
    // Sixty blocks, each with another target.
    let targets: Vec<Value> = (0..60_i64)
        .map(|n| {
            json!({
                "offsets": { "start": 60 + n * 20, "end": 79 + n * 20 },
                "metrics": [
                    { "name": "resistance", "lower": 30 + n % 2, "upper": 40 },
                    { "name": "cadence", "lower": 80, "upper": 90 },
                ],
            })
        })
        .collect();
    athlete.put(
        "peloton/workout",
        "a",
        &json!({
            "status": "COMPLETE", "fitness_discipline": "cycling", "start_time": START_UNIX,
            "end_time": START_UNIX + 1200, "created_at": START_UNIX,
            "device_time_created_at": START_UNIX, "is_outdoor": false,
            "ride": { "title": "Class", "pedaling_start_offset": 60 },
        }),
    );
    athlete.put(
        "peloton/performance_graph",
        "a",
        &json!({
            "seconds_since_pedaling_start": seconds,
            "metrics": [
                metric("resistance", 35), metric("cadence", 75), metric("output", 120),
                metric("heart_rate", 125),
            ],
            "target_metrics_performance_data": { "target_metrics": targets },
        }),
    );
    let athlete = athlete.built();
    let told = athlete.told(&["session", "--hr", "120-130"], 4_500);
    let class = &told["class"][0];
    assert_eq!(
        class["in_range_pct"],
        json!({ "cadence": 0, "resistance": 100 })
    );
    assert_eq!(
        class["blocks"][0],
        "0:00 to 0:20 resistance 30-40: 35, cadence 80-90: 75"
    );
    assert_eq!(class["blocks_left_out"], 30);
    assert_eq!(told["per_heartbeat_change_pct"], 0.0);
    assert_eq!(told.get("running"), None);
    let effort = athlete.told(
        &[
            "effort",
            "--sport",
            "ride",
            "--hr",
            "120-130",
            "--date",
            "2030-01-02",
        ],
        1_500,
    );
    assert_eq!(effort["sessions"][0]["power_w"], 120);
    assert_eq!(effort["sessions"][0]["comparable"], true);
}

#[test]
fn weight_and_steps_are_seven_day_averages() {
    let athlete = Athlete::new();
    for day in 1..=9 {
        let date = format!("2030-02-{day:02}");
        let steps = json!({ "includesWellnessData": true, "totalSteps": 1000 * day });
        athlete.put("garmin/daily_summary", &date, &steps);
    }
    // Read before it was over.
    athlete.put(
        "garmin/daily_summary",
        "2030-02-10",
        &json!({ "includesWellnessData": true, "totalSteps": 50 }),
    );
    let weight = |id: u32, day: u32, grams: u32| json!({ "samplePk": id, "calendarDate": format!("2030-02-{day:02}"), "weight": grams });
    athlete.put(
        "garmin/weigh_ins_month",
        "2030-02",
        &json!({ "dailyWeightSummaries": [{ "allWeightMetrics": [
            weight(1, 5, 70_000), weight(2, 7, 71_000), weight(3, 10, 72_000), weight(4, 1, 75_000),
        ] }] }),
    );
    let athlete = athlete.built();
    let told = athlete.told(&["body", "--date", "2030-02-10"], 2_000);
    assert_eq!(
        told["latest_weight"],
        json!({ "date": "2030-02-10", "kg": 72.0 })
    );
    assert_eq!(
        told["seven_days"][0],
        json!({
            "from": "2030-02-04", "to": "2030-02-10", "weight_kg": 71.0, "weigh_in_days": 3,
            "steps": 6500, "step_days": 6,
        })
    );
    assert_eq!(told["seven_days"][1]["weight_kg"], Value::Null);
    assert_eq!(told["seven_days"].as_array().unwrap().len(), 8);
}
