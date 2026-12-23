//! What the phone asks for: today's plans, the catalog with each
//! exercise's last sessions, and recent plans to start again from.

use std::collections::BTreeMap;

use fitcoach_api::{Exercise, Media, PlannedSession, Unit, kind, read};
use fitcoach_store::{Content, DataFolder, Range, RawStore, SetRow, Source, StrengthRow};
use jiff::civil::Date;
use serde_json::{Value, json};

use crate::enter;
use crate::fail::AppError;
use crate::list;
use crate::progress;
use crate::strength;

/// Sessions looked through for each exercise's history.
const LOOKED_AT: u32 = 100;
/// Sessions of history shown per exercise.
const HISTORY: usize = 2;
/// Recent plans offered to start again from.
const RECENT: usize = 12;

/// The sessions history is taken from.
pub(crate) const fn looked_at() -> Range {
    Range {
        since: None,
        until: None,
        limit: LOOKED_AT,
    }
}

/// Everything the logging screen needs for a day, in one answer, so the
/// phone can keep it and log with no signal.
pub(crate) fn today(folder: &DataFolder, date: Date) -> Result<Value, AppError> {
    let Some(raw) = RawStore::open_existing(folder)? else {
        return Ok(json!({
            "date": date, "weight_unit": Unit::Kg.name(), "up_to_date": true,
            "planned": [], "recent": [], "exercises": {},
        }));
    };
    let unit = enter::weight_unit(&raw)?;
    let plans = plans(&raw)?;
    let mut planned = Vec::new();
    let mut recent: Vec<&(String, PlannedSession)> = Vec::new();
    // Newest first, by day and then id.
    let mut ordered: Vec<&(String, PlannedSession)> =
        plans.iter().filter(|(_, p)| !p.withdrawn).collect();
    ordered.sort_by(|a, b| (b.1.date, &b.0).cmp(&(a.1.date, &a.0)));
    for entry in ordered {
        if entry.1.date == date {
            planned.push(entry);
        } else if entry.1.date < date
            && recent.len() < RECENT
            && !recent.iter().any(|r| r.1.name == entry.1.name)
        {
            recent.push(entry);
        }
    }
    let (rows, up_to_date) = sessions(folder)?;
    let history = history(&rows, unit);
    let progress = progress::all(&raw, &rows, unit, date)?;
    let mut exercises = serde_json::Map::new();
    let mut next = serde_json::Map::new();
    for (id, exercise) in catalog(&raw)? {
        if exercise.retired {
            continue;
        }
        let mut value =
            serde_json::to_value(&exercise).map_err(|err| AppError::internal(err.to_string()))?;
        value["history"] = history.get(&id).cloned().unwrap_or_else(|| json!([]));
        if let Some(suggested) = progress.get(&id).and_then(|p| p.next.as_ref()) {
            next.insert(id.clone(), progress::sentence(suggested, unit).into());
        }
        value["pictures"] = json!(files(&raw, &exercise)?);
        exercises.insert(id, value);
    }
    let with_id = |(id, plan): &&(String, PlannedSession)| {
        let mut value = serde_json::to_value(plan).unwrap_or(Value::Null);
        value["id"] = id.clone().into();
        value
    };
    Ok(json!({
        "date": date,
        "weight_unit": unit.name(),
        "up_to_date": up_to_date,
        "planned": planned.iter().map(with_id).collect::<Vec<_>>(),
        "recent": recent.iter().map(with_id).collect::<Vec<_>>(),
        "exercises": exercises,
        // Apart from the exercises: an app installed before this refuses
        // fields it does not know in them.
        "next": next,
    }))
}

/// The exercise's images and videos, as `<sha256>.<ext>`: the names the
/// server gives them by.
pub(crate) fn files(raw: &RawStore, exercise: &Exercise) -> Result<Vec<String>, AppError> {
    let mut names = Vec::new();
    for attached in &exercise.media {
        if let Some(found) = raw.latest(Source::Entered, kind::MEDIA, &attached.media)?
            && let Content::Json(value) = found.content
            && let Ok(media) = read::<Media>(&value)
        {
            names.push(format!("{}.{}", attached.media, media.ext));
        }
    }
    Ok(names)
}

/// Every planned session, by id, as last entered.
pub(crate) fn plans(raw: &RawStore) -> Result<Vec<(String, PlannedSession)>, AppError> {
    Ok(raw
        .latest_all(Source::Entered, kind::PLANNED_SESSION)?
        .into_iter()
        .filter_map(|(id, content)| match content {
            Content::Json(value) => read(&value).ok().map(|plan| (id, plan)),
            Content::Fit(_) => None,
        })
        .collect())
}

/// The catalog, by id, as last entered.
pub(crate) fn catalog(raw: &RawStore) -> Result<Vec<(String, Exercise)>, AppError> {
    Ok(raw
        .latest_all(Source::Entered, kind::EXERCISE)?
        .into_iter()
        .filter_map(|(id, content)| match content {
            Content::Json(value) => read(&value).ok().map(|exercise| (id, exercise)),
            Content::Fit(_) => None,
        })
        .collect())
}

/// Recent sessions, newest first, and whether the records are up to date.
/// None when there are no records yet, which is not up to date.
fn sessions(folder: &DataFolder) -> Result<(Vec<StrengthRow>, bool), AppError> {
    let Ok((reader, up_to_date)) = list::open(folder) else {
        return Ok((Vec::new(), false));
    };
    Ok((reader.strength(looked_at())?.rows, up_to_date))
}

/// The last sessions of each exercise, newest first: the day, each set in
/// one short line, and the sets as numbers to start from.
fn history(rows: &[StrengthRow], unit: Unit) -> BTreeMap<String, Value> {
    let mut found: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for row in rows {
        let mut by_exercise: BTreeMap<&str, Vec<&SetRow>> = BTreeMap::new();
        for set in &row.sets {
            if let Some(id) = set.exercise_id.as_deref() {
                by_exercise.entry(id).or_default().push(set);
            }
        }
        for (id, sets) in by_exercise {
            let sessions = found.entry(id.to_owned()).or_default();
            if sessions.len() >= HISTORY {
                continue;
            }
            sessions.push(json!({
                "date": row.local_date,
                "lines": sets.iter().map(|s| strength::line(s, unit)).collect::<Vec<_>>(),
                "sets": sets.iter().map(|s| numbers(s, unit)).collect::<Vec<_>>(),
            }));
        }
    }
    found.into_iter().map(|(id, s)| (id, json!(s))).collect()
}

/// A set as numbers, in the athlete's unit, for filling in the next one.
fn numbers(set: &SetRow, unit: Unit) -> Value {
    let mut value = json!({ "kind": set.kind });
    if let Some(side) = &set.side {
        value["side"] = side.clone().into();
    }
    if let Some(weight) = strength::shown_weight(set, unit) {
        value["weight"] = weight.into();
        value["unit"] = unit.name().into();
    }
    for (name, field) in [
        ("reps", set.reps.map(u64::from)),
        ("rir", set.rir.map(u64::from)),
        ("hold_s", set.hold_s.map(u64::from)),
    ] {
        if let Some(number) = field {
            value[name] = number.into();
        }
    }
    if let Some(fatigue) = &set.fatigue {
        value["fatigue"] = fatigue.clone().into();
    }
    value
}
