//! Laboratory results: proposed by Claude, compared with the page, decided
//! by the athlete, and followed over time. All values are invented.

// clippy.toml allows this in `#[test]` functions, but not in their helpers.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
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

struct Athlete {
    tmp: tempfile::TempDir,
}

const PAGE: &str = "Lab report\n55\nFerritin 30-400 ug/L 03/Feb/2030 10:32\n1.55\n\
    TSH 0.30-4.20 mIU/L\nHepatitis B Negative\n";

fn sheet(document: &str) -> Value {
    json!({
        "document": document,
        "date": "2030-02-03",
        "results": [
            { "page": 1, "test": "Ferritin", "value": "55", "unit": "ug/L", "range": "30-400" },
            { "page": 1, "test": "TSH", "value": "1.65", "unit": "mIU/L", "range": "0.30-4.20" },
            { "page": 1, "test": "Hepatitis B", "value": "Negative" },
        ],
    })
}

impl Athlete {
    fn new() -> Self {
        Self {
            tmp: tempfile::tempdir().unwrap(),
        }
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_fitcoach"))
            .args(args)
            .env("FITCOACH_HOME", self.tmp.path().join("data"))
            .output()
            .unwrap()
    }

    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.tmp.path().join(name);
        std::fs::write(&path, text).unwrap();
        path
    }

    fn with(&self, args: &[&str], value: &Value) -> Output {
        let path = self.file("rows.json", &value.to_string());
        let mut all = args.to_vec();
        all.extend(["--file", path.to_str().unwrap()]);
        self.run(&all)
    }

    /// Adds a report, a text file here, and returns its id.
    fn report(&self, name: &str, text: &str) -> String {
        let path = self.file(name, text);
        let args = [
            "document",
            "add",
            path.to_str().unwrap(),
            "--shelf",
            "personal",
            "--type",
            "lab_results",
            "--title",
            "Lab",
            "--date",
            "2030-02-03",
            "--written-by",
            "clinician",
        ];
        out(&self.run(&args))["id"].as_str().unwrap().to_owned()
    }

    fn propose(&self, sheet: &Value) -> Value {
        out(&self.with(&["result", "propose", "--by", "claude"], sheet))
    }

    fn list(&self, standing: &str) -> Value {
        out(&self.run(&["result", "list", "--standing", standing]))
    }
}

