//! Reading printed values, finding them on a page, and following a test
//! from one laboratory to the next. All values are invented.

// clippy.toml allows this in `#[test]` functions, but not in their helpers.
#![allow(clippy::unwrap_used)]

use fitcoach_api::{TestResult, read};
use fitcoach_core::check;
use fitcoach_core::results::{Limit, compare, convert, followed_as, number};
use serde_json::{Value, json};

fn row(more: &Value) -> TestResult {
    let mut value = json!({
        "format": 1, "by": "claude", "test": "Ferritin", "value": "55", "unit": "ug/L",
        "range": "30-400", "date": "2030-02-03", "document": "d", "page": 1,
        "standing": "proposed",
    });
    for (field, given) in more.as_object().unwrap() {
        value[field] = given.clone();
    }
    read(&value).unwrap()
}

#[test]
fn a_printed_value_is_a_number_a_limit_or_words() {
    let plain = |text: &str| number(text).map(|n| (n.number, n.limit));
    assert_eq!(plain("5.60"), Some((5.6, None)));
    assert_eq!(plain("< 5"), Some((5.0, Some(Limit::Below))));
    assert_eq!(plain(">=90"), Some((90.0, Some(Limit::Above))));
    assert_eq!(plain("-1.2"), Some((-1.2, None)));
    assert_eq!(plain("1,234.5"), Some((1234.5, None)));
    // Two ways to read it, or none.
    for text in [
        "5,6", "12,34", "Negative", "", "<", "1e5", "nan", "inf", "5 to 6", "1.2.3",
    ] {
        assert_eq!(plain(text), None, "{text}");
    }
}

/// How a table comes out of a PDF: rows cut up, numbers whole.
const PAGE: &str = "Patient: A. Person 15\n55\nFerritin 30-400 ug/L 03/Feb/2030 10:32\n\
    1.55\nTSH 0.30-4.20 mU/L\n< 0.5\nCRP <5.0 mg/L\nHepatitis B Negative\n1,250\nCK 40-200 U/L\n";

#[test]
fn a_result_on_its_page_is_found() {
    for more in [
        json!({}),
        json!({ "test": "TSH", "value": "1.55", "range": "0.30-4.20" }),
        json!({ "test": "CRP", "value": "<0.5", "range": "<5.0" }),
        json!({ "test": "Hepatitis B", "value": "negative", "range": null }),
        json!({ "test": "CK", "value": "1,250", "range": "40 - 200" }),
    ] {
        assert_eq!(compare(&row(&more), PAGE), Vec::<&str>::new(), "{more}");
    }
}

#[test]
fn what_is_not_on_the_page_is_named() {
    for (more, missing) in [
        // Misread, or part of another number.
        (json!({ "value": "56" }), vec!["value"]),
        (json!({ "value": "5" }), vec!["value"]),
        (json!({ "value": "250" }), vec!["value"]),
        (json!({ "value": "5.5" }), vec!["value"]),
        (json!({ "range": "30-40" }), vec!["range"]),
        // A limit that the page does not print.
        (json!({ "value": "<55" }), vec!["value"]),
        (json!({ "value": "Positive" }), vec!["value"]),
        (
            json!({ "test": "Transferrin", "value": "9" }),
            vec!["test", "value"],
        ),
    ] {
        assert_eq!(compare(&row(&more), PAGE), missing, "{more}");
    }
}

#[test]
fn names_of_one_test_are_followed_together() {
    for (one, other) in [
        ("ALT", "Alanine Aminotransferase"),
        ("Hemoglobin A1c", "HbA1c"),
        ("LDL-Cholesterol", "Cholesterol, LDL"),
        ("25-Hydroxy Vitamin D", "Vitamin D"),
        ("% Fat", "body fat percentage"),
    ] {
        let same = followed_as(one) == followed_as(other);
        assert_eq!(same, one != "% Fat", "{one} and {other}");
    }
    // Alike, but not the same.
    for (one, other) in [
        ("HDL", "LDL"),
        ("Urea", "BUN"),
        ("Hemoglobin", "Hemoglobin A1c"),
        ("Glucose", "Glucose, fasting"),
        ("Bilirubin, Total", "Bilirubin, Direct"),
    ] {
        assert_ne!(followed_as(one), followed_as(other), "{one} and {other}");
    }
    assert_eq!(followed_as("Some New-Marker"), "some new marker");
}

