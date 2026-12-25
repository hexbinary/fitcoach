//! Commands that enter data: validated, kept as a new version in the raw
//! store, audited, and followed by a rebuild (ADR-0004).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Read as _;
use std::path::Path;

use fitcoach_api::{
    By, Document, Exercise, Media, PlannedSession, Settings, StrengthLog, Threshold, Unit, kept,
    kind, read,
};
use fitcoach_core::check::{self, Known};
use fitcoach_store::{Audit, Content, DataFolder, Fetch, RawStore, RecordStore, Recorded, Source};
use fitcoach_text::Format;
use jiff::Timestamp;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use crate::fail::AppError;
use crate::{library, rebuild};

/// Whether the item may already exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Exists {
    /// It must not: adding.
    No,
    /// It must: changing.
    Yes,
    /// Either: a log or plan sent again is a correction.
    Either,
}

/// One version to enter.
#[derive(Debug)]
pub(crate) struct Entry<'a> {
    /// The command, for the audit log.
    pub(crate) command: &'a str,
    /// The raw store's kind.
    pub(crate) kind: &'static str,
    /// The item; made from the content when `None`.
    pub(crate) id: Option<String>,
    /// The value as sent.
    pub(crate) value: Value,
    /// When the version was saved where it was made.
    pub(crate) saved_at: Timestamp,
    /// Whether the item may exist already.
    pub(crate) exists: Exists,
    /// Whether to check it against the catalog: not for a withdrawal, which
    /// takes back what was already accepted.
    pub(crate) check: bool,
}

/// Reads JSON from a file, or from stdin for `-`.
pub(crate) fn json_from(path: &Path) -> Result<Value, AppError> {
    let mut text = String::new();
    if path == Path::new("-") {
        std::io::stdin()
            .read_to_string(&mut text)
            .map_err(|err| AppError::invalid(format!("reading stdin: {err}")))?;
    } else {
        text = std::fs::read_to_string(path)
            .map_err(|err| AppError::invalid(format!("{}: {err}", path.display())))?;
    }
    serde_json::from_str(&text).map_err(|err| AppError::invalid(format!("not JSON: {err}")))
}

/// Checks and keeps one version. The result names what happened.
pub(crate) fn enter(folder: &DataFolder, entry: Entry<'_>) -> Result<Value, AppError> {
    let (kept_value, by) = parse(entry.kind, &entry.value)?;
    let id = match entry.id {
        Some(id) => id,
        None => made_id(entry.kind, &kept_value),
    };
    let id_problems = check::id(&id);
    if !id_problems.is_empty() {
        return Err(AppError::refused("the id is not valid", id_problems));
    }
    let mut raw = RawStore::open(folder)?;
    let state = State::read(&raw)?;
    let previous = raw.latest(Source::Entered, entry.kind, &id)?;
    match (entry.exists, previous.is_some()) {
        (Exists::No, true) => {
            return Err(AppError::invalid(format!(
                "{} {id} already exists",
                entry.kind
            )));
        }
        (Exists::Yes, false) => {
            return Err(AppError::invalid(format!(
                "there is no {} {id}",
                entry.kind
            )));
        }
        _ => {}
    }
    if entry.check {
        let mut problems = check::who(entry.kind, by);
        problems.extend(state.check(entry.kind, &id, &entry.value, entry.saved_at)?);
        if !problems.is_empty() {
            return Err(AppError::refused(
                format!("the {} was not kept", entry.kind.replace('_', " ")),
                problems,
            ));
        }
    }
    let content = Content::Json(kept_value);
    // A version saved before the newest one is kept as history, and the
    // answer says it changed nothing.
    let current = previous
        .as_ref()
        .is_none_or(|p| p.at <= entry.saved_at || p.content == content);
    let outcome = if previous.is_some_and(|p| p.content == content) {
        "unchanged"
    } else {
        let fetch = Fetch {
            source: Source::Entered,
            kind: entry.kind,
            item: &id,
            at: entry.saved_at,
        };
        match raw.record(fetch, &content)? {
            Recorded::New => "new",
            Recorded::Repeat => "repeat",
            Recorded::Already => "unchanged",
            Recorded::Forgotten => {
                return Err(AppError::invalid(format!(
                    "{} {id} was forgotten on purpose and is not kept again",
                    entry.kind
                )));
            }
        }
    };
    let records = RecordStore::open(folder)?;
    records.audit(&Audit {
        received_at: Timestamp::now(),
        command: entry.command,
        kind: entry.kind,
        item: &id,
        version_at: entry.saved_at,
        by: by_name(by),
        outcome,
    })?;
    drop(records);
    let (rebuilt, _) = rebuild::rebuild(folder, &raw)?;
    let suggested = suggestions(&raw, entry.kind, &entry.value)?;
    let mut answer = json!({
        "kind": entry.kind,
        "id": id,
        "outcome": outcome,
        "current": current,
        "version_at": entry.saved_at.to_string(),
        "records": {
            "activities": rebuilt["activities"],
            "strength_sessions": rebuilt["strength_sessions"],
            "issues": rebuilt["issues"],
        },
    });
    if !suggested.is_empty() {
        answer["garmin_suggestions"] = json!(suggested);
    }
    Ok(answer)
}

