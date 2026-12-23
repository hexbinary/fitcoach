//! The program as a user or an agent runs it.

// clippy.toml allows this in `#[test]` functions, but not in their helpers.
#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::process::{Command, Output};

fn fitcoach(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fitcoach"))
        .args(args)
        .env("FITCOACH_HOME", home)
        .output()
        .unwrap()
}

fn json(bytes: &[u8]) -> serde_json::Value {
    serde_json::from_slice(bytes).unwrap()
}

#[test]
fn status_reports_the_folder_and_creates_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("data");
    let out = fitcoach(&home, &["status"]);
    assert!(out.status.success());
    assert_eq!(json(&out.stdout)["data_folder_exists"], false);
    assert!(!home.exists());
}

#[test]
fn a_folder_in_a_repository_is_an_input_error() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir(tmp.path().join(".git")).unwrap();
    let out = fitcoach(&tmp.path().join("data"), &["status"]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "");
    assert_eq!(json(&out.stderr)["error"], "invalid_input");
}

#[test]
fn a_development_build_never_defaults_to_the_real_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_fitcoach"))
        .arg("status")
        .env_remove("FITCOACH_HOME")
        .env_remove("XDG_DATA_HOME")
        .env("HOME", tmp.path())
        .output()
        .unwrap();
    let folder = json(&out.stdout)["data_folder"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(folder.ends_with("fitcoach-dev"), cfg!(debug_assertions));
}

#[test]
fn bad_arguments_are_one_json_error() {
    let tmp = tempfile::tempdir().unwrap();
    for args in [&["nonsense"][..], &[]] {
        let out = fitcoach(tmp.path(), args);
        assert_eq!(out.status.code(), Some(2));
        assert_eq!(json(&out.stderr)["error"], "invalid_input");
    }
}

/// A v2 folder with invented data: two fetches of one night that are the
/// same but for field order, a FIT file, and a Strava file that would fail
/// to import if it were ever opened.
fn v2_folder(root: &Path) -> std::path::PathBuf {
    let landing = root.join("landing");
    let night = "garmin/sleep/2030-01-02";
    for (path, bytes) in [
        (
            format!("{night}/2030-01-02T07-00-00.000Z.json.zst"),
            &br#"{"score":80,"a":1.5}"#[..],
        ),
        (
            format!("{night}/2030-01-02T12-00-00.000Z.json.zst"),
            br#"{"a":1.5,"score":80}"#,
        ),
        (
            "garmin/activity_fit/1/2030-01-02T12-00-00.000Z.fit.zst".to_owned(),
            &[14, 0, 255],
        ),
        (
            "peloton/me/self/2030-01-02T12-00-00.000Z.json.zst".to_owned(),
            b"null",
        ),
        (
            "strava/activity/1/not-a-time.json.zst".to_owned(),
            b"not json",
        ),
    ] {
        let path = landing.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, zstd::bulk::compress(bytes, 3).unwrap()).unwrap();
    }
    std::fs::write(landing.join(".DS_Store"), "").unwrap();
    landing
}

#[test]
fn importing_accounts_for_every_file_and_can_be_repeated() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("data");
    let landing = v2_folder(tmp.path());
    let import = || fitcoach(&home, &["import-v2", landing.to_str().unwrap()]);

    let first = import();
    assert!(first.status.success());
    let first = json(&first.stdout);
    assert_eq!(first["files_found"], 4);
    assert_eq!(first["new_contents"], 3);
    assert_eq!(first["repeats"], 1);
    assert_eq!(first["refused"], 0);
    assert_eq!(first["skipped_unopened"], serde_json::json!(["strava"]));
    let before = json(&fitcoach(&home, &["status"]).stdout);
    assert_eq!(before["raw"]["sources"]["garmin"]["fetches"], 3);
    assert_eq!(before["raw"]["sources"]["strava"], serde_json::Value::Null);

    let second = json(&import().stdout);
    assert_eq!(second["already_recorded"], 4);
    assert_eq!(second["new_contents"], 0);
    assert_eq!(json(&fitcoach(&home, &["status"]).stdout), before);
}

#[test]
fn a_bad_file_is_named_and_the_rest_is_imported() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("data");
    let landing = v2_folder(tmp.path());
    let night = landing.join("garmin/sleep/2030-01-02");
    std::fs::write(night.join("2030-01-03T07-00-00.000Z.json.zst"), "damaged").unwrap();
    std::fs::write(night.join("notes.txt"), "").unwrap();
    let out = fitcoach(&home, &["import-v2", landing.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(3));
    let report = json(&out.stdout);
    assert_eq!(report["files_found"], 6);
    assert_eq!(report["refused"], 2);
    assert_eq!(report["new_contents"], 3);
    let named = report["refused_files"].to_string();
    assert!(named.contains("2030-01-03T07") && named.contains("notes.txt"));
}

