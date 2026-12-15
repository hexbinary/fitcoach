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