/// For an exercise without a Garmin id: the closest names in Garmin's
/// exercise list, if a sync has read it.
fn suggestions(raw: &RawStore, item_kind: &str, value: &Value) -> Result<Vec<Value>, AppError> {
    if item_kind != kind::EXERCISE || value["ids"].get("garmin").is_some() {
        return Ok(Vec::new());
    }
    let Some(name) = value["name"].as_str() else {
        return Ok(Vec::new());
    };
    let Some(latest) = raw.latest(Source::Garmin, "exercise_catalog", "garmin")? else {
        return Ok(Vec::new());
    };
    let Content::Json(catalog) = latest.content else {
        return Ok(Vec::new());
    };
    Ok(fitcoach_core::garmin_suggestions(name, &catalog, 5)
        .into_iter()
        .map(|(id, shown)| json!({ "garmin": id, "name": shown }))
        .collect())
}

/// The latest version of an item, changed by `change`, entered again
/// without the catalog checks.
pub(crate) fn amend(
    folder: &DataFolder,
    command: &str,
    item_kind: &'static str,
    id: &str,
    saved_at: Timestamp,
    change: impl FnOnce(&mut Value),
) -> Result<Value, AppError> {
    let raw = RawStore::open_existing(folder)?
        .ok_or_else(|| AppError::invalid(format!("there is no {item_kind} {id}")))?;
    let Some(previous) = raw.latest(Source::Entered, item_kind, id)? else {
        return Err(AppError::invalid(format!("there is no {item_kind} {id}")));
    };
    let Content::Json(mut value) = previous.content else {
        return Err(AppError::internal(format!("{item_kind} {id} is not JSON")));
    };
    drop(raw);
    // Always after the version it changes, whatever the clocks say.
    let after = previous
        .at
        .checked_add(jiff::SignedDuration::from_millis(1))
        .unwrap_or(previous.at);
    let saved_at = saved_at.max(after);
    change(&mut value);
    enter(
        folder,
        Entry {
            command,
            kind: item_kind,
            id: Some(id.to_owned()),
            value,
            saved_at,
            exists: Exists::Yes,
            check: false,
        },
    )
}

/// The value as it is kept, and who entered it.
fn parse(item_kind: &str, value: &Value) -> Result<(Value, By), AppError> {
    fn as_kept<T: serde::de::DeserializeOwned + serde::Serialize>(
        value: &Value,
        by: impl Fn(&T) -> By,
    ) -> Result<(Value, By), AppError> {
        let parsed: T = read(value).map_err(|err| AppError::refused("not kept", vec![err.0]))?;
        let who = by(&parsed);
        Ok((kept(&parsed).map_err(|err| AppError::internal(err.0))?, who))
    }
    match item_kind {
        kind::EXERCISE => as_kept::<Exercise>(value, |v| v.by),
        kind::PLANNED_SESSION => as_kept::<PlannedSession>(value, |v| v.by),
        kind::STRENGTH_LOG => as_kept::<StrengthLog>(value, |v| v.by),
        kind::MEDIA => as_kept::<Media>(value, |v| v.by),
        kind::DOCUMENT => as_kept::<Document>(value, |v| v.by),
        kind::THRESHOLD => as_kept::<Threshold>(value, |v| v.by),
        kind::SETTINGS => as_kept::<Settings>(value, |v| v.by),
        other => Err(AppError::internal(format!("unknown kind {other}"))),
    }
}

