//! Adding, reading, searching and forgetting documents, as a person or
//! Claude does it. All documents are invented.

// clippy.toml allows this in `#[test]` functions, but not in their helpers.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::{Value, json};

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

/// A person with an empty data folder, and a folder of files to add.
struct Reader {
    _tmp: tempfile::TempDir,
    home: PathBuf,
    files: PathBuf,
}

const REPORT: [&str; 8] = [
    "--shelf",
    "personal",
    "--type",
    "visit_report",
    "--written-by",
    "clinician",
    "--date",
    "2030-02-03",
];
const PAPER: [&str; 12] = [
    "--shelf",
    "published",
    "--type",
    "paper",
    "--written-by",
    "publisher",
    "--date",
    "2029",
    "--source",
    "https://example.org/paper",
    "--text-is",
    "original",
];

impl Reader {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("data");
        let files = tmp.path().join("files");
        std::fs::create_dir(&files).unwrap();
        Self {
            _tmp: tmp,
            home,
            files,
        }
    }

    fn run(&self, args: &[&str]) -> Output {
        self.run_at(&self.home, args)
    }

    #[allow(clippy::unused_self)]
    fn run_at(&self, home: &Path, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_fitcoach"))
            .args(args)
            .env("FITCOACH_HOME", home)
            .output()
            .unwrap()
    }

    fn file(&self, name: &str, text: &str) -> String {
        let path = self.files.join(name);
        std::fs::write(&path, text).unwrap();
        path.to_str().unwrap().to_owned()
    }

    fn try_add(&self, paths: &[&str], title: &str, about: &[&str]) -> Output {
        let mut args = vec!["document", "add"];
        args.extend(paths);
        args.extend(["--title", title]);
        args.extend(about);
        self.run(&args)
    }

    /// Writes a file and adds it. Returns its id.
    fn add(&self, name: &str, text: &str, title: &str, about: &[&str]) -> String {
        let path = self.file(name, text);
        let added = out(&self.try_add(&[&path], title, about));
        added["id"].as_str().unwrap().to_owned()
    }

    fn search(&self, args: &[&str]) -> Value {
        let mut all = vec!["search"];
        all.extend(args);
        out(&self.run(&all))
    }

    /// Titles found on the first shelf searched.
    fn titles(&self, args: &[&str]) -> Vec<String> {
        self.search(args)["shelves"][0]["passages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["title"].as_str().unwrap().to_owned())
            .collect()
    }

    /// Every file of the data folder, without the backups.
    fn all_files(&self) -> Vec<PathBuf> {
        let mut folders = vec![self.home.clone()];
        let mut files = Vec::new();
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if !path.is_dir() {
                    files.push(path);
                } else if !path.ends_with("backups") {
                    folders.push(path);
                }
            }
        }
        files
    }
}

#[test]
fn a_document_is_kept_once_unchanged_and_can_be_corrected() {
    let reader = Reader::new();
    let path = reader.file("visit.md", "# Knee\n\nHold for 40 seconds.\n");
    let first = out(&reader.try_add(&[&path], "Knee vist", &REPORT));
    assert_eq!(
        (&first["outcome"], &first["new_files"]),
        (&json!("new"), &json!(1))
    );
    assert_eq!(first["text"], json!({ "sections": 1, "without_text": 0 }));
    let again = out(&reader.try_add(&[&path], "Knee vist", &REPORT));
    assert_eq!(
        (&again["outcome"], &again["new_files"]),
        (&json!("unchanged"), &json!(0))
    );
    let corrected = out(&reader.try_add(&[&path], "Knee visit", &REPORT));
    assert_eq!(corrected["id"], first["id"]);

    let list = out(&reader.run(&["document", "list"]));
    assert_eq!(
        (&list["found"], &list["up_to_date"]),
        (&json!(1), &json!(true))
    );
    assert_eq!(list["documents"][0]["title"], "Knee visit");
    let id = list["documents"][0]["id"].as_str().unwrap();
    let opened = out(&reader.run(&["document", "open", id, "--path-only"]));
    assert_eq!(
        std::fs::read(opened["file"].as_str().unwrap()).unwrap(),
        std::fs::read(&path).unwrap()
    );
    // Whether it is read again is decided by the document, not by a rebuild.
    let rebuilt = out(&reader.run(&["rebuild"]));
    assert_eq!(
        (&rebuilt["documents"], &rebuilt["documents_without_text"]),
        (&json!(1), &json!(0))
    );
}

