//! Laboratory results and body scans: entering, deciding and following them
//! (ADR-0011). Worked out from the entered data when asked.

use std::collections::BTreeMap;

use clap::{Args, Subcommand};
use fitcoach_api::{By, FORMAT, Shelf, Standing, TestResult, kept, kind, read};
use fitcoach_core::check;
use fitcoach_core::results::{compare, convert, followed_as, number};
use fitcoach_store::{Audit, Content, DataFolder, Fetch, RawStore, RecordStore, Recorded, Source};
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use crate::fail::AppError;
use crate::library::{self, hex, short};
use crate::{Input, Who, enter, rebuild};

/// Unless the person says how many.
const RESULTS: usize = 40;
/// Rows in one file: more than any report has.
const MOST_ROWS: usize = 500;

/// What to do with results.
#[derive(Debug, Subcommand)]
pub(crate) enum Action {
    /// Keep results read from a document, for the athlete to decide on. Each
    /// is compared with the text of its page. The JSON has `document`,
    /// `date` and `results`, each with `page`, `test`, `value`, `unit`,
    /// `range` and `flag`, copied exactly as printed.
    Propose {
        #[command(flatten)]
        input: Input,
        #[command(flatten)]
        who: Who,
    },
    /// Keep results the athlete typed in. The same JSON; `document` and
    /// `page` can be left out.
    Add {
        #[command(flatten)]
        input: Input,
    },
    /// List results, newest first: the accepted ones, unless others are
    /// asked for.
    List {
        /// proposed, accepted or rejected.
        #[arg(long, value_parser = standing, default_value = "accepted")]
        standing: Standing,
        /// Only from this document.
        #[arg(long, value_name = "ID")]
        document: Option<String>,
        /// At most this many, up to 200. Otherwise 40.
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..=200))]
        limit: Option<u32>,
    },
    /// Accept proposed results. By document, only those found on their page:
    /// name the others one by one.
    Accept(Which),
    /// Reject results.
    Reject(Which),
    /// Correct a result, and accept it.
    Correct(Box<Correct>),
    /// One test over time, newest first, under any of its usual names. Each
    /// value as printed, and in the unit of the newest.
    History {
        /// The test's name.
        #[arg(required = true)]
        test: Vec<String>,
    },
}

/// Which results a decision is about.
#[derive(Debug, Args)]
pub(crate) struct Which {
    /// Their ids.
    #[arg(required_unless_present = "document", conflicts_with = "document")]
    ids: Vec<String>,
    /// All that are proposed from this document.
    #[arg(long, value_name = "ID")]
    document: Option<String>,
    #[command(flatten)]
    who: Who,
}

/// What a result should have said.
#[derive(Debug, Args)]
pub(crate) struct Correct {
    /// Its id.
    id: String,
    /// The test's name.
    #[arg(long)]
    test: Option<String>,
    /// The value.
    #[arg(long, allow_hyphen_values = true)]
    value: Option<String>,
    /// The unit; empty for none.
    #[arg(long)]
    unit: Option<String>,
    /// The reference range; empty for none.
    #[arg(long)]
    range: Option<String>,
    /// The laboratory's mark; empty for none.
    #[arg(long)]
    flag: Option<String>,
    /// When it was measured.
    #[arg(long)]
    date: Option<String>,
    #[command(flatten)]
    who: Who,
}

fn standing(name: &str) -> Result<Standing, String> {
    let found = Standing::ALL.into_iter().find(|s| s.name() == name);
    found.ok_or_else(|| "it is proposed, accepted or rejected".to_owned())
}

/// A file of results.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sheet {
    #[serde(default)]
    document: Option<String>,
    date: String,
    results: Vec<Row>,
}

/// One row of it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    #[serde(default)]
    page: Option<u32>,
    test: String,
    value: String,
    #[serde(default)]
    unit: Option<String>,
    #[serde(default)]
    range: Option<String>,
    #[serde(default)]
    flag: Option<String>,
    /// When it differs from the sheet's.
    #[serde(default)]
    date: Option<String>,
}

