//! Laboratory results and body scans: what a printed value says, whether it
//! is on its page, and how one test is followed over time (ADR-0011).

use fitcoach_api::TestResult;

/// Whether a value is exact, or only a limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    /// Below the number.
    Below,
    /// Above it.
    Above,
}

/// A printed value that is a number, such as `5.60` or `<5`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Number {
    /// The number.
    pub number: f64,
    /// Whether the value is only known to be below or above it.
    pub limit: Option<Limit>,
}

/// Reads a printed value; `None` if it is words, or a number that could be
/// read in two ways, such as `5,6`.
#[must_use]
pub fn number(value: &str) -> Option<Number> {
    let text = value.trim();
    let (limit, text) = if let Some(rest) = text.strip_prefix(['<', '≤']) {
        (Some(Limit::Below), rest)
    } else if let Some(rest) = text.strip_prefix(['>', '≥']) {
        (Some(Limit::Above), rest)
    } else {
        (None, text)
    };
    let text = text.trim_start_matches('=').trim();
    let whole = text.split('.').next().unwrap_or(text);
    let digits = if whole.contains(',') {
        let groups: Vec<&str> = whole.trim_start_matches('-').split(',').collect();
        let fine = (1..=3).contains(&groups[0].len()) && groups[1..].iter().all(|g| g.len() == 3);
        // `1,234` is still taken for a thousand and more: a decimal comma
        // with three places is not how results are printed.
        fine.then(|| text.replace(',', ""))?
    } else {
        text.to_owned()
    };
    let plain = digits.trim_start_matches('-');
    let printed = plain.chars().all(|c| c.is_ascii_digit() || c == '.')
        && plain.starts_with(|c: char| c.is_ascii_digit());
    let number = digits.parse().ok().filter(|_| printed)?;
    Some(Number { number, limit })
}

/// What could not be found on the page: `test`, `value` or `range`. Empty
/// when all of it is there.
///
/// A right number beside the wrong test is not found out: the page's text
/// does not say what stands beside what.
#[must_use]
pub fn compare(result: &TestResult, page: &str) -> Vec<&'static str> {
    let lower = page.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let has_words = |text: &str| {
        text.to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .all(|w| words.contains(&w))
    };
    let mut missing = Vec::new();
    if !has_words(&result.test) {
        missing.push("test");
    }
    if !printed(page, &result.value) {
        missing.push("value");
    }
    if result.range.as_ref().is_some_and(|r| !printed(page, r)) {
        missing.push("range");
    }
    missing
}

/// Whether a page has this, whatever the spaces in it, and not as part of a
/// longer number or word.
fn printed(page: &str, wanted: &str) -> bool {
    let even = |text: &str| -> Vec<char> {
        text.to_lowercase()
            .chars()
            .map(|c| match c {
                '–' | '—' | '−' => '-',
                c => c,
            })
            .collect()
    };
    let page = even(page);
    let mut wanted = even(wanted);
    wanted.retain(|c| !c.is_whitespace());
    (0..page.len()).any(|start| {
        let mut at = start;
        for (i, c) in wanted.iter().enumerate() {
            while i > 0 && page.get(at).is_some_and(|c| c.is_whitespace()) {
                at += 1;
            }
            if page.get(at) != Some(c) {
                return false;
            }
            at += 1;
        }
        let before = page[..start].iter().rev().copied();
        let after = page[at..].iter().copied();
        !wanted.is_empty()
            && ends_there(wanted[0], before)
            && ends_there(wanted[wanted.len() - 1], after)
    })
}

/// Whether a number or word whose last character is `edge` does not go on
/// into what is next to it.
fn ends_there(edge: char, mut next: impl Iterator<Item = char>) -> bool {
    match (edge, next.next()) {
        (_, None) => true,
        (edge, Some(c)) if edge.is_ascii_digit() => {
            let goes_on = matches!(c, '.' | ',') && next.next().is_some_and(|c| c.is_ascii_digit());
            !(c.is_ascii_digit() || goes_on)
        }
        (edge, Some(c)) => !(edge.is_alphabetic() && c.is_alphabetic()),
    }
}

/// What a unit measures, so that only like is compared with like.
#[derive(Debug, Clone, Copy)]
enum Measure {
    /// A substance with this many grams in a mole.
    Molar(f64),
    /// A substance measured by mass alone.
    Mass,
    /// Cells, in units of 10^9 per litre.
    Cells,
    /// A share of the whole.
    Share,
    /// Glycated haemoglobin, by its two scales.
    Glycated,
    /// Units per litre, in thousandths.
    Activity,
    /// Body mass.
    Weight,
    /// Anything else: only the same unit is comparable.
    Same,
}