#[test]
fn a_refused_document_leaves_no_file() {
    let reader = Reader::new();
    let path = reader.file("a.md", "text");
    let refused = err(&reader.try_add(&[&path], " ", &PAPER[..8]));
    assert_eq!(
        refused["problems"],
        json!([
            "title: empty",
            "text_is: original or summary",
            "source: needed for the published shelf"
        ])
    );
    let wrong = reader.file("a.exe", "text");
    err(&reader.try_add(&[&wrong], "A", &REPORT));
    let gone = err(&reader.try_add(&["/nowhere/my-illness.pdf"], "A", &REPORT));
    assert!(!gone.to_string().contains("illness"));
    // Without a shelf there is no guess.
    err(&reader.try_add(&[&path], "A", &REPORT[2..]));
    assert!(!reader.home.join("media").exists());
}

#[test]
fn the_shelves_are_searched_apart_and_every_result_names_its_own() {
    let reader = Reader::new();
    reader.add("v.md", "Load the tendon slowly.", "Visit", &REPORT);
    reader.add("p.md", "Tendons adapt to loading.", "Paper", &PAPER);

    let default = reader.search(&["tendon", "load"]);
    assert_eq!(default["not_searched"], json!(["personal"]));
    assert_eq!(default["shelves"].as_array().unwrap().len(), 1);
    let paper = &default["shelves"][0]["passages"][0];
    assert_eq!(paper["shelf"], "published");
    assert_eq!(paper["title"], "Paper");
    assert_eq!(paper["source"], "https://example.org/paper");
    assert_eq!(paper["section"], 1);
    assert_eq!(paper["has_all_words"], true);

    let own = reader.search(&["tendon", "--shelf", "personal"]);
    assert_eq!(own["shelves"][0]["passages"][0]["title"], "Visit");
    assert_eq!(own["shelves"][0]["passages"][0]["written_by"], "clinician");
    let both = reader.search(&["tendon", "--shelf", "all"]);
    let shelves: Vec<_> = both["shelves"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (&s["shelf"], &s["passages"][0]["shelf"]))
        .collect();
    assert_eq!(
        shelves,
        [
            (&json!("personal"), &json!("personal")),
            (&json!("published"), &json!("published"))
        ]
    );
    assert_eq!(both["not_searched"], Value::Null);
}

#[test]
fn each_result_opens_at_the_place_it_names() {
    let reader = Reader::new();
    let text = "# Return to running\n\n## Before\n\nWalk first.\n\n## After\n\nHop without pain.\n";
    reader.add("a.md", text, "Running again", &PAPER);
    let hit = &reader.search(&["hopping"])["shelves"][0]["passages"][0];
    let (id, section) = (hit["id"].as_str().unwrap(), hit["section"].to_string());
    let shown = out(&reader.run(&["document", "show", id, "--page", &section]));
    assert_eq!(shown["heading"], "Return to running › After");
    assert_eq!(shown["text"], "Hop without pain.");
    assert_eq!((&shown["section"], &shown["of"]), (&json!(2), &json!(2)));
    let outline = out(&reader.run(&["document", "outline", id]));
    assert_eq!(
        outline["outline"][1]["heading"],
        "Return to running › After"
    );
    let past = err(&reader.run(&["document", "show", id, "--page", "3"]));
    assert!(past["message"].as_str().unwrap().contains("2 sections"));
}