#[test]
fn the_wrong_folder_is_an_input_error() {
    let tmp = tempfile::tempdir().unwrap();
    let out = fitcoach(
        &tmp.path().join("data"),
        &["import-v2", tmp.path().to_str().unwrap()],
    );
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn data_can_be_verified_and_backed_up() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("data");
    assert_eq!(fitcoach(&home, &["verify"]).status.code(), Some(2));
    let landing = v2_folder(tmp.path());
    fitcoach(&home, &["import-v2", landing.to_str().unwrap()]);

    let verified = json(&fitcoach(&home, &["verify"]).stdout);
    assert_eq!(verified["ok"], true);
    assert_eq!(verified["contents_checked"], 3);

    let disk = tmp.path().join("disk");
    let to = |folder: &Path| fitcoach(&home, &["backup", "--to", folder.to_str().unwrap()]);
    assert_eq!(
        to(&disk).status.code(),
        Some(2),
        "a missing disk is an error"
    );
    std::fs::create_dir(&disk).unwrap();
    let backup = json(&to(&disk).stdout);
    assert!(Path::new(backup["file"].as_str().unwrap()).is_file());

    std::fs::create_dir(disk.join(".git")).unwrap();
    assert_eq!(to(&disk).status.code(), Some(2), "never into a repository");
}

/// No login to use: the command's own folders are empty ones.
#[test]
fn a_current_store_needs_no_upgrade() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("data");
    assert_eq!(fitcoach(&home, &["upgrade"]).status.code(), Some(2));
    let from = v2_folder(tmp.path());
    assert!(
        fitcoach(&home, &["import-v2", from.to_str().unwrap()])
            .status
            .success()
    );
    let out = fitcoach(&home, &["upgrade"]);
    assert!(out.status.success());
    assert_eq!(
        json(&out.stdout),
        serde_json::json!({ "from": 2, "to": 2, "changed": false })
    );
    assert_eq!(
        json(&fitcoach(&home, &["status"]).stdout)["raw"]["version"],
        2
    );
}

#[test]
fn a_sync_without_a_login_says_who_has_to_do_what() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("data");
    let sync = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_fitcoach"))
            .args(args)
            .env("FITCOACH_HOME", &home)
            .env("CONNECTSTACK_HOME", tmp.path().join("garmin"))
            .env("SPINSTACK_HOME", tmp.path().join("peloton"))
            .output()
            .unwrap()
    };
    let out = sync(&["sync"]);
    assert_eq!(out.status.code(), Some(4));
    let result = json(&out.stdout);
    for (source, command) in [("garmin", "connectstack"), ("peloton", "spinstack")] {
        assert_eq!(result[source]["outcome"], "login_required");
        let message = result[source]["message"].as_str().unwrap();
        assert!(message.contains(&format!("`{command} auth login`")));
    }
    let status = json(&fitcoach(&home, &["status"]).stdout);
    assert_eq!(status["last_sync"]["garmin"]["outcome"], "login_required");
    assert_eq!(sync(&["sync", "strava"]).status.code(), Some(2));
}

/// Invented original data, put in by way of the v2 import.
#[test]
fn records_are_rebuilt_and_say_when_they_are_out_of_date() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("data");
    assert_eq!(fitcoach(&home, &["rebuild"]).status.code(), Some(2));
    let landing = tmp.path().join("landing");
    let import = |path: &str, value: &serde_json::Value| {
        let path = landing.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let bytes = value.to_string().into_bytes();
        std::fs::write(path, zstd::bulk::compress(&bytes, 3).unwrap()).unwrap();
        let out = fitcoach(&home, &["import-v2", landing.to_str().unwrap()]);
        assert!(out.status.success());
    };
    let run = |minutes: u32| {
        serde_json::json!({
            "activityTypeDTO": { "typeKey": "running" },
            "summaryDTO": {
                "startTimeGMT": "2030-01-02T18:00:00.0",
                "startTimeLocal": "2030-01-02T11:00:00.0",
                "duration": minutes * 60,
            }
        })
    };
    import(
        "garmin/activity/1/2030-01-02T20-00-00.000Z.json.zst",
        &run(30),
    );
    let status = || json(&fitcoach(&home, &["status"]).stdout)["records"].clone();
    assert_eq!(status(), serde_json::Value::Null);

    let built = fitcoach(&home, &["rebuild"]);
    assert!(built.status.success());
    let built = json(&built.stdout);
    assert_eq!(built["by_sport"], serde_json::json!({ "run": 1 }));
    assert_eq!(status()["up_to_date"], true);

    // A correction at the source replaces it, and one bad answer is named.
    import(
        "garmin/activity/1/2030-01-03T20-00-00.000Z.json.zst",
        &run(40),
    );
    import(
        "garmin/activity/2/2030-01-03T20-00-00.000Z.json.zst",
        &serde_json::Value::Null,
    );
    assert_eq!(status()["up_to_date"], false);
    let built = fitcoach(&home, &["rebuild"]);
    assert_eq!(built.status.code(), Some(3));
    let built = json(&built.stdout);
    assert_eq!(built["activities"], 1);
    assert_eq!(built["unreadable_items"][0]["what"], "garmin:2");
    assert_eq!(status()["up_to_date"], true);
}