pub(crate) fn run(folder: &DataFolder, action: Action) -> Result<(Value, u8), AppError> {
    let value = match action {
        Action::Propose { input, who } => keep(folder, &input, who.by, Standing::Proposed)?,
        Action::Add { input } => keep(folder, &input, By::Athlete, Standing::Accepted)?,
        Action::List {
            standing,
            document,
            limit,
        } => list(folder, standing, document.as_deref(), limit)?,
        Action::Accept(which) => decide(folder, &which, Standing::Accepted)?,
        Action::Reject(which) => decide(folder, &which, Standing::Rejected)?,
        Action::Correct(correct) => correct_one(folder, *correct)?,
        Action::History { test } => history(folder, &test.join(" "))?,
    };
    Ok((value, 0))
}

/// Every result as it was last entered, by its id, with that version's time.
fn all(raw: &RawStore) -> Result<BTreeMap<String, TestResult>, AppError> {
    let mut found = BTreeMap::new();
    for (id, content) in raw.latest_all(Source::Entered, kind::RESULT)? {
        if let Content::Json(value) = content {
            let result =
                read(&value).map_err(|err| AppError::internal(format!("result {id}: {err}")))?;
            found.insert(id, result);
        }
    }
    Ok(found)
}

/// How many results were taken from these documents.
pub(crate) fn taken_from(raw: &RawStore, documents: &[&str]) -> Result<usize, AppError> {
    Ok(all(raw)?
        .values()
        .filter(|r| {
            r.document
                .as_deref()
                .is_some_and(|d| documents.contains(&d))
        })
        .count())
}

fn existing(folder: &DataFolder) -> Result<RawStore, AppError> {
    RawStore::open_existing(folder)?.ok_or_else(|| AppError::invalid("there are no results yet"))
}

/// Made from where a result is printed, so reading a page again names the
/// same ones.
fn id_of(result: &TestResult) -> String {
    let place = json!([
        result.document,
        result.page,
        result.test.trim().to_lowercase(),
        result.date
    ]);
    format!(
        "r-{}",
        &hex(&Sha256::digest(place.to_string().as_bytes()))[..12]
    )
}

fn keep(folder: &DataFolder, input: &Input, by: By, standing: Standing) -> Result<Value, AppError> {
    let sheet: Sheet = serde_json::from_value(enter::json_from(&input.file)?)
        .map_err(|err| AppError::refused("not kept", vec![err.to_string()]))?;
    if sheet.results.is_empty() || sheet.results.len() > MOST_ROWS {
        return Err(AppError::invalid(format!("results: 1 to {MOST_ROWS}")));
    }
    let earlier = match RawStore::open_existing(folder)? {
        Some(raw) => all(&raw)?,
        None => BTreeMap::new(),
    };
    let document = sheet
        .document
        .map(|start| personal(folder, &start))
        .transpose()?;
    let mut problems = Vec::new();
    let mut rows: BTreeMap<String, TestResult> = BTreeMap::new();
    let mut decided = 0;
    for (i, row) in sheet.results.into_iter().enumerate() {
        let result = TestResult {
            format: FORMAT,
            by,
            test: row.test,
            value: row.value,
            unit: row.unit,
            range: row.range,
            flag: row.flag,
            date: row.date.unwrap_or_else(|| sheet.date.clone()),
            document: document.clone(),
            page: row.page,
            standing,
        };
        let at = |problem: String| format!("results[{i}].{problem}");
        problems.extend(check::result(&result).into_iter().map(at));
        let id = id_of(&result);
        // What the athlete decided stays, whatever is read later.
        let stays = standing == Standing::Proposed
            && earlier
                .get(&id)
                .is_some_and(|r| r.standing != Standing::Proposed);
        if stays {
            decided += 1;
        } else if rows.insert(id, result).is_some() {
            problems.push(at(
                "test: twice on this page: name them as the page tells them apart".to_owned(),
            ));
        }
    }
    if let Some(document) = &document {
        problems.extend(past_the_end(folder, document, &rows)?);
    }
    if !problems.is_empty() {
        return Err(AppError::refused("the results were not kept", problems));
    }
    let command = match standing {
        Standing::Proposed => "result propose",
        _ => "result add",
    };
    let saved_at = input.saved_at.unwrap_or_else(Timestamp::now);
    let changed = save(folder, command, &rows, &earlier, saved_at)?;
    let checked = checked(folder, &rows)?;
    let count = |name: &str| checked.values().filter(|c| c.name() == name).count();
    let mut value = json!({
        "kept": changed,
        "unchanged": rows.len() - changed,
        "standing": standing.name(),
    });
    if decided > 0 {
        value["decided_before"] = decided.into();
    }
    if document.is_some() {
        value["on_page"] = count("on_page").into();
        value["to_look_at"] = checked
            .iter()
            .filter(|(_, c)| !matches!(c, Checked::OnPage))
            .filter_map(|(id, c)| Some(about(id, rows.get(id)?, Some(c))))
            .collect();
    }
    Ok(value)
}

