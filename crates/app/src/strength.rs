//! Short answers about strength and physio, small enough for a
//! conversation.

use fitcoach_api::Unit;
use fitcoach_store::{DataFolder, RawStore, SetRow, StrengthRow};
use serde_json::{Value, json};

use crate::enter;
use crate::fail::AppError;
use crate::list::{self, Asked};

/// Unless the person says how many: a few weeks of sessions.
const SESSIONS: u32 = 10;

/// Recent sessions, newest first, each set in one short line.
pub(crate) fn sessions(folder: &DataFolder, asked: &Asked) -> Result<Value, AppError> {
    let range = asked.range(SESSIONS)?;
    let (reader, up_to_date) = list::open(folder)?;
    let unit = match RawStore::open_existing(folder)? {
        Some(raw) => enter::weight_unit(&raw)?,
        None => Unit::Kg,
    };
    let listed = reader.strength(range)?;
    Ok(json!({
        "up_to_date": up_to_date,
        "weight_unit": unit.name(),
        "found": listed.found,
        "shown": listed.rows.len(),
        "sessions": listed.rows.iter().map(|row| session(row, unit)).collect::<Vec<_>>(),
    }))
}

/// The catalog, by id.
pub(crate) fn exercises(folder: &DataFolder, retired: bool) -> Result<Value, AppError> {
    let (reader, up_to_date) = list::open(folder)?;
    let rows = reader.exercises(retired)?;
    let exercises: Vec<Value> = rows
        .iter()
        .map(|e| {
            let mut value = json!({
                "id": e.id, "name": e.name, "mode": e.mode, "load": e.load,
                "unilateral": e.unilateral,
            });
            if let Some(garmin) = &e.garmin {
                value["garmin"] = garmin.clone().into();
            }
            if e.retired {
                value["retired"] = true.into();
            }
            value
        })
        .collect();
    Ok(json!({ "up_to_date": up_to_date, "exercises": exercises }))
}

fn session(row: &StrengthRow, unit: Unit) -> Value {
    let mut value = json!({
        "id": row.id,
        "date": row.local_date,
        "start_local": row.start_local,
        "kind": row.kind,
        "source": row.source,
        "activity": row.activity_id,
        "joined": row.joined,
        "sets": row.sets.len(),
        "exercises": exercises_of(&row.sets, unit),
    });
    if let Some(id) = &row.planned_id {
        value["planned"] = json!({ "id": id, "name": row.planned_name });
    }
    if let Some(notes) = &row.notes {
        value["notes"] = notes.clone().into();
    }
    if row.media > 0 {
        value["media"] = row.media.into();
    }
    if !row.issues.is_empty() {
        value["issues"] = json!(row.issues);
    }
    value
}

/// The sets of one exercise in a row, as done.
pub(crate) struct Group<'a> {
    /// The catalog id, or the watch's name when there is none.
    pub(crate) key: Option<&'a str>,
    /// The catalog name, when there is one.
    pub(crate) name: Option<&'a str>,
    /// Each set in one short line.
    pub(crate) lines: Vec<String>,
}

/// Sets grouped by exercise, in the order they were done.
pub(crate) fn groups(sets: &[SetRow], unit: Unit) -> Vec<Group<'_>> {
    let mut groups: Vec<Group<'_>> = Vec::new();
    for set in sets {
        let key = set.exercise_id.as_deref().or(set.watch_exercise.as_deref());
        match groups.last_mut() {
            Some(last) if last.key == key => last.lines.push(line(set, unit)),
            _ => groups.push(Group {
                key,
                name: set.exercise_name.as_deref(),
                lines: vec![line(set, unit)],
            }),
        }
    }
    groups
}

fn exercises_of(sets: &[SetRow], unit: Unit) -> Vec<Value> {
    groups(sets, unit)
        .into_iter()
        .map(|g| json!({ "exercise": g.key, "name": g.name, "sets": g.lines }))
        .collect()
}

/// The weight in the athlete's unit: as entered when the units match,
/// otherwise converted and rounded to a tenth.
pub(crate) fn shown_weight(set: &SetRow, unit: Unit) -> Option<f64> {
    if set.unit.as_deref() == Some(unit.name()) {
        set.weight
    } else {
        set.weight_kg
            .map(|kg| (kg / unit.kg() * 10.0).round() / 10.0)
    }
}

/// One set, such as `40 lb × 10 @2` or `R 20 s`.
pub(crate) fn line(set: &SetRow, unit: Unit) -> String {
    let mut parts = Vec::new();
    match set.side.as_deref() {
        Some("left") => parts.push("L".to_owned()),
        Some("right") => parts.push("R".to_owned()),
        _ => {}
    }
    let weight = shown_weight(set, unit);
    if let Some(weight) = weight {
        parts.push(format!("{} {}", number(weight), unit.name()));
    }
    match (set.reps, weight.is_some()) {
        (Some(reps), true) => parts.push(format!("× {reps}")),
        (Some(reps), false) => parts.push(format!("{reps} reps")),
        (None, _) => {}
    }
    if let Some(hold) = set.hold_s {
        parts.push(format!("{hold} s"));
    }
    if parts.iter().all(|p| p == "L" || p == "R") {
        parts.push("?".to_owned());
    }
    if let Some(rir) = set.rir {
        parts.push(format!("@{rir}"));
    }
    if let Some(fatigue) = &set.fatigue {
        parts.push(format!("({})", fatigue.replace('_', " ")));
    }
    if set.kind != "working" {
        parts.push(set.kind.clone());
    }
    parts.join(" ")
}

/// Whole numbers without `.0`.
pub(crate) fn number(value: f64) -> String {
    let text = format!("{value:.1}");
    text.strip_suffix(".0").map_or(text.clone(), str::to_owned)
}
