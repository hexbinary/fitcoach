//! The public search eval (docs/plan.md): real-sounding questions, each with
//! the one invented document that answers it. The owner's own questions, on
//! real documents, stay outside this repository.

use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

/// Of ten questions, this many must have the right document in the answer.
const NEEDED_OF_TEN: usize = 9;

#[test]
fn the_right_document_is_in_the_answer() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().join("data");
    let run = |args: &[&str]| -> Output {
        Command::new(env!("CARGO_BIN_EXE_fitcoach"))
            .args(args)
            .env("FITCOACH_HOME", &home)
            .output()
            .unwrap()
    };
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/library");
    let set = std::fs::read(folder.join("questions.json")).unwrap();
    let set: Value = serde_json::from_slice(&set).unwrap();
    for (file, title) in set["documents"].as_object().unwrap() {
        let path = folder.join(file);
        let mut args = vec!["document", "add", path.to_str().unwrap()];
        args.extend(["--shelf", "published", "--title", title.as_str().unwrap()]);
        args.extend(["--date", "2030", "--type", "paper", "--written-by", "other"]);
        args.extend(["--source", "invented", "--text-is", "original"]);
        assert!(run(&args).status.success(), "{file}");
    }
    let questions = set["questions"].as_array().unwrap();
    let missed: Vec<&str> = questions
        .iter()
        .filter(|q| {
            let output = run(&["search", q["question"].as_str().unwrap()]);
            let answer: Value = serde_json::from_slice(&output.stdout).unwrap();
            let title = &set["documents"][q["answer"].as_str().unwrap()];
            let found = answer["shelves"][0]["passages"].as_array().unwrap();
            !found.iter().any(|p| &p["title"] == title)
        })
        .map(|q| q["question"].as_str().unwrap())
        .collect();
    let right = questions.len() - missed.len();
    assert!(
        right * 10 >= questions.len() * NEEDED_OF_TEN,
        "{right} of {}, missed: {missed:#?}",
        questions.len()
    );
    println!("{right} of {}, missed: {missed:?}", questions.len());
}