/// The whole id of a document on the personal shelf.
fn personal(folder: &DataFolder, start: &str) -> Result<String, AppError> {
    let (reader, _) = library::open(folder)?;
    let rows = reader.documents()?;
    let id = library::one(rows.iter().map(|d| d.id.as_str()), start)?;
    if rows
        .iter()
        .any(|d| d.id == id && d.shelf != Shelf::Personal.name())
    {
        return Err(AppError::invalid(
            "document: results are taken from the personal shelf only",
        ));
    }
    Ok(id.to_owned())
}

/// Rows that name a page the document does not have.
fn past_the_end(
    folder: &DataFolder,
    document: &str,
    rows: &BTreeMap<String, TestResult>,
) -> Result<Vec<String>, AppError> {
    let (reader, _) = library::open(folder)?;
    let shown = reader.shown(document)?;
    if shown.failed.is_some() {
        return Ok(Vec::new());
    }
    let pages = shown.parts.len();
    Ok(rows
        .values()
        .filter(|r| r.page.is_some_and(|p| p as usize > pages))
        .map(|r| format!("{}: there is no page {}", r.test, r.page.unwrap_or(0)))
        .collect())
}

/// Keeps the rows that differ from what was there, all or none.
fn save(
    folder: &DataFolder,
    command: &str,
    rows: &BTreeMap<String, TestResult>,
    earlier: &BTreeMap<String, TestResult>,
    saved_at: Timestamp,
) -> Result<usize, AppError> {
    let mut raw = RawStore::open(folder)?;
    let changed: Vec<(&String, &TestResult)> = rows
        .iter()
        .filter(|(id, r)| earlier.get(*id) != Some(r))
        .collect();
    let mut noted = Vec::new();
    // After every version it changes, whatever the clocks say.
    let mut at = saved_at;
    for (id, _) in &changed {
        if let Some(before) = raw.latest(Source::Entered, kind::RESULT, id)? {
            let after = before
                .at
                .checked_add(jiff::SignedDuration::from_millis(1))
                .unwrap_or(before.at);
            at = at.max(after);
        }
    }
    let batch = raw.batch()?;
    for (id, result) in &changed {
        let fetch = Fetch {
            source: Source::Entered,
            kind: kind::RESULT,
            item: id,
            at,
        };
        let content = Content::Json(kept(result).map_err(|err| AppError::internal(err.0))?);
        let outcome = match batch.record(fetch, &content)? {
            Recorded::New => "new",
            Recorded::Repeat => "repeat",
            Recorded::Already => "unchanged",
            Recorded::Forgotten => {
                return Err(AppError::invalid(format!(
                    "result {id} was forgotten on purpose and is not kept again"
                )));
            }
        };
        noted.push((*id, enter::by_name(result.by), outcome));
    }
    batch.commit()?;
    let records = RecordStore::open(folder)?;
    for (id, by, outcome) in &noted {
        records.audit(&Audit {
            received_at: Timestamp::now(),
            command,
            kind: kind::RESULT,
            item: id,
            version_at: at,
            by,
            outcome,
        })?;
    }
    drop(records);
    rebuild::rebuild(folder, &raw)?;
    Ok(changed.len())
}

/// How a result compares with its page (ADR-0011 §3).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Checked {
    OnPage,
    NotOnPage(Vec<&'static str>),
    Scan,
    NoText,
    /// Typed in, or its document was forgotten.
    NoDocument,
}

impl Checked {
    const fn name(&self) -> &'static str {
        match self {
            Self::OnPage => "on_page",
            Self::NotOnPage(_) => "not_on_page",
            Self::Scan => "scan",
            Self::NoText => "no_text",
            Self::NoDocument => "no_document",
        }
    }
}