/// A test, its other names, and what its units measure. Names are lowercase
/// words with single spaces.
const TESTS: &[(&str, &[&str], Measure)] = &[
    (
        "white cells",
        &[
            "wbc",
            "white blood cells",
            "white blood cell count",
            "leukocytes",
        ],
        Measure::Cells,
    ),
    (
        "red cells",
        &[
            "rbc",
            "red blood cells",
            "red blood cell count",
            "erythrocytes",
        ],
        Measure::Cells,
    ),
    ("platelets", &["plt", "platelet count"], Measure::Cells),
    (
        "neutrophils",
        &["neutrophils absolute", "absolute neutrophils"],
        Measure::Cells,
    ),
    (
        "lymphocytes",
        &["lymphocytes absolute", "absolute lymphocytes"],
        Measure::Cells,
    ),
    ("haemoglobin", &["hemoglobin", "hgb", "hb"], Measure::Mass),
    ("haematocrit", &["hematocrit", "hct"], Measure::Share),
    (
        "glycated haemoglobin",
        &["hba1c", "hemoglobin a1c", "haemoglobin a1c", "a1c"],
        Measure::Glycated,
    ),
    ("ferritin", &["serum ferritin"], Measure::Mass),
    (
        "iron",
        &["serum iron", "iron total"],
        Measure::Molar(55.845),
    ),
    (
        "transferrin saturation",
        &["iron saturation", "tsat"],
        Measure::Share,
    ),
    (
        "glucose",
        &["glucose random", "glucose serum"],
        Measure::Molar(180.156),
    ),
    (
        "fasting glucose",
        &["glucose fasting"],
        Measure::Molar(180.156),
    ),
    (
        "total cholesterol",
        &["cholesterol", "cholesterol total"],
        Measure::Molar(386.65),
    ),
    (
        "ldl cholesterol",
        &[
            "ldl",
            "ldl c",
            "cholesterol ldl",
            "low density lipoprotein cholesterol",
        ],
        Measure::Molar(386.65),
    ),
    (
        "hdl cholesterol",
        &[
            "hdl",
            "hdl c",
            "cholesterol hdl",
            "high density lipoprotein cholesterol",
        ],
        Measure::Molar(386.65),
    ),
    (
        "non hdl cholesterol",
        &["cholesterol non hdl", "non hdl c"],
        Measure::Molar(386.65),
    ),
    ("triglycerides", &["triglyceride"], Measure::Molar(885.4)),
    (
        "creatinine",
        &["creatinine serum", "serum creatinine"],
        Measure::Molar(113.12),
    ),
    (
        "filtration rate",
        &["egfr", "gfr", "estimated gfr", "glomerular filtration rate"],
        Measure::Same,
    ),
    // Reported as urea, or as the nitrogen in it: not the same number.
    ("urea", &["urea serum"], Measure::Molar(60.06)),
    (
        "urea nitrogen",
        &["bun", "blood urea nitrogen"],
        Measure::Molar(28.014),
    ),
    ("uric acid", &["urate"], Measure::Molar(168.11)),
    (
        "total bilirubin",
        &["bilirubin total", "bilirubin"],
        Measure::Molar(584.66),
    ),
    (
        "alt",
        &["alanine aminotransferase", "sgpt", "alt sgpt"],
        Measure::Activity,
    ),
    (
        "ast",
        &["aspartate aminotransferase", "sgot", "ast sgot"],
        Measure::Activity,
    ),
    ("alp", &["alkaline phosphatase"], Measure::Activity),
    (
        "ggt",
        &["gamma glutamyl transferase", "gamma gt"],
        Measure::Activity,
    ),
    (
        "creatine kinase",
        &["ck", "cpk", "ck total"],
        Measure::Activity,
    ),
    ("albumin", &["albumin serum"], Measure::Mass),
    (
        "c reactive protein",
        &["crp", "hs crp", "crp high sensitivity"],
        Measure::Mass,
    ),
    ("calcium", &["calcium total"], Measure::Molar(40.078)),
    ("magnesium", &["magnesium serum"], Measure::Molar(24.305)),
    ("sodium", &["na"], Measure::Same),
    ("potassium", &["k"], Measure::Same),
    (
        "tsh",
        &["thyroid stimulating hormone", "thyrotropin"],
        Measure::Activity,
    ),
    (
        "free t4",
        &["ft4", "t4 free", "thyroxine free"],
        Measure::Molar(776.87),
    ),
    (
        "vitamin d",
        &[
            "25 hydroxy vitamin d",
            "25 oh vitamin d",
            "vitamin d 25 hydroxy",
            "25 hydroxyvitamin d",
        ],
        Measure::Molar(400.64),
    ),
    (
        "vitamin b12",
        &["b12", "cobalamin"],
        Measure::Molar(1355.37),
    ),
    (
        "folate",
        &["folic acid", "serum folate"],
        Measure::Molar(441.4),
    ),
    (
        "testosterone",
        &["testosterone total", "total testosterone"],
        Measure::Molar(288.42),
    ),
    (
        "body fat",
        &[
            "body fat percentage",
            "total body fat",
            "fat percentage",
            "percent fat",
        ],
        Measure::Share,
    ),
    (
        "fat mass",
        &["total fat mass", "total body fat mass"],
        Measure::Weight,
    ),
    (
        "lean mass",
        &["total lean mass", "total body lean mass"],
        Measure::Weight,
    ),
    (
        "bone mineral density",
        &["bmd", "total bmd", "total body bmd"],
        Measure::Same,
    ),
];