#[test]
fn a_replaced_document_is_no_longer_found() {
    let reader = Reader::new();
    let old = reader.add("a.md", "Take three grams.", "Old advice", &PAPER);
    assert_eq!(reader.titles(&["grams"]), ["Old advice"]);
    let mut about = PAPER.to_vec();
    about.extend(["--replaces", &old[..12]]);
    reader.add("b.md", "Take five grams.", "New advice", &about);
    assert_eq!(reader.titles(&["grams"]), ["New advice"]);
    assert_eq!(
        reader.search(&["three"])["shelves"][0]["passages_with_words"],
        0
    );
    let list = out(&reader.run(&["document", "list"]));
    let replaced = list["documents"].as_array().unwrap().iter();
    assert_eq!(replaced.filter(|d| d["replaced_by"].is_string()).count(), 1);
    // It can still be read by its id.
    assert_eq!(
        out(&reader.run(&["document", "show", &old]))["text"],
        "Take three grams."
    );
}

#[test]
fn a_book_in_several_files_is_one_document() {
    let reader = Reader::new();
    let book = reader.files.join("book");
    std::fs::create_dir_all(book.join("images")).unwrap();
    std::fs::write(book.join("02.txt"), "Hills\n\nRun up slowly.").unwrap();
    std::fs::write(book.join("01.txt"), "Base\n\nRun easy.").unwrap();
    std::fs::write(book.join("cover.xyz"), "?").unwrap();
    let mut about = PAPER.to_vec();
    about[3] = "book";
    let added = out(&reader.try_add(&[book.to_str().unwrap()], "A book", &about));
    assert_eq!(added["files"], 2);
    assert_eq!(added["left_out"], json!(["cover.xyz", "images"]));
    let hit = &reader.search(&["slowly"])["shelves"][0]["passages"][0];
    assert_eq!(
        (&hit["text"], &hit["heading"]),
        (&json!("Hills\n\nRun up slowly."), &json!("Hills"))
    );
    assert_eq!(hit["part"], 2);
    let id = hit["id"].as_str().unwrap();
    let opened = out(&reader.run(&["document", "open", id, "--page", "2", "--path-only"]));
    let text = std::fs::read_to_string(opened["file"].as_str().unwrap()).unwrap();
    assert!(text.starts_with("Hills"));
}

#[test]
fn forgotten_text_is_in_no_file_of_the_data_folder() {
    let reader = Reader::new();
    let word = "xylophonic";
    let id = reader.add("a.md", &format!("A {word} finding."), "Gone", &REPORT);
    let shared = reader.file("both.md", "In two documents.");
    let other = reader.file("other.md", "Second part.");
    let single = out(&reader.try_add(&[&shared], "Alone", &REPORT));
    out(&reader.try_add(&[&shared, &other], "Together", &REPORT));
    out(&reader.run(&["backup"]));

    let holds = |text: &str| {
        reader.all_files().iter().any(|path| {
            let bytes = std::fs::read(path).unwrap();
            bytes.windows(text.len()).any(|w| w == text.as_bytes())
        })
    };
    assert!(holds("xylophon"));
    let forget = |id: &str, more: &[&str]| {
        let mut args = vec!["forget", "entered", "--kind", "document"];
        args.extend(["--item", id, "--reason", "test"]);
        args.extend(more);
        out(&reader.run(&args))
    };
    assert_eq!(forget(&id[..12], &[])["done"], false);
    assert!(holds("xylophon"));
    let done = forget(&id[..12], &["--yes"]);
    assert_eq!(done["media_files_removed"], 1);
    assert_eq!(done["warning"], Value::Null);
    assert_eq!(done["earlier_backups"].as_array().unwrap().len(), 1);
    assert!(!holds("xylophon"));
    assert_eq!(
        reader.titles(&[word, "--shelf", "personal"]),
        Vec::<String>::new()
    );

    // A file that another document has as well stays.
    let single = single["id"].as_str().unwrap();
    assert_eq!(forget(single, &["--yes"])["media_files_removed"], 0);
    assert_eq!(reader.titles(&["two", "--shelf", "personal"]), ["Together"]);
    assert_eq!(out(&reader.run(&["verify"]))["problems"], json!([]));

    // It is not taken in again, and leaves no file behind.
    let media = || {
        let files = reader.all_files().into_iter();
        files
            .filter(|f| f.starts_with(reader.home.join("media")))
            .count()
    };
    let before = media();
    err(&reader.try_add(
        &[reader.files.join("a.md").to_str().unwrap()],
        "Gone",
        &REPORT,
    ));
    assert_eq!(media(), before);
}