fn checked(
    folder: &DataFolder,
    rows: &BTreeMap<String, TestResult>,
) -> Result<BTreeMap<String, Checked>, AppError> {
    let mut pages = BTreeMap::new();
    for document in rows.values().filter_map(|r| r.document.as_ref()) {
        if !pages.contains_key(document) {
            let (reader, _) = library::open(folder)?;
            let there = reader.documents()?.iter().any(|d| d.id == *document);
            let shown = reader.shown(document)?;
            pages.insert(document.clone(), there.then_some(shown));
        }
    }
    Ok(rows
        .iter()
        .map(|(id, result)| {
            let shown = result.document.as_ref().and_then(|d| pages.get(d));
            let checked = match shown {
                None | Some(None) => Checked::NoDocument,
                Some(Some(shown)) => {
                    let at = result.page.unwrap_or(0).checked_sub(1);
                    match at.and_then(|at| shown.parts.get(at as usize)) {
                        Some(part) if part.how == "recognised" => Checked::Scan,
                        Some(part) if part.how == "embedded" => {
                            let missing = compare(result, &part.text);
                            if missing.is_empty() {
                                Checked::OnPage
                            } else {
                                Checked::NotOnPage(missing)
                            }
                        }
                        _ => Checked::NoText,
                    }
                }
            };
            (id.clone(), checked)
        })
        .collect())
}

fn about(id: &str, result: &TestResult, checked: Option<&Checked>) -> Value {
    let mut value = json!({
        "id": id,
        "date": result.date,
        "test": result.test,
        "value": result.value,
    });
    for (field, given) in [
        ("unit", &result.unit),
        ("range", &result.range),
        ("flag", &result.flag),
    ] {
        if let Some(given) = given {
            value[field] = given.as_str().into();
        }
    }
    if let (Some(document), Some(page)) = (&result.document, result.page) {
        value["document"] = short(document).into();
        value["page"] = page.into();
    }
    if let Some(checked) = checked {
        value["check"] = checked.name().into();
        if let Checked::NotOnPage(missing) = checked {
            value["not_found"] = json!(missing);
        }
    }
    value
}

fn list(
    folder: &DataFolder,
    standing: Standing,
    document: Option<&str>,
    limit: Option<u32>,
) -> Result<Value, AppError> {
    let mut rows = all(&existing(folder)?)?;
    if let Some(start) = document {
        let id = personal(folder, start)?;
        rows.retain(|_, r| r.document.as_deref() == Some(id.as_str()));
    }
    let waiting = rows
        .values()
        .filter(|r| r.standing == Standing::Proposed)
        .count();
    rows.retain(|_, r| r.standing == standing);
    // Only a proposal is still to be compared.
    let checks = if standing == Standing::Proposed {
        checked(folder, &rows)?
    } else {
        BTreeMap::new()
    };
    let mut sorted: Vec<(&String, &TestResult)> = rows.iter().collect();
    sorted.sort_by_key(|(_, r)| {
        (
            std::cmp::Reverse(dated(&r.date)),
            r.document.clone(),
            r.page,
            r.test.to_lowercase(),
        )
    });
    let most = limit.map_or(RESULTS, |n| n as usize);
    let shown: Vec<Value> = sorted
        .iter()
        .take(most)
        .map(|(id, r)| about(id, r, checks.get(*id)))
        .collect();
    let mut value = json!({
        "standing": standing.name(),
        "found": rows.len(),
        "shown": shown.len(),
        "results": shown,
    });
    if standing != Standing::Proposed {
        value["waiting_for_a_decision"] = waiting.into();
    }
    Ok(value)
}

/// For sorting: an unknown date comes last.
fn dated(date: &str) -> &str {
    if date == "unknown" { "" } else { date }
}

fn athlete(who: &Who) -> Result<(), AppError> {
    if who.by == By::Athlete {
        Ok(())
    } else {
        Err(AppError::invalid(
            "only the athlete decides on a result: show it to them first",
        ))
    }
}