/// An id made from the content, so sending the same thing again names the
/// same item: a prefix, a time, and part of the checksum.
fn made_id(item_kind: &str, value: &Value) -> String {
    let (prefix, when) = match item_kind {
        kind::STRENGTH_LOG => {
            let first = value["exercises"]
                .as_array()
                .and_then(|e| e.first())
                .and_then(|e| e["sets"].as_array())
                .and_then(|s| s.first())
                .and_then(|s| s["at"].as_str())
                .and_then(|at| at.parse::<Timestamp>().ok());
            let when =
                first.map_or_else(String::new, |at| at.strftime("%Y%m%dT%H%M%S").to_string());
            ("log", when)
        }
        kind::PLANNED_SESSION => (
            "plan",
            value["date"].as_str().unwrap_or_default().replace('-', ""),
        ),
        _ => ("item", String::new()),
    };
    let digest = Sha256::digest(value.to_string().as_bytes());
    let short = digest.iter().take(4).fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    });
    if when.is_empty() {
        format!("{prefix}-{short}")
    } else {
        format!("{prefix}-{when}-{short}")
    }
}

pub(crate) const fn by_name(by: By) -> &'static str {
    match by {
        By::Athlete => "athlete",
        By::Claude => "claude",
    }
}

/// What is entered so far, for the checks.
struct State {
    exercises: BTreeMap<String, Exercise>,
    planned: BTreeSet<String>,
    media: BTreeSet<String>,
    /// Every document, and which ones it takes over from.
    documents: BTreeMap<String, Vec<String>>,
}

impl State {
    fn read(raw: &RawStore) -> Result<Self, AppError> {
        let mut exercises = BTreeMap::new();
        for (id, content) in raw.latest_all(Source::Entered, kind::EXERCISE)? {
            if let Content::Json(value) = content
                && let Ok(exercise) = read::<Exercise>(&value)
            {
                exercises.insert(id, exercise);
            }
        }
        let planned = raw
            .items(Source::Entered, kind::PLANNED_SESSION)?
            .into_iter()
            .collect();
        let media = raw
            .items(Source::Entered, kind::MEDIA)?
            .into_iter()
            .collect();
        let documents = library::documents(raw)?
            .into_iter()
            .map(|(id, document)| (id, document.replaces))
            .collect();
        Ok(Self {
            exercises,
            planned,
            media,
            documents,
        })
    }

    fn check(
        &self,
        item_kind: &str,
        id: &str,
        value: &Value,
        saved_at: Timestamp,
    ) -> Result<Vec<String>, AppError> {
        let known = Known {
            exercises: &self.exercises,
            planned: &self.planned,
            media: &self.media,
            saved_at,
        };
        let unreadable = |err: fitcoach_api::Unreadable| AppError::refused("not kept", vec![err.0]);
        Ok(match item_kind {
            kind::EXERCISE => check::exercise(&read(value).map_err(unreadable)?, &known),
            kind::PLANNED_SESSION => check::planned(&read(value).map_err(unreadable)?, &known),
            kind::STRENGTH_LOG => check::log(&read(value).map_err(unreadable)?, &known),
            kind::MEDIA => check::media(&read(value).map_err(unreadable)?),
            kind::DOCUMENT => check::document(
                &read(value).map_err(unreadable)?,
                id,
                &self.documents,
                &Format::EXTENSIONS,
            ),
            kind::THRESHOLD => check::threshold(&read(value).map_err(unreadable)?),
            kind::SETTINGS => check::settings(&read(value).map_err(unreadable)?),
            _ => Vec::new(),
        })
    }
}

/// The unit weights are shown in: kilograms until the athlete sets one.
pub(crate) fn weight_unit(raw: &RawStore) -> Result<Unit, AppError> {
    let Some(latest) = raw.latest(Source::Entered, kind::SETTINGS, fitcoach_api::SETTINGS_ITEM)?
    else {
        return Ok(Unit::Kg);
    };
    let Content::Json(value) = latest.content else {
        return Ok(Unit::Kg);
    };
    Ok(read::<Settings>(&value)
        .ok()
        .and_then(|s| s.weight_unit)
        .unwrap_or(Unit::Kg))
}