/// Thirty days of invented data: a run each day, a ride on the first that
/// both sources have, and a night and a weigh-in on the last.
fn athlete(home: &Path, landing: &Path) {
    let put = |kind: &str, item: &str, value: &serde_json::Value| {
        let dir = landing.join(kind).join(item);
        std::fs::create_dir_all(&dir).unwrap();
        let bytes = zstd::bulk::compress(value.to_string().as_bytes(), 3).unwrap();
        std::fs::write(dir.join("2030-03-01T00-00-00.000Z.json.zst"), bytes).unwrap();
    };
    let session = |sport: &str, day: u32, utc_hour: u32, minutes: u32| {
        serde_json::json!({
            "activityName": "An ordinary title",
            "activityTypeDTO": { "typeKey": sport },
            "summaryDTO": {
                "startTimeGMT": format!("2030-01-{day:02}T{utc_hour:02}:00:00.0"),
                "startTimeLocal": format!("2030-01-{day:02}T{:02}:00:00.0", utc_hour - 7),
                "duration": minutes * 60, "distance": 10_049.0, "elevationGain": 123.4,
                "averageHR": 133.0, "maxHR": 155.0,
            }
        })
    };
    for day in 1..=30 {
        let date = format!("2030-01-{day:02}");
        put(
            "garmin/activity",
            &day.to_string(),
            &session("running", day, 15, 45),
        );
        put(
            "garmin/daily_summary",
            &date,
            &serde_json::json!({
                "includesWellnessData": day != 29, "totalSteps": 9000,
                "restingHeartRate": if day == 28 { 130 } else { 50 },
            }),
        );
    }
    put(
        "garmin/activity",
        "99",
        &session("indoor_cycling", 1, 20, 32),
    );
    put(
        "peloton/workout",
        "a",
        &serde_json::json!({
            "status": "COMPLETE", "fitness_discipline": "cycling",
            "start_time": 1_893_528_060, "end_time": 1_893_529_860,
            "created_at": 1_893_528_060, "device_time_created_at": 1_893_502_860,
        }),
    );
    put(
        "garmin/sleep",
        "2030-01-30",
        &serde_json::json!({ "dailySleepDTO": { "sleepTimeSeconds": 27_000 } }),
    );
    let weight = |id: u32, date: &str, at: Option<u64>, grams: u32| {
        serde_json::json!({
            "samplePk": id, "calendarDate": date, "timestampGMT": at, "weight": grams,
        })
    };
    put(
        "garmin/weigh_ins_month",
        "2030-01",
        &serde_json::json!({ "dailyWeightSummaries": [{ "allWeightMetrics": [
            weight(1, "2030-01-30", Some(1_896_030_000_000), 70_240),
            weight(2, "2030-01-30", Some(1_896_020_000_000), 71_000),
            weight(3, "2030-01-30", None, 72_000),
            weight(4, "2029-12-25", None, 73_000),
        ] }] }),
    );
    for args in [&["import-v2", landing.to_str().unwrap()][..], &["rebuild"]] {
        assert!(fitcoach(home, args).status.success());
    }
}

