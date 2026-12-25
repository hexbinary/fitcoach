//! Cutting documents into passages, asking for them, and what a document
//! must say about itself.

// clippy.toml allows this in `#[test]` functions, but not in their helpers.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;

use fitcoach_api::{Document, read};
use fitcoach_core::check;
use fitcoach_core::library::{Match, merge, nearest, passages, pick, query, shares};
use serde_json::{Value, json};

fn words(count: usize, word: &str) -> String {
    vec![word; count].join(" ")
}

#[test]
fn a_short_text_is_one_passage_and_an_empty_one_is_none() {
    let cut = passages("Run easy.\n\nThen rest.\n");
    assert_eq!(cut.len(), 1);
    assert_eq!(cut[0].text, "Run easy.\n\nThen rest.");
    assert_eq!(cut[0].heading, None);
    assert_eq!(passages(" \n---\n"), []);
}

#[test]
fn a_long_text_is_cut_at_paragraphs_and_loses_nothing() {
    let text = format!(
        "{}\n\n{}\n\n{}",
        words(160, "one"),
        words(100, "two"),
        words(100, "three")
    );
    let cut = passages(&text);
    assert_eq!(cut.len(), 2);
    assert!(cut[0].text.ends_with("one"));
    assert!(cut[1].text.starts_with("two"));
    assert!(cut[1].text.ends_with("three"));

    // No paragraphs, then no lines either: still never too long.
    for joined in ["\n", " "] {
        let text = vec![words(10, "x"); 100].join(joined);
        let cut = passages(&text);
        let counts: Vec<_> = cut
            .iter()
            .map(|p| p.text.split_whitespace().count())
            .collect();
        assert_eq!(counts.iter().sum::<usize>(), 1_000);
        assert!(counts.iter().all(|c| *c <= 300), "{counts:?}");
    }
}

#[test]
fn a_heading_starts_a_passage_and_names_it() {
    let cut = passages("Before.\n# Hills\n\nUp.\n## Down\nSlowly.");
    let told: Vec<_> = cut
        .iter()
        .map(|p| (p.heading.as_deref(), p.text.as_str()))
        .collect();
    assert_eq!(
        told,
        [
            (None, "Before."),
            (Some("Hills"), "# Hills\n\nUp."),
            (Some("Down"), "## Down\nSlowly."),
        ]
    );
}