/// Test names in a list of results.
fn tests(list: &Value) -> Vec<&str> {
    let mut names: Vec<_> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["test"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    names
}

#[test]
fn nothing_counts_until_the_athlete_accepts_it() {
    let athlete = Athlete::new();
    let id = athlete.report("a.txt", PAGE);
    let kept = athlete.propose(&sheet(&id[..12]));
    assert_eq!((&kept["kept"], &kept["on_page"]), (&json!(3), &json!(2)));
    // Misread: 1.55 is on the page, 1.65 is not.
    assert_eq!(kept["to_look_at"][0]["test"], "TSH");
    assert_eq!(kept["to_look_at"][0]["not_found"], json!(["value"]));

    let accepted = athlete.list("accepted");
    assert_eq!(
        (&accepted["found"], &accepted["waiting_for_a_decision"]),
        (&json!(0), &json!(3))
    );
    let history = out(&athlete.run(&["result", "history", "ferritin"]));
    assert_eq!(
        (&history["found"], &history["waiting_for_a_decision"]),
        (&json!(0), &json!(1))
    );

    // Claude cannot accept, and the whole document leaves out the doubtful.
    let by = |who: &str| athlete.run(&["result", "accept", "--document", &id, "--by", who]);
    err(&by("claude"));
    let accepted = out(&by("athlete"));
    assert_eq!(accepted["accepted"], 2);
    assert_eq!(tests(&accepted["not_accepted"]), ["TSH"]);
    let list = athlete.list("accepted");
    assert_eq!(tests(&list["results"]), ["Ferritin", "Hepatitis B"]);

    let tsh = kept["to_look_at"][0]["id"].as_str().unwrap();
    let args = [
        "result", "correct", tsh, "--value", "1.55", "--by", "athlete",
    ];
    assert_eq!(out(&athlete.run(&args))["check"], "on_page");
    assert_eq!(athlete.list("accepted")["found"], 3);
    assert_eq!(athlete.list("proposed")["found"], 0);
}

#[test]
fn reading_a_page_again_never_undoes_a_decision() {
    let athlete = Athlete::new();
    let id = athlete.report("a.txt", PAGE);
    athlete.propose(&sheet(&id));
    let again = athlete.propose(&sheet(&id));
    assert_eq!(
        (&again["kept"], &again["unchanged"]),
        (&json!(0), &json!(3))
    );
    let proposed = athlete.list("proposed");
    let id_of = |test: &str| {
        let results = proposed["results"].as_array().unwrap();
        let found = results.iter().find(|r| r["test"] == test).unwrap();
        found["id"].as_str().unwrap().to_owned()
    };
    out(&athlete.run(&["result", "accept", &id_of("Ferritin"), "--by", "athlete"]));
    out(&athlete.run(&["result", "reject", &id_of("TSH"), "--by", "athlete"]));

    let mut other = sheet(&id);
    for row in 0..3 {
        other["results"][row]["value"] = "999".into();
    }
    let later = athlete.propose(&other);
    assert_eq!(
        (&later["kept"], &later["decided_before"]),
        (&json!(1), &json!(2))
    );
    assert_eq!(athlete.list("accepted")["results"][0]["value"], "55");
    assert_eq!(athlete.list("rejected")["results"][0]["value"], "1.65");
}

#[test]
fn a_sheet_with_a_mistake_is_refused_whole() {
    let athlete = Athlete::new();
    let id = athlete.report("a.txt", PAGE);
    let mut bad = sheet(&id);
    bad["results"][0]["value"] = "".into();
    bad["results"][1]["page"] = 2.into();
    bad["results"][2] = bad["results"][1].clone();
    let refused = err(&athlete.with(&["result", "propose", "--by", "claude"], &bad));
    assert_eq!(
        refused["problems"],
        json!([
            "results[0].value: empty",
            "results[2].test: twice on this page: name them as the page tells them apart",
            "TSH: there is no page 2"
        ])
    );
    // What Claude read has to come from somewhere.
    let mut nowhere = sheet(&id);
    nowhere["document"] = Value::Null;
    err(&athlete.with(&["result", "propose", "--by", "claude"], &nowhere));
    let mut unknown = sheet(&id);
    unknown["results"][0]["meaning"] = "low".into();
    err(&athlete.with(&["result", "propose", "--by", "claude"], &unknown));
    assert_eq!(athlete.list("proposed")["found"], 0);
}

#[test]
fn one_test_is_followed_from_one_laboratory_to_the_next() {
    let athlete = Athlete::new();
    for (date, test, value, unit) in [
        ("2028-05", "Glucose", "90", "mg/dL"),
        ("2029-05-01", "glucose random", "5.2", "mmol/L"),
        ("2030-05-01", "Glucose", "<5.60", "mmol/L"),
        ("2027", "Glucose", "3+", "strip"),
        ("2030-05-01", "Glucose, fasting", "4.9", "mmol/L"),
    ] {
        let typed = json!({
            "date": date, "results": [{ "test": test, "value": value, "unit": unit }],
        });
        assert_eq!(out(&athlete.with(&["result", "add"], &typed))["kept"], 1);
    }
    let history = out(&athlete.run(&["result", "history", "GLUCOSE"]));
    let told: Vec<_> = history["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["value"].as_str().unwrap(), r.get("in_newest_unit")))
        .collect();
    assert_eq!(
        told,
        [
            ("<5.60", None),
            ("5.2", None),
            ("90", Some(&json!(5.0))),
            ("3+", Some(&Value::Null)),
        ]
    );
    assert_eq!(history["newest_unit"], "mmol/L");
}

#[test]
fn results_stay_when_their_document_is_forgotten() {
    let athlete = Athlete::new();
    let id = athlete.report("a.txt", PAGE);
    athlete.propose(&sheet(&id));
    out(&athlete.run(&["result", "accept", "--document", &id, "--by", "athlete"]));
    let forgot = out(&athlete.run(&[
        "forget", "entered", "--kind", "document", "--item", &id, "--reason", "test", "--yes",
    ]));
    assert_eq!(forgot["results_kept_from_it"], 3);
    assert_eq!(athlete.list("accepted")["found"], 2);
    assert_eq!(
        athlete.list("proposed")["results"][0]["check"],
        "no_document"
    );
}

#[test]
fn a_list_of_results_stays_small() {
    let athlete = Athlete::new();
    let rows: Vec<Value> = (0..60)
        .map(|n| {
            json!({ "test": format!("Some longer test {n}"), "value": "12.34",
                "unit": "10*9/L", "range": "10.00-20.00" })
        })
        .collect();
    let typed = json!({ "date": "2030-01-02", "results": rows });
    out(&athlete.with(&["result", "add"], &typed));
    let list = athlete.list("accepted");
    assert_eq!((&list["found"], &list["shown"]), (&json!(60), &json!(40)));
    let size = list.to_string().len();
    assert!(size < 6_000, "{size}");
}
