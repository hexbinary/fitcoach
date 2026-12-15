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