#[test]
fn damage_is_found_and_a_backup_brings_everything_back() {
    let reader = Reader::new();
    let id = reader.add("a.md", "Keep the back straight.", "Lifting", &PAPER);
    let backup = reader.files.join("backup");
    std::fs::create_dir(&backup).unwrap();
    let made = out(&reader.run(&["backup", "--to", backup.to_str().unwrap()]));
    assert_eq!(made["media_files_copied"], 1);

    let file = |home: &Path| home.join("media").join(&id[..2]).join(format!("{id}.md"));
    let problems = || {
        let output = reader.run(&["verify"]);
        assert_eq!(output.status.code(), Some(3));
        let value: Value = serde_json::from_slice(&output.stdout).unwrap();
        value["problems"][0].as_str().unwrap().to_owned()
    };
    std::fs::remove_file(file(&reader.home)).unwrap();
    assert!(problems().contains("missing"));
    std::fs::write(file(&reader.home), "changed").unwrap();
    assert!(problems().contains("does not match"));

    // Another computer: the copy, put in place, and rebuilt.
    let home = reader.files.join("restored");
    std::fs::create_dir(&home).unwrap();
    std::fs::copy(made["file"].as_str().unwrap(), home.join("raw.db")).unwrap();
    std::fs::rename(backup.join("media"), home.join("media")).unwrap();
    out(&reader.run_at(&home, &["rebuild"]));
    let found = out(&reader.run_at(&home, &["search", "straight"]));
    assert_eq!(found["shelves"][0]["passages"][0]["title"], "Lifting");
}

#[test]
fn a_file_missing_at_a_rebuild_is_read_once_it_is_back() {
    let reader = Reader::new();
    let id = reader.add("a.md", "Breathe out.", "Lifting", &PAPER);
    let file = reader
        .home
        .join("media")
        .join(&id[..2])
        .join(format!("{id}.md"));
    let aside = reader.files.join("aside");
    std::fs::rename(&file, &aside).unwrap();
    for name in ["fitcoach.db", "fitcoach.db-wal", "fitcoach.db-shm"] {
        let _ = std::fs::remove_file(reader.home.join(name));
    }
    let rebuilt = reader.run(&["rebuild"]);
    assert_eq!(rebuilt.status.code(), Some(3));
    let list = out(&reader.run(&["document", "list"]));
    assert_eq!(
        (&list["up_to_date"], &list["without_text"]),
        (&json!(false), &json!(1))
    );
    assert_eq!(
        reader.search(&["breathe"])["shelves"][0]["documents_without_text"],
        1
    );
    std::fs::rename(&aside, &file).unwrap();
    out(&reader.run(&["rebuild"]));
    assert_eq!(reader.titles(&["breathe"]), ["Lifting"]);
}

#[test]
fn nothing_there_and_nothing_found_are_said_plainly() {
    let reader = Reader::new();
    err(&reader.run(&["search", "knee"]));
    reader.add("a.md", "Something else.", "A", &PAPER);
    assert_eq!(
        reader.search(&["knee"])["shelves"][0]["passages_with_words"],
        0
    );
    err(&reader.run(&["search", "?!"]));
    err(&reader.run(&["document", "show", "abc"]));
    err(&reader.run(&["document", "show", "abcdef0123"]));
}