#[test]
fn activities_are_listed_newest_first_and_briefly() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("data");
    let list = |args: &[&str]| fitcoach(&home, &[&["activities"], args].concat());
    assert_eq!(list(&[]).status.code(), Some(2), "no records yet");
    athlete(&home, &tmp.path().join("landing"));

    let out = list(&[]);
    assert!(out.status.success());
    assert!(out.stdout.len() < 5_000, "{} bytes", out.stdout.len());
    let all = json(&out.stdout);
    assert_eq!((&all["found"], &all["shown"]), (&31.into(), &20.into()));
    assert_eq!(all["up_to_date"], true);
    assert_eq!(
        all["activities"][0],
        serde_json::json!({
            "id": "garmin:30", "start_local": "2030-01-30T08:00", "sport": "run",
            "title": "An ordinary title", "indoor": null, "minutes": 45, "km": 10.0,
            "climb_m": 123, "avg_hr": 133, "max_hr": 155, "avg_power_w": null,
        })
    );

    let rides = json(&list(&["--sport", "ride"]).stdout);
    assert_eq!(rides["found"], 1);
    assert_eq!(
        rides["activities"][0]["also_recorded_as"],
        serde_json::json!(["peloton:a"])
    );
    let some = json(&list(&["--since", "2030-01-02", "--until", "2030-01-04"]).stdout);
    assert_eq!(some["found"], 3);
    for wrong in [
        &["--sport", "chess"][..],
        &["--limit", "0"],
        &["--limit", "101"],
        &["--since", "2030-01-04", "--until", "2030-01-02"],
    ] {
        assert_eq!(list(wrong).status.code(), Some(2), "{wrong:?}");
    }
}

#[test]
fn days_show_what_is_unknown_and_what_is_doubtful() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("data");
    athlete(&home, &tmp.path().join("landing"));
    let out = fitcoach(&home, &["days"]);
    assert!(out.stdout.len() < 3_000, "{} bytes", out.stdout.len());
    let all = json(&out.stdout);
    assert_eq!((&all["found"], &all["shown"]), (&31.into(), &14.into()));
    assert_eq!(
        all["days"][0],
        serde_json::json!({
            "date": "2030-01-30", "has_watch_data": true, "sleep_min": 450, "deep_min": null,
            "rem_min": null, "awake_min": null, "hrv_ms": null, "resting_hr": 50,
            "steps": 9000, "weight_kg": 70.2,
        })
    );
    assert_eq!(all["days"][1]["has_watch_data"], false);
    assert_eq!(
        all["days"][2]["issues"],
        serde_json::json!(["resting_hr: implausible value"])
    );
    // A weigh-in from before there was a watch.
    let early = json(&fitcoach(&home, &["days", "--until", "2029-12-31"]).stdout);
    assert_eq!(early["found"], 1);
    assert_eq!(early["days"][0]["weight_kg"], 73.0);
}

#[test]
fn weeks_add_up_the_training_and_say_how_far_it_is_known() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("data");
    let list = |args: &[&str]| fitcoach(&home, &[&["weeks"], args].concat());
    assert_eq!(list(&[]).status.code(), Some(2), "no records yet");
    athlete(&home, &tmp.path().join("landing"));

    // The data was read on 1 March, or the evening before to the west.
    let out = list(&["--date", "2030-03-20"]);
    assert!(out.status.success());
    assert!(out.stdout.len() < 2_000, "{} bytes", out.stdout.len());
    let all = json(&out.stdout);
    let known = all["known_through"].as_str().unwrap();
    assert!(["2030-02-28", "2030-03-01"].contains(&known), "{known}");
    assert_eq!((&all["found"], &all["shown"]), (&9.into(), &8.into()));
    assert_eq!(all["weeks"][0]["monday"], "2030-02-25");
    assert_eq!(all["weeks"][0]["complete"], false);
    assert_eq!(
        all["weeks"][1],
        serde_json::json!({
            "monday": "2030-02-18", "complete": true, "sessions": 0, "minutes": 0,
            "watch_days": 0, "sports": {},
        })
    );

    // Runs on 28, 29 and 30 January, one without watch data.
    let january = json(&list(&["--date", "2030-01-30", "--limit", "1"]).stdout);
    assert_eq!(january["known_through"], "2030-01-30");
    assert_eq!(
        january["weeks"],
        serde_json::json!([{
            "monday": "2030-01-28", "complete": false, "sessions": 3, "minutes": 135,
            "watch_days": 2, "sports": { "run": { "sessions": 3, "minutes": 135 } },
        }])
    );
    // Every session once: thirty runs, and the ride both sources have.
    let every = json(&list(&["--date", "2030-01-31", "--limit", "100"]).stdout);
    let weeks = every["weeks"].as_array().unwrap();
    let sessions: u64 = weeks.iter().filter_map(|w| w["sessions"].as_u64()).sum();
    assert_eq!(sessions, 31);
    assert_eq!(list(&["--limit", "0"]).status.code(), Some(2));
}