/// What a test is followed under: the name in the list if it is known,
/// otherwise its own, without capitals and punctuation.
#[must_use]
pub fn followed_as(test: &str) -> String {
    let plain = plain(test);
    known(&plain).map_or(plain, |(name, _)| name.to_owned())
}

fn plain(text: &str) -> String {
    text.to_lowercase()
        .replace('%', " percentage ")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn known(plain: &str) -> Option<(&'static str, Measure)> {
    TESTS
        .iter()
        .find(|(name, others, _)| *name == plain || others.contains(&plain))
        .map(|(name, _, measure)| (*name, *measure))
}

/// A unit without the differences in how it is written.
fn unit(text: &str) -> String {
    let text = text
        .trim()
        .replace(['µ', 'μ'], "u")
        .replace(['*', '^'], "")
        .replace("mcg", "ug")
        .replace(char::is_whitespace, "")
        .to_lowercase();
    text.strip_prefix('x').unwrap_or(&text).to_owned()
}

/// A value in another unit of the same test; `None` when that is not known
/// to be possible.
#[must_use]
pub fn convert(test: &str, value: f64, from: Option<&str>, to: Option<&str>) -> Option<f64> {
    let (from, to) = (from.map(unit), to.map(unit));
    if from == to {
        return Some(value);
    }
    let (from, to) = (from?, to?);
    let (_, measure) = known(&plain(test))?;
    if matches!(measure, Measure::Glycated) {
        // NGSP % = 0.09148 × IFCC mmol/mol + 2.152.
        return match (from.as_str(), to.as_str()) {
            ("mmol/mol", "%") => Some(0.091_48 * value + 2.152),
            ("%", "mmol/mol") => Some((value - 2.152) / 0.091_48),
            _ => None,
        };
    }
    Some(value * in_base(measure, &from)? / in_base(measure, &to)?)
}

/// How much one of this unit is, in the measure's own base unit.
fn in_base(measure: Measure, unit: &str) -> Option<f64> {
    // Grams per litre.
    let mass = match unit {
        "g/l" | "mg/ml" => Some(1.0),
        "g/dl" => Some(10.0),
        "mg/dl" => Some(1e-2),
        "mg/l" | "ug/ml" => Some(1e-3),
        "ug/dl" => Some(1e-5),
        "ug/l" | "ng/ml" => Some(1e-6),
        "ng/dl" => Some(1e-8),
        "ng/l" | "pg/ml" => Some(1e-9),
        _ => None,
    };
    match measure {
        Measure::Mass => mass,
        // Moles per litre.
        Measure::Molar(grams) => mass.map(|m| m / grams).or(match unit {
            "mol/l" => Some(1.0),
            "mmol/l" => Some(1e-3),
            "umol/l" => Some(1e-6),
            "nmol/l" => Some(1e-9),
            "pmol/l" => Some(1e-12),
            _ => None,
        }),
        Measure::Cells => match unit {
            "109/l" | "10e9/l" | "g/l" | "k/ul" | "103/ul" | "10e3/ul" | "thousand/ul" => Some(1.0),
            "1012/l" | "10e12/l" | "t/l" | "m/ul" | "106/ul" | "10e6/ul" | "million/ul" => {
                Some(1e3)
            }
            "cells/ul" | "/ul" => Some(1e-3),
            _ => None,
        },
        Measure::Share => match unit {
            "%" => Some(1e-2),
            "l/l" | "ratio" | "fraction" => Some(1.0),
            _ => None,
        },
        Measure::Activity => match unit {
            "u/l" | "iu/l" => Some(1e3),
            "mu/l" | "miu/l" | "uiu/ml" | "uu/ml" => Some(1.0),
            _ => None,
        },
        Measure::Weight => match unit {
            "kg" => Some(1.0),
            "g" => Some(1e-3),
            "lb" | "lbs" => Some(0.453_592_37),
            _ => None,
        },
        Measure::Glycated | Measure::Same => None,
    }
}