#[test]
fn a_question_keeps_the_words_that_tell() {
    let q = query("How much creatine should I take?").unwrap();
    assert_eq!(q.all, r#""much" AND "creatine" AND "take""#);
    assert_eq!(q.any, r#""much" OR "creatine" OR "take""#);
    // Only common words: better than nothing.
    assert_eq!(query("the who").unwrap().all, r#""the" AND "who""#);
    assert_eq!(query(" ?! "), None);
}

#[test]
fn nothing_typed_is_taken_for_a_command() {
    let q = query("title:x\" OR NEAR(a* b) -tendon").unwrap();
    assert_eq!(q.all, r#""title" AND "x" AND "near" AND "b" AND "tendon""#);
}

#[test]
fn two_lists_share_the_places_in_turns() {
    assert_eq!(shares(&[9, 9], 5), [3, 2]);
    assert_eq!(shares(&[1, 9], 5), [1, 4]);
    assert_eq!(shares(&[1, 1], 5), [1, 1]);
    assert_eq!(shares(&[9], 5), [5]);
    assert_eq!(shares(&[], 5), Vec::<usize>::new());
}

const EXTS: [&str; 2] = ["pdf", "md"];

fn report() -> Value {
    json!({
        "format": 1, "by": "athlete", "shelf": "personal", "title": "Knee visit",
        "date": "2030-02", "type": "visit_report", "written_by": "clinician",
        "files": [{ "file": "a".repeat(64), "ext": "pdf", "size": 9, "name": "visit.pdf" }],
    })
}

fn paper() -> Value {
    let mut value = report();
    value["shelf"] = "published".into();
    value["type"] = "paper".into();
    value["written_by"] = "publisher".into();
    value["source"] = "https://example.org/1".into();
    value["text_is"] = "original".into();
    value
}

fn problems(value: &Value, replaced: &[(&str, &[&str])]) -> Vec<String> {
    let document: Document = read(value).unwrap();
    let replaced: BTreeMap<String, Vec<String>> = replaced
        .iter()
        .map(|(id, by)| {
            (
                (*id).to_owned(),
                by.iter().map(|s| (*s).to_owned()).collect(),
            )
        })
        .collect();
    check::document(&document, "me", &replaced, &EXTS)
}

#[test]
fn a_report_and_a_paper_are_fine() {
    assert_eq!(problems(&report(), &[]), Vec::<String>::new());
    assert_eq!(problems(&paper(), &[]), Vec::<String>::new());
    let mut summary = paper();
    summary["text_is"] = "summary".into();
    summary["summary_by"] = "a model".into();
    assert_eq!(problems(&summary, &[]), Vec::<String>::new());
}

#[test]
fn each_shelf_has_its_own_rules() {
    let mut mixed = report();
    mixed["type"] = "paper".into();
    mixed["source"] = "https://example.org/1".into();
    mixed["text_is"] = "original".into();
    assert_eq!(
        problems(&mixed, &[]),
        [
            "type: paper is not for the personal shelf",
            "source: only for the published shelf",
            "text_is: only for the published shelf",
        ]
    );
    let mut bare = paper();
    bare.as_object_mut().unwrap().remove("source");
    bare["text_is"] = "summary".into();
    assert_eq!(
        problems(&bare, &[]),
        [
            "source: needed for the published shelf",
            "summary_by: needed for a summary",
        ]
    );
}

#[test]
fn a_date_is_as_exact_as_it_is_known() {
    for (date, fine) in [
        ("2030-02-28", true),
        ("2030-02", true),
        ("2030", true),
        ("unknown", true),
        ("2030-02-30", false),
        ("2030-13", false),
        ("30-2-2030x", false),
        ("+203", false),
        ("", false),
    ] {
        let mut value = report();
        value["date"] = date.into();
        assert_eq!(problems(&value, &[]).is_empty(), fine, "{date}");
    }
}

#[test]
fn a_document_cannot_take_over_from_itself() {
    let mut value = report();
    value["replaces"] = json!(["old", "other"]);
    let two: [(&str, &[&str]); 2] = [("old", &[]), ("other", &["old"])];
    assert_eq!(problems(&value, &two), Vec::<String>::new());
    value["replaces"] = json!(["old"]);
    assert_eq!(
        problems(&value, &[]),
        ["replaces[0]: there is no such document"]
    );
    let around: [(&str, &[&str]); 3] =
        [("old", &["older"]), ("older", &["me", "old"]), ("me", &[])];
    assert_eq!(
        problems(&value, &around),
        ["replaces: it would take over from itself"]
    );
}

#[test]
fn a_file_of_another_kind_is_refused() {
    let mut value = report();
    value["files"][0]["ext"] = "exe".into();
    value["files"][0]["size"] = 0.into();
    assert_eq!(problems(&value, &[]).len(), 2);
    value["files"] = json!([]);
    assert_eq!(problems(&value, &[]), ["files: 1 to 1000"]);
}

#[test]
fn the_nearest_vectors_come_first() {
    let vectors = [
        (1, vec![0.0, 1.0]),
        (2, vec![1.0, 0.0]),
        (3, vec![0.6, 0.8]),
        // From another model, so it cannot be compared.
        (4, vec![1.0]),
        (5, vec![1.0, 0.0]),
    ];
    assert_eq!(nearest(&[1.0, 0.0], &vectors), [2, 5, 3, 1]);
    assert_eq!(nearest(&[1.0, 0.0], &[]), Vec::<i64>::new());
}

#[test]
fn what_two_lists_agree_on_comes_first() {
    assert_eq!(merge(&[vec![1, 2, 3], vec![3, 4]]), [3, 1, 2, 4]);
    assert_eq!(merge(&[vec![], vec![8, 7]]), [8, 7]);
    assert_eq!(merge(&[]), Vec::<i64>::new());
    // The far end of a long list counts for nothing.
    let long: Vec<i64> = (0..80).collect();
    assert_eq!(merge(&[long]).len(), 50);
}

#[test]
fn one_document_gives_only_so_many_passages() {
    let list = [("a", 1), ("a", 2), ("a", 3), ("b", 4), ("c", 5), ("b", 6)];
    let picked = pick(list, |(document, _)| *document, 4, 2);
    assert_eq!(picked, [("a", 1), ("a", 2), ("b", 4), ("c", 5)]);
}

#[test]
fn a_score_says_how_well_a_passage_fits() {
    let named = |score| Match::of(score).map(Match::name);
    assert_eq!(named(9.0), Some("close"));
    assert_eq!(named(3.4), Some("loose"));
    assert_eq!(named(1.0), None);
    assert_eq!(named(f32::NAN), None);
}