fn decide(folder: &DataFolder, which: &Which, standing: Standing) -> Result<Value, AppError> {
    athlete(&which.who)?;
    let earlier = all(&existing(folder)?)?;
    let mut left = Vec::new();
    let mut rows: BTreeMap<String, TestResult> = BTreeMap::new();
    if let Some(start) = &which.document {
        let id = personal(folder, start)?;
        rows = earlier
            .iter()
            .filter(|(_, r)| {
                r.standing == Standing::Proposed && r.document.as_deref() == Some(id.as_str())
            })
            .map(|(id, r)| (id.clone(), r.clone()))
            .collect();
        if rows.is_empty() {
            return Err(AppError::invalid("nothing is proposed from this document"));
        }
        if standing == Standing::Accepted {
            for (id, check) in checked(folder, &rows)? {
                if check != Checked::OnPage
                    && let Some(row) = rows.remove(&id)
                {
                    left.push(about(&id, &row, Some(&check)));
                }
            }
        }
    }
    for id in &which.ids {
        let row = earlier
            .get(id)
            .ok_or_else(|| AppError::invalid(format!("there is no result {id}")))?;
        rows.insert(id.clone(), row.clone());
    }
    for row in rows.values_mut() {
        row.standing = standing;
        row.by = By::Athlete;
    }
    let command = match standing {
        Standing::Accepted => "result accept",
        _ => "result reject",
    };
    let changed = if rows.is_empty() {
        0
    } else {
        save(folder, command, &rows, &earlier, Timestamp::now())?
    };
    let mut value = json!({ standing.name(): changed, "unchanged": rows.len() - changed });
    if !left.is_empty() {
        value["not_accepted"] = json!(left);
        value["message"] =
            "compare these with their page, then accept, correct or reject each by its id".into();
    }
    Ok(value)
}

fn correct_one(folder: &DataFolder, correct: Correct) -> Result<Value, AppError> {
    athlete(&correct.who)?;
    let earlier = all(&existing(folder)?)?;
    let mut row = earlier
        .get(&correct.id)
        .ok_or_else(|| AppError::invalid(format!("there is no result {}", correct.id)))?
        .clone();
    let or_none = |text: String| (!text.trim().is_empty()).then_some(text);
    if let Some(test) = correct.test {
        row.test = test;
    }
    if let Some(value) = correct.value {
        row.value = value;
    }
    if let Some(unit) = correct.unit {
        row.unit = or_none(unit);
    }
    if let Some(range) = correct.range {
        row.range = or_none(range);
    }
    if let Some(flag) = correct.flag {
        row.flag = or_none(flag);
    }
    if let Some(date) = correct.date {
        row.date = date;
    }
    row.standing = Standing::Accepted;
    row.by = By::Athlete;
    let problems = check::result(&row);
    if !problems.is_empty() {
        return Err(AppError::refused("the result was not changed", problems));
    }
    let rows = BTreeMap::from([(correct.id.clone(), row)]);
    let changed = save(folder, "result correct", &rows, &earlier, Timestamp::now())?;
    let checks = checked(folder, &rows)?;
    let mut value = about(&correct.id, &rows[&correct.id], checks.get(&correct.id));
    value["changed"] = (changed == 1).into();
    Ok(value)
}

fn history(folder: &DataFolder, test: &str) -> Result<Value, AppError> {
    let name = followed_as(test);
    let mut rows = all(&existing(folder)?)?;
    rows.retain(|_, r| followed_as(&r.test) == name);
    let waiting = rows
        .values()
        .filter(|r| r.standing == Standing::Proposed)
        .count();
    rows.retain(|_, r| r.standing == Standing::Accepted);
    let mut sorted: Vec<(&String, &TestResult)> = rows.iter().collect();
    sorted.sort_by_key(|(id, r)| (std::cmp::Reverse(dated(&r.date)), *id));
    let unit = sorted.first().and_then(|(_, r)| r.unit.clone());
    let results: Vec<Value> = sorted
        .iter()
        .map(|(id, r)| {
            let mut value = about(id, r, None);
            if r.unit != unit {
                value["in_newest_unit"] = number(&r.value)
                    .and_then(|n| convert(&r.test, n.number, r.unit.as_deref(), unit.as_deref()))
                    .map_or(Value::Null, |n| {
                        // Three digits: no more than what was printed says.
                        #[allow(clippy::cast_possible_truncation)]
                        let whole = n.abs().max(1e-9).log10().floor() as i32;
                        let places = usize::try_from(2 - whole).unwrap_or(0);
                        crate::list::rounded(n, places)
                    });
            }
            value
        })
        .collect();
    Ok(json!({
        "test": name,
        "found": results.len(),
        "newest_unit": unit,
        "waiting_for_a_decision": waiting,
        "results": results,
    }))
}
