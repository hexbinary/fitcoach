//! Search by meaning through the whole program, with tiny invented models.
//! What they find means nothing, so these tests are about everything else:
//! shelves, sizes, forgetting, and doing without. `make search-eval` is
//! about finding.

// clippy.toml allows this in `#[test]` functions, but not in their helpers.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::process::{Command, Output};

use fitcoach_meaning::tiny;
use fitcoach_store::{DataFolder, RecordReader};
use serde_json::{Value, json};

fn out(output: &Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

struct Reader {
    tmp: tempfile::TempDir,
}

impl Reader {
    fn new() -> Self {
        Self {
            tmp: tempfile::tempdir().unwrap(),
        }
    }

    fn home(&self) -> PathBuf {
        self.tmp.path().join("data")
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_fitcoach"))
            .args(args)
            .env("FITCOACH_HOME", self.home())
            .output()
            .unwrap()
    }

    /// The models' folders, vectors first, and the first one's version.
    fn models(&self) -> ([PathBuf; 2], String) {
        let list = out(&self.run(&["models", "list"]));
        let model = |n: usize| &list["models"][n];
        let text = |v: &Value| v.as_str().unwrap().to_owned();
        let folder = |n: usize| {
            let name = format!(
                "{}-{}",
                text(&model(n)["name"]),
                &text(&model(n)["version"])[..12]
            );
            self.home().join("models").join(name)
        };
        ([folder(0), folder(1)], text(&model(0)["version"]))
    }

    /// Puts tiny models where the real ones go. Passages score `around`.
    fn give_models(&self, around: f32) {
        let ([vectors, order], _) = self.models();
        tiny::vectors(&vectors).unwrap();
        tiny::order(&order, around).unwrap();
    }

    fn add(&self, title: &str, text: &str, on: &str) -> Value {
        let path = self.tmp.path().join(format!("{title}.md"));
        std::fs::write(&path, text).unwrap();
        let mut args = vec!["document", "add", path.to_str().unwrap(), "--shelf", on];
        args.extend(["--type", "other", "--title", title, "--date", "2030"]);
        args.extend(["--written-by", "other"]);
        if on == "published" {
            args.extend(["--source", "invented", "--text-is", "original"]);
        }
        out(&self.run(&args))
    }

    fn search(&self, args: &[&str]) -> Value {
        out(&self.run(&[&["search"], args].concat()))
    }

    fn vectors(&self, on: &str) -> usize {
        let folder = DataFolder::at(self.home()).unwrap();
        let reader = RecordReader::open(&folder).unwrap().unwrap();
        reader.vectors(on, &self.models().1).unwrap().len()
    }
}

fn titles(answer: &Value, shelf: usize) -> Vec<&str> {
    let passages = answer["shelves"][shelf]["passages"].as_array().unwrap();
    passages
        .iter()
        .map(|p| p["title"].as_str().unwrap())
        .collect()
}

#[test]
fn without_the_models_search_goes_by_words_and_says_so() {
    let reader = Reader::new();
    reader.add("Paper", "Tendons like slow load.", "published");
    let answer = reader.search(&["tendons"]);
    assert_eq!(answer["searched_by"], "words");
    assert!(
        answer["why_words_only"]
            .as_str()
            .unwrap()
            .contains("models get")
    );
    assert_eq!(titles(&answer, 0), ["Paper"]);
    assert_eq!(answer["shelves"][0]["passages"][0]["match"], Value::Null);
    assert_eq!(titles(&reader.search(&["sinews"]), 0), Vec::<&str>::new());
}

#[test]
fn with_the_models_other_words_find_it_too_and_shelves_stay_apart() {
    let reader = Reader::new();
    reader.give_models(9.0);
    reader.add("Paper", "Tendons like slow load.", "published");
    reader.add("Visit", "The left knee was looked at.", "personal");
    let answer = reader.search(&["sinews"]);
    assert_eq!(answer["searched_by"], "words_and_meaning");
    assert_eq!(answer["why_words_only"], Value::Null);
    let shelf = &answer["shelves"][0];
    assert_eq!(shelf["passages_with_words"], 0);
    assert_eq!(titles(&answer, 0), ["Paper"]);
    assert_eq!(shelf["passages"][0]["match"], "close");
    assert_eq!(shelf["passages"][0]["has_all_words"], false);
    assert_eq!(shelf["passages"][0]["text"], "Tendons like slow load.");

    assert_eq!(
        titles(&reader.search(&["sinews", "--shelf", "personal"]), 0),
        ["Visit"]
    );
    let both = reader.search(&["sinews", "--shelf", "all"]);
    let mut of: Vec<_> = [titles(&both, 0), titles(&both, 1)].concat();
    of.sort_unstable();
    assert_eq!(of, ["Paper", "Visit"]);
    for shelf in both["shelves"].as_array().unwrap() {
        for passage in shelf["passages"].as_array().unwrap() {
            assert_eq!(passage["shelf"], shelf["shelf"]);
        }
    }
}

#[test]
fn what_is_far_off_is_not_shown_even_with_the_words() {
    let reader = Reader::new();
    reader.give_models(-3.0);
    reader.add("Paper", "Tendons like slow load.", "published");
    let answer = reader.search(&["tendons"]);
    assert_eq!(titles(&answer, 0), Vec::<&str>::new());
    assert_eq!(answer["shelves"][0]["passages_with_words"], 1);
}

#[test]
fn a_document_added_before_the_models_is_searched_by_words_until_a_rebuild() {
    let reader = Reader::new();
    reader.add("Paper", "Tendons like slow load.", "published");
    reader.give_models(9.0);
    let before = reader.search(&["tendons"]);
    assert_eq!(before["shelves"][0]["passages_searched_by_words_only"], 1);
    assert_eq!(titles(&before, 0), ["Paper"]);
    assert_eq!(titles(&reader.search(&["sinews"]), 0), Vec::<&str>::new());
    assert_eq!(out(&reader.run(&["rebuild"]))["passages_read"], 1);
    assert_eq!(out(&reader.run(&["rebuild"]))["passages_read"], 0);
    let after = reader.search(&["sinews"]);
    assert_eq!(titles(&after, 0), ["Paper"]);
    let left = &after["shelves"][0]["passages_searched_by_words_only"];
    assert_eq!(left, &Value::Null);
}

#[test]
fn a_forgotten_document_leaves_no_vector() {
    let reader = Reader::new();
    reader.give_models(9.0);
    let id = reader.add("Visit", "The left knee was looked at.", "personal")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    reader.add("Other", "Another thing.", "personal");
    assert_eq!(reader.vectors("personal"), 2);
    let mut forget = vec!["forget", "entered", "--kind", "document", "--item", &id];
    forget.extend(["--reason", "test", "--yes"]);
    assert_eq!(out(&reader.run(&forget))["done"], true);
    assert_eq!(reader.vectors("personal"), 1);
    let answer = reader.search(&["knee", "--shelf", "personal"]);
    assert_eq!(titles(&answer, 0), ["Other"]);
}

#[test]
fn damaged_models_do_not_stop_anything() {
    let reader = Reader::new();
    reader.give_models(9.0);
    let ([vectors, _], _) = reader.models();
    std::fs::write(vectors.join("model.safetensors"), b"half").unwrap();
    let added = reader.add("Paper", "Tendons like slow load.", "published");
    let why = added["not_found_by_meaning"].as_str().unwrap();
    assert!(why.contains("models get"), "{why}");
    let answer = reader.search(&["tendons"]);
    assert_eq!(answer["searched_by"], "words");
    assert!(
        answer["why_words_only"]
            .as_str()
            .unwrap()
            .contains("models get")
    );
    assert_eq!(titles(&answer, 0), ["Paper"]);
}

#[test]
fn a_file_that_is_not_the_right_one_is_not_kept() {
    let reader = Reader::new();
    let list = out(&reader.run(&["models", "list"]));
    assert_eq!(list["models"][0]["here"], false);
    let from = reader.tmp.path().join("from");
    tiny::vectors(&from.join(list["models"][0]["name"].as_str().unwrap())).unwrap();
    let refused = reader.run(&["models", "get", "--from", from.to_str().unwrap()]);
    assert_eq!(refused.status.code(), Some(2));
    let error: Value = serde_json::from_slice(&refused.stderr).unwrap();
    assert!(error["message"].as_str().unwrap().contains("was not kept"));
    let ([vectors, _], _) = reader.models();
    assert_eq!(std::fs::read_dir(vectors).unwrap().count(), 0);
    assert_eq!(
        out(&reader.run(&["models", "list"]))["models"][0]["here"],
        false
    );
}

#[test]
fn an_answer_stays_small_and_no_document_fills_it() {
    let reader = Reader::new();
    reader.give_models(9.0);
    for n in 0..4 {
        let words = format!("{n} words here ").repeat(80);
        let parts: Vec<String> = (0..6).map(|p| format!("## Part {p}\n{words}\n")).collect();
        let text = parts.concat();
        reader.add(&format!("A longer title of paper {n}"), &text, "published");
    }
    let answer = reader.search(&["something else"]);
    let shown = titles(&answer, 0);
    assert_eq!(shown.len(), 5);
    for title in &shown {
        assert!(shown.iter().filter(|t| *t == title).count() <= 2);
    }
    let size = answer.to_string().len();
    assert!(size < 4_000, "{size}");
    assert_eq!(
        titles(&reader.search(&["else", "--limit", "8"]), 0).len(),
        8
    );
    assert_eq!(
        json!(shown),
        json!(titles(&reader.search(&["something else"]), 0))
    );
}