#[test]
fn an_unfinished_sync_is_said_with_the_weeks() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("data");
    athlete(&home, &tmp.path().join("landing"));
    let weeks = || json(&fitcoach(&home, &["weeks", "--date", "2030-01-30"]).stdout);
    assert!(weeks()["last_sync_unfinished"].is_null());
    let result = |outcome: &str, failed: u32| {
        serde_json::json!({ "outcome": outcome, "failed": failed }).to_string()
    };
    std::fs::write(home.join("sync-garmin.json"), result("rate_limited", 0)).unwrap();
    std::fs::write(home.join("sync-peloton.json"), result("complete", 0)).unwrap();
    assert_eq!(
        weeks()["last_sync_unfinished"],
        serde_json::json!(["garmin"])
    );
}

#[test]
fn gaps_say_how_long_and_what_is_unknown() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("data");
    athlete(&home, &tmp.path().join("landing"));
    let list = |args: &[&str]| fitcoach(&home, &[&["gaps"], args].concat());

    let running = json(&list(&["--date", "2030-01-30"]).stdout);
    assert_eq!(
        (&running["found"], &running["min_days"]),
        (&0.into(), &7.into())
    );

    // Nothing after 30 January, and no watch either.
    let out = list(&["--date", "2030-02-20"]);
    assert!(out.stdout.len() < 1_000, "{} bytes", out.stdout.len());
    assert_eq!(
        json(&out.stdout)["gaps"],
        serde_json::json!([{
            "last_session": "2030-01-30", "next_session": null, "ongoing": true, "days": 20,
            "watch_days": 0, "weekly_before": { "sessions": 7.0, "minutes": 315 },
            "weeks_after": null,
        }])
    );
    // One ride, then only runs.
    let rides = json(&list(&["--date", "2030-01-30", "--sport", "ride"]).stdout);
    assert_eq!(rides["gaps"][0]["days"], 28);
    assert_eq!(rides["gaps"][0]["inside"]["run"]["sessions"], 28);
    assert_eq!(rides["gaps"][0]["weekly_before"], serde_json::Value::Null);
    assert_eq!(list(&["--min-days", "0"]).status.code(), Some(2));
}

#[test]
fn recovery_is_unknown_with_too_few_nights_and_leaves_out_doubtful_values() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("data");
    athlete(&home, &tmp.path().join("landing"));
    let on = |day: &str| {
        let out = fitcoach(&home, &["recovery", "--date", day]);
        assert!(out.stdout.len() < 1_000, "{} bytes", out.stdout.len());
        json(&out.stdout)
    };
    let end = on("2030-01-30");
    assert_eq!(end["last_watch_day"], "2030-01-30");
    // One night was recorded. The heart rate of 130 on the 28th is doubtful.
    assert_eq!(
        end["sleep_min"],
        serde_json::json!({
            "latest": { "date": "2030-01-30", "value": 450 },
            "recent": { "nights": 1, "median": null },
            "usual": { "nights": 0, "median": null, "low": null, "high": null },
        })
    );
    assert_eq!(
        end["resting_hr"],
        serde_json::json!({
            "latest": { "date": "2030-01-30", "value": 50 },
            "recent": { "nights": 6, "median": 50 },
            "usual": { "nights": 23, "median": null, "low": null, "high": null },
        })
    );
    // A month later those are the usual, except the one that is doubtful:
    // 29 are not enough.
    let later = on("2030-02-28");
    assert_eq!(later["resting_hr"]["recent"]["nights"], 0);
    assert_eq!(later["resting_hr"]["usual"]["nights"], 29);
    assert_eq!(
        later["resting_hr"]["usual"]["median"],
        serde_json::Value::Null
    );
}

#[test]
fn a_watch_that_measured_nothing_does_not_count_as_worn() {
    let tmp = tempfile::tempdir().unwrap();
    let (home, landing) = (tmp.path().join("data"), tmp.path().join("landing"));
    athlete(&home, &landing);
    let week = || {
        let out = fitcoach(&home, &["weeks", "--date", "2030-02-02", "--limit", "1"]);
        json(&out.stdout)["weeks"][0]["watch_days"].clone()
    };
    assert_eq!(week(), 2);
    // Garmin says there is data, and there is none. The next day there is.
    for (day, steps) in [("2030-02-01", 0), ("2030-02-02", 50)] {
        let dir = landing.join("garmin/daily_summary").join(day);
        std::fs::create_dir_all(&dir).unwrap();
        let value = serde_json::json!({ "includesWellnessData": true, "totalSteps": steps });
        let bytes = zstd::bulk::compress(value.to_string().as_bytes(), 3).unwrap();
        std::fs::write(dir.join("2030-03-01T00-00-00.000Z.json.zst"), bytes).unwrap();
    }
    for args in [&["import-v2", landing.to_str().unwrap()][..], &["rebuild"]] {
        assert!(fitcoach(&home, args).status.success());
    }
    assert_eq!(week(), 3);
}