/// The usual printed factors, to three digits.
#[test]
fn units_convert_by_the_published_factors() {
    for (test, from, to, factor) in [
        ("Glucose", "mg/dL", "mmol/L", 0.0555),
        ("Cholesterol", "mg/dL", "mmol/L", 0.0259),
        ("Triglycerides", "mg/dL", "mmol/L", 0.0113),
        ("Creatinine", "mg/dL", "umol/L", 88.4),
        ("BUN", "mg/dL", "mmol/L", 0.357),
        ("Uric acid", "mg/dL", "umol/L", 59.5),
        ("Bilirubin", "mg/dL", "µmol/L", 17.1),
        ("Calcium", "mg/dL", "mmol/L", 0.250),
        ("Iron", "mcg/dL", "umol/L", 0.179),
        ("Vitamin D", "ng/mL", "nmol/L", 2.50),
        ("Vitamin B12", "pg/mL", "pmol/L", 0.738),
        ("Folate", "ng/mL", "nmol/L", 2.27),
        ("Free T4", "ng/dL", "pmol/L", 12.9),
        ("Testosterone", "ng/dL", "nmol/L", 0.0347),
        ("Hemoglobin", "g/dL", "g/L", 10.0),
        ("Ferritin", "ng/mL", "ug/L", 1.0),
        ("CRP", "mg/dL", "mg/L", 10.0),
        ("Hematocrit", "%", "L/L", 0.01),
        ("WBC", "K/uL", "10*9/L", 1.0),
        ("RBC", "M/uL", "x10^12/L", 1.0),
        ("TSH", "uIU/mL", "mIU/L", 1.0),
        ("Lean mass", "lb", "kg", 0.454),
    ] {
        let there = convert(test, 1.0, Some(from), Some(to)).unwrap();
        assert!((there / factor - 1.0).abs() < 0.005, "{test}: {there}");
        let back = convert(test, there, Some(to), Some(from)).unwrap();
        assert!((back - 1.0).abs() < 1e-9, "{test}");
    }
    let a1c = convert("HbA1c", 42.0, Some("mmol/mol"), Some("%")).unwrap();
    assert!((a1c - 6.0).abs() < 0.01, "{a1c}");
}

#[test]
fn what_cannot_be_converted_is_not_guessed() {
    assert_eq!(convert("Glucose", 5.0, Some("mmol/L"), Some("g")), None);
    assert_eq!(convert("Glucose", 5.0, Some("mmol/L"), None), None);
    assert_eq!(convert("Ferritin", 5.0, Some("ug/L"), Some("pmol/L")), None);
    assert_eq!(convert("New marker", 5.0, Some("mg/dL"), Some("g/L")), None);
    // The same unit, written in another way, needs no list.
    assert_eq!(
        convert("New marker", 5.0, Some("ug/L"), Some("µg / L")),
        Some(5.0)
    );
    assert_eq!(convert("Ratio", 5.0, None, None), Some(5.0));
}

#[test]
fn only_the_athlete_accepts_or_types_in() {
    let fine = |more: Value| check::result(&row(&more));
    assert_eq!(fine(json!({})), Vec::<String>::new());
    assert_eq!(
        fine(json!({ "standing": "accepted" })),
        ["standing: only the athlete accepts or rejects"]
    );
    assert_eq!(
        fine(json!({ "document": null, "page": null })),
        ["document: needed for what is read from one"]
    );
    let typed = json!({ "by": "athlete", "standing": "accepted", "document": null, "page": null });
    assert_eq!(fine(typed), Vec::<String>::new());
    assert_eq!(
        fine(json!({ "value": " ", "date": "soon", "page": 0 })),
        [
            "value: empty",
            "date: YYYY-MM-DD, YYYY-MM, YYYY or unknown",
            "page: from 1"
        ]
    );
}
