//! How each weighted exercise is going: its last session, and the next
//! weight the default rule suggests (docs/next-weight.md).

use std::collections::BTreeMap;

use fitcoach_api::{PlannedSession, Side, Unit};
use fitcoach_core::next::{self, Asked, DoneSet, Last, Next, Step};
use fitcoach_store::{DataFolder, RawStore, SetRow, StrengthRow};
use jiff::civil::Date;
use serde_json::{Value, json};

use crate::fail::AppError;
use crate::{enter, list, phone, strength};

/// The last session of an exercise, and what comes next.
pub(crate) struct Progress {
    pub(crate) date: Date,
    pub(crate) lines: Vec<String>,
    /// None when the rule is not for this exercise.
    pub(crate) next: Option<Next>,
}

/// Every weighted exercise still offered, for whoever writes the plan.
pub(crate) fn list(folder: &DataFolder, today: Date) -> Result<Value, AppError> {
    let (reader, up_to_date) = list::open(folder)?;
    let raw = RawStore::open_existing(folder)?
        .ok_or_else(|| AppError::invalid("nothing has been entered or synced yet"))?;
    let unit = enter::weight_unit(&raw)?;
    let rows = reader.strength(phone::looked_at())?.rows;
    let found = all(&raw, &rows, unit, today)?;
    let catalog = phone::catalog(&raw)?;
    let exercises: Vec<Value> = catalog
        .iter()
        .filter(|(_, e)| !e.retired)
        .filter_map(|(id, exercise)| {
            let done = found.get(id)?;
            let next = done.next.as_ref()?;
            Some(json!({
                "exercise": id,
                "name": exercise.name,
                "last": done.date,
                "sets": done.lines,
                "next": step(next.step),
                "weight": next.weight,
                "why": next.why,
            }))
        })
        .collect();
    Ok(json!({
        "up_to_date": up_to_date,
        "date": today,
        "weight_unit": unit.name(),
        "rule": next::SOURCE,
        "exercises": exercises,
    }))
}

/// The last session of each exercise up to `today`, from sessions listed
/// newest first. Physio sessions are left out: their dose is not a weight
/// to raise.
pub(crate) fn all(
    raw: &RawStore,
    rows: &[StrengthRow],
    unit: Unit,
    today: Date,
) -> Result<BTreeMap<String, Progress>, AppError> {
    let plans: BTreeMap<String, PlannedSession> = phone::plans(raw)?.into_iter().collect();
    let catalog = phone::catalog(raw)?;
    let mut found = BTreeMap::new();
    for (id, exercise) in catalog {
        let last = rows.iter().filter(|r| r.kind != "physio").find_map(|row| {
            let date: Date = row.local_date.parse().ok()?;
            let sets = working(row, &id);
            (date <= today && !sets.is_empty()).then_some((row, date, sets))
        });
        let Some((row, date, sets)) = last else {
            continue;
        };
        let done: Vec<DoneSet> = sets.iter().map(|s| done_set(s, unit)).collect();
        let last = Last {
            date,
            sets: &done,
            asked: row
                .planned_id
                .as_ref()
                .and_then(|plan| plans.get(plan))
                .and_then(|plan| asked(plan, &id)),
        };
        let progress = Progress {
            date,
            lines: sets.iter().map(|s| strength::line(s, unit)).collect(),
            next: next::next(&exercise, &last, today, unit),
        };
        found.insert(id, progress);
    }
    Ok(found)
}

/// The heaviest working weight of each session of an exercise, oldest
/// first.
pub(crate) fn tops(rows: &[StrengthRow], id: &str, unit: Unit) -> Vec<(Date, f64)> {
    rows.iter()
        .rev()
        .filter_map(|row| {
            let sets: Vec<DoneSet> = working(row, id)
                .into_iter()
                .map(|s| done_set(s, unit))
                .collect();
            Some((row.local_date.parse().ok()?, next::top_weight(&sets)?))
        })
        .collect()
}

/// The suggestion in one line, for the phone and the pages.
pub(crate) fn sentence(next: &Next, unit: Unit) -> String {
    let weight = next.weight.map(strength::number).unwrap_or_default();
    let unit = unit.name();
    match next.step {
        Step::Raise => format!("Suggested: {weight} {unit}. Last time: {}.", next.why),
        Step::Stay => format!(
            "Suggested: stay at {weight} {unit}. Last time: {}.",
            next.why
        ),
        Step::Unknown => format!("No suggested weight: {}.", next.why),
    }
}

fn step(step: Step) -> &'static str {
    match step {
        Step::Raise => "raise",
        Step::Stay => "stay",
        Step::Unknown => "unknown",
    }
}

fn working<'a>(row: &'a StrengthRow, id: &str) -> Vec<&'a SetRow> {
    row.sets
        .iter()
        .filter(|s| s.exercise_id.as_deref() == Some(id))
        .filter(|s| matches!(s.kind.as_str(), "working" | "failure"))
        .collect()
}

fn done_set(set: &SetRow, unit: Unit) -> DoneSet {
    DoneSet {
        side: match set.side.as_deref() {
            Some("left") => Some(Side::Left),
            Some("right") => Some(Side::Right),
            _ => None,
        },
        weight: strength::shown_weight(set, unit),
        reps: set.reps,
        rir: if set.kind == "failure" {
            Some(0)
        } else {
            set.rir
        },
    }
}

/// What a plan asked of an exercise. Unknown when it is there more than
/// once with different reps, or without reps.
fn asked(plan: &PlannedSession, id: &str) -> Option<Asked> {
    let mut found: Option<Asked> = None;
    for planned in plan.exercises.iter().filter(|p| p.exercise == id) {
        let reps = planned.reps?;
        found = Some(match found {
            None => Asked {
                sets: planned.sets,
                reps,
            },
            Some(before) if before.reps == reps => Asked {
                sets: before.sets + planned.sets,
                reps,
            },
            Some(_) => return None,
        });
    }
    found
}
