//! The public search eval (docs/plan.md): real-sounding questions, each with
//! the one invented document that answers it. The owner's own questions, on
//! real documents, stay outside this repository.
//!
//! By words this runs with every test. `make search-eval` runs it with the
//! real models too, which it fetches once.

// clippy.toml allows these in `#[test]` functions, but not in their helpers.
#![allow(clippy::unwrap_used, clippy::print_stdout)]

use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;
use tempfile::TempDir;

/// Of ten questions, this many must have the right document in the answer.
const NEEDED_OF_TEN: usize = 9;

/// The invented library, in a data folder of its own.
struct Library {
    home: TempDir,
    set: Value,
}

impl Library {
    /// With the models in this folder, if there are any.
    fn new(models: Option<&Path>) -> Self {
        let home = tempfile::tempdir().unwrap();
        if let Some(models) = models {
            std::fs::create_dir(home.path().join("data")).unwrap();
            std::os::unix::fs::symlink(models, home.path().join("data/models")).unwrap();
        }
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/library");
        let set = std::fs::read(folder.join("questions.json")).unwrap();
        let set = serde_json::from_slice(&set).unwrap();
        let library = Self { home, set };
        for (file, title) in library.set["documents"].as_object().unwrap() {
            let path = folder.join(file);
            let mut args = vec!["document", "add", path.to_str().unwrap()];
            args.extend(["--shelf", "published", "--title", title.as_str().unwrap()]);
            args.extend(["--date", "2030", "--type", "paper", "--written-by", "other"]);
            args.extend(["--source", "invented", "--text-is", "original"]);
            assert!(library.run(&args).status.success(), "{file}");
        }
        library
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_fitcoach"))
            .args(args)
            .env("FITCOACH_HOME", self.home.path().join("data"))
            .output()
            .unwrap()
    }

    fn search(&self, question: &str) -> Value {
        serde_json::from_slice(&self.run(&["search", question]).stdout).unwrap()
    }

    /// Asks one group of questions, and holds it to what is needed.
    fn ask(&self, group: &str) {
        let questions = self.set[group].as_array().unwrap();
        let missed: Vec<&str> = questions
            .iter()
            .filter(|q| {
                let answer = self.search(q["question"].as_str().unwrap());
                let title = &self.set["documents"][q["answer"].as_str().unwrap()];
                let found = answer["shelves"][0]["passages"].as_array().unwrap();
                !found.iter().any(|p| &p["title"] == title)
            })
            .map(|q| q["question"].as_str().unwrap())
            .collect();
        let right = questions.len() - missed.len();
        println!(
            "{group}: {right} of {}, missed: {missed:?}",
            questions.len()
        );
        assert!(
            right * 10 >= questions.len() * NEEDED_OF_TEN,
            "{group}: {right} of {}, missed: {missed:#?}",
            questions.len()
        );
    }
}

#[test]
fn the_right_document_is_in_the_answer() {
    Library::new(None).ask("questions");
}

#[test]
#[ignore = "needs the real models: `make search-eval`"]
fn everyday_words_find_the_right_document_too() {
    let models = std::env::var_os("FITCOACH_EVAL_MODELS").unwrap();
    let library = Library::new(Some(Path::new(&models)));
    assert_eq!(library.search("heat")["searched_by"], "words_and_meaning");
    library.ask("questions");
    library.ask("everyday");
    for question in library.set["far_off"].as_array().unwrap() {
        let answer = library.search(question.as_str().unwrap());
        let found = &answer["shelves"][0]["passages"];
        assert_eq!(found, &serde_json::json!([]), "{question}");
    }
}