#[test]
fn a_search_answer_stays_small() {
    let reader = Reader::new();
    let words = "strength and endurance training, repeated every single week. ".repeat(200);
    let source = format!("https://example.org/{}", "x".repeat(80));
    for n in 0..6 {
        let mut about = PAPER.to_vec();
        let citation = format!("Someone et al. (2030) {}", "Journal of Things ".repeat(4));
        about[9] = &source;
        about.extend(["--citation", &citation]);
        let title = format!("Paper {n}: {}", "a long title about training ".repeat(3));
        reader.add(
            &format!("{n}.md"),
            &format!("Study {n}. {words}"),
            &title,
            &about,
        );
    }
    for args in [&["training"][..], &["training", "--shelf", "all"]] {
        let answer = reader.search(args);
        let passages = answer["shelves"].as_array().unwrap().iter();
        let count: usize = passages
            .map(|s| s["passages"].as_array().unwrap().len())
            .sum();
        assert_eq!(count, 5);
        let size = answer.to_string().len();
        assert!(size < 6_000, "{size}");
    }
    let size = out(&reader.run(&["document", "list"])).to_string().len();
    assert!(size < 6 * 400, "{size}");
}

/// Only macOS reads and draws these.
#[cfg(target_os = "macos")]
mod mac {
    use std::fmt::Write as _;

    use super::*;

    fn pdf(words: &str) -> String {
        let drawing = format!("BT /F 20 Tf 20 120 Td ({words}) Tj ET");
        let objects = [
            "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
            "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_owned(),
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 400 200]/Contents 5 0 R\
             /Resources<</Font<</F 4 0 R>>>>>>"
                .to_owned(),
            "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_owned(),
            format!("<</Length {}>>stream\n{drawing}\nendstream", drawing.len()),
        ];
        let mut out = "%PDF-1.4\n".to_owned();
        let mut table = "xref\n0 6\n0000000000 65535 f \n".to_owned();
        for (object, n) in objects.iter().zip(1..) {
            writeln!(table, "{:010} 00000 n ", out.len()).unwrap();
            writeln!(out, "{n} 0 obj\n{object}\nendobj").unwrap();
        }
        let at = out.len();
        out + &table + &format!("trailer<</Size 6/Root 1 0 R>>\nstartxref\n{at}\n%%EOF")
    }

    #[test]
    fn a_pdf_and_its_drawn_page_are_both_found_by_their_words() {
        let reader = Reader::new();
        let id = reader.add(
            "a.pdf",
            &pdf("Ferritin was measured in spring"),
            "Lab",
            &REPORT,
        );
        let page = reader.files.join("page.png");
        let page = page.to_str().unwrap();
        let drawn = out(&reader.run(&["document", "page", &id, "--to", page]));
        assert_eq!(
            (&drawn["width"], &drawn["height"]),
            (&json!(2000), &json!(1000))
        );
        assert!(err(&reader.run(&["document", "page", &id, "--to", page]))["message"].is_string());

        let scan = out(&reader.try_add(&[page], "Scan", &REPORT));
        assert_eq!(
            scan["text"],
            json!({ "pages": 1, "recognised": 1, "without_text": 0 })
        );
        let found = reader.search(&["ferritin", "--shelf", "personal"]);
        let read: Vec<_> = found["shelves"][0]["passages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| (p["title"].as_str().unwrap(), p["read"].as_str()))
            .collect();
        assert_eq!(read.len(), 2);
        assert!(read.contains(&("Lab", None)) && read.contains(&("Scan", Some("recognised"))));
    }

    #[test]
    fn a_page_is_not_drawn_into_a_repository() {
        let reader = Reader::new();
        let id = reader.add("a.pdf", &pdf("Some words in a report"), "Lab", &REPORT);
        let repository = reader.files.join("code");
        std::fs::create_dir_all(repository.join(".git")).unwrap();
        let to = repository.join("page.png");
        err(&reader.run(&["document", "page", &id, "--to", to.to_str().unwrap()]));
        assert!(!to.exists());
    }

    #[test]
    fn a_file_that_cannot_be_read_is_kept_and_says_why() {
        let reader = Reader::new();
        let path = reader.file("a.pdf", "not a pdf");
        let added = out(&reader.try_add(&[&path], "Broken", &REPORT));
        assert_eq!(added["text"]["failed"], "the file is not a readable PDF");
        let id = added["id"].as_str().unwrap();
        out(&reader.run(&["document", "open", id, "--path-only"]));
        let shown = err(&reader.run(&["document", "show", id]));
        assert!(
            shown["message"]
                .as_str()
                .unwrap()
                .contains("not a readable PDF")
        );
    }
}
