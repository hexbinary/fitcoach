//! The session being logged: filled in from the plan or the last time,
//! changed one tap at a time, and turned into a log at the end. Pure: no
//! files, no clock.

use std::collections::BTreeMap;

use fitcoach_api::{
    By, Exercise, FORMAT, Fatigue, Kind, Load, LoggedExercise, LoggedSet, MediaRef, Mode,
    PlannedExercise, PlannedSession, Role, SetKind, Side, StrengthLog, Unit,
};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// Rest between sets when the plan says nothing.
const REST_STRENGTH_S: u32 = 90;
const REST_PHYSIO_S: u32 = 30;

/// One set of the exercise's last session, as the server gives it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Before {
    #[serde(default)]
    pub(crate) kind: Option<String>,
    #[serde(default)]
    pub(crate) side: Option<Side>,
    #[serde(default)]
    pub(crate) weight: Option<f64>,
    #[serde(default)]
    pub(crate) reps: Option<u32>,
    #[serde(default)]
    pub(crate) hold_s: Option<u32>,
}

/// A file attached to a set or an exercise, kept on the phone until sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Attached {
    pub(crate) hash: String,
    pub(crate) ext: String,
}

/// One set as it is being logged. `done_ms` is when it was confirmed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Set {
    pub(crate) side: Option<Side>,
    pub(crate) kind: SetKind,
    pub(crate) weight: Option<f64>,
    pub(crate) reps: Option<u32>,
    pub(crate) rir: Option<u8>,
    pub(crate) hold_s: Option<u32>,
    pub(crate) fatigue: Option<Fatigue>,
    pub(crate) done_ms: Option<i64>,
    #[serde(default)]
    pub(crate) media: Vec<Attached>,
}

/// One exercise of the session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Doing {
    pub(crate) exercise: String,
    pub(crate) note: Option<String>,
    pub(crate) rest_s: Option<u32>,
    #[serde(default)]
    pub(crate) media: Vec<Attached>,
    pub(crate) sets: Vec<Set>,
}

/// The session, saved after every change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Session {
    pub(crate) name: String,
    pub(crate) kind: Kind,
    pub(crate) planned: Option<String>,
    pub(crate) started_ms: i64,
    pub(crate) utc_offset_s: i32,
    pub(crate) unit: Unit,
    pub(crate) rest_s: Option<u32>,
    pub(crate) notes: Option<String>,
    pub(crate) exercises: Vec<Doing>,
}

/// What a change to a set sets it to: every field, as it should be after.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Values {
    pub(crate) weight: Option<f64>,
    pub(crate) reps: Option<u32>,
    pub(crate) rir: Option<u8>,
    pub(crate) hold_s: Option<u32>,
    pub(crate) fatigue: Option<Fatigue>,
    pub(crate) kind: SetKind,
}

/// Why a change was not made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NotDone(pub(crate) String);

impl Session {
    /// A session filled in from a plan: each planned set, with the plan's
    /// amounts, or the last session's weight where the plan gives none.
    pub(crate) fn from_plan(
        id: &str,
        plan: &PlannedSession,
        catalog: &BTreeMap<String, Exercise>,
        history: &BTreeMap<String, Vec<Before>>,
        unit: Unit,
        started_ms: i64,
        utc_offset_s: i32,
    ) -> Result<Self, NotDone> {
        let mut exercises = Vec::new();
        for planned in &plan.exercises {
            let exercise = catalog
                .get(&planned.exercise)
                .ok_or_else(|| NotDone(format!("{} is not in the catalog", planned.exercise)))?;
            let before = history
                .get(&planned.exercise)
                .map_or(&[][..], Vec::as_slice);
            exercises.push(Doing {
                exercise: planned.exercise.clone(),
                note: planned.note.clone(),
                rest_s: planned.rest_s,
                media: Vec::new(),
                sets: planned_sets(planned, exercise, before, unit),
            });
        }
        Ok(Self {
            name: plan.name.clone(),
            kind: plan.kind,
            planned: Some(id.to_owned()),
            started_ms,
            utc_offset_s,
            unit,
            rest_s: plan.rest_s,
            notes: None,
            exercises,
        })
    }

    /// A session with nothing in it yet.
    pub(crate) fn empty(
        name: &str,
        kind: Kind,
        unit: Unit,
        started_ms: i64,
        utc_offset_s: i32,
    ) -> Self {
        Self {
            name: name.to_owned(),
            kind,
            planned: None,
            started_ms,
            utc_offset_s,
            unit,
            rest_s: None,
            notes: None,
            exercises: Vec::new(),
        }
    }

    /// The id its log is kept under: made from when it started, so the
    /// same session always sends to the same log.
    pub(crate) fn log_id(&self) -> String {
        let started = Timestamp::from_millisecond(self.started_ms).unwrap_or(Timestamp::UNIX_EPOCH);
        format!(
            "log-{}-{:03}",
            started.strftime("%Y%m%dT%H%M%S"),
            self.started_ms.rem_euclid(1000)
        )
    }

    /// Adds an exercise at the end, filled in from its last session, or
    /// with one empty set (one per side).
    pub(crate) fn add_exercise(&mut self, id: &str, exercise: &Exercise, before: &[Before]) {
        let working: Vec<&Before> = before
            .iter()
            .filter(|b| b.kind.as_deref().is_none_or(|k| k == "working"))
            .collect();
        let sets = if working.is_empty() {
            sides(exercise).into_iter().map(blank).collect()
        } else {
            working
                .iter()
                .map(|b| Set {
                    weight: weighed(exercise, b.weight),
                    reps: b.reps,
                    hold_s: b.hold_s,
                    ..blank(b.side)
                })
                .collect()
        };
        self.exercises.push(Doing {
            exercise: id.to_owned(),
            note: None,
            rest_s: None,
            media: Vec::new(),
            sets,
        });
    }

    /// Changes a set. A new weight carries to the sets still to do on the
    /// same side.
    pub(crate) fn edit(&mut self, at: usize, set: usize, values: Values) -> Result<(), NotDone> {
        let doing = self.doing(at)?;
        let current = doing.sets.get_mut(set).ok_or_else(|| no_set(set))?;
        let weight_changed = current.weight != values.weight;
        let side = current.side;
        current.weight = values.weight;
        current.reps = values.reps;
        current.rir = values.rir;
        current.hold_s = values.hold_s;
        current.fatigue = values.fatigue;
        current.kind = values.kind;
        if weight_changed {
            for later in doing.sets.iter_mut().skip(set + 1) {
                if later.side == side && later.done_ms.is_none() {
                    later.weight = values.weight;
                }
            }
        }
        Ok(())
    }

    /// Marks a set done now, or not done again.
    pub(crate) fn confirm(
        &mut self,
        at: usize,
        set: usize,
        now_ms: Option<i64>,
    ) -> Result<(), NotDone> {
        let doing = self.doing(at)?;
        doing.sets.get_mut(set).ok_or_else(|| no_set(set))?.done_ms = now_ms;
        Ok(())
    }

    /// One more set like the last: one per side for exercises done one side
    /// at a time.
    pub(crate) fn add_set(&mut self, at: usize) -> Result<(), NotDone> {
        let doing = self.doing(at)?;
        let mut seen = Vec::new();
        let mut copies = Vec::new();
        for set in doing.sets.iter().rev() {
            if !seen.contains(&set.side) {
                seen.push(set.side);
                copies.push(Set {
                    done_ms: None,
                    rir: None,
                    fatigue: None,
                    media: Vec::new(),
                    ..set.clone()
                });
            }
        }
        copies.reverse();
        if copies.is_empty() {
            copies.push(blank(None));
        }
        doing.sets.extend(copies);
        Ok(())
    }

    /// Takes a set away. A done set stays: undo it first.
    pub(crate) fn remove_set(&mut self, at: usize, set: usize) -> Result<(), NotDone> {
        let doing = self.doing(at)?;
        let found = doing.sets.get(set).ok_or_else(|| no_set(set))?;
        if found.done_ms.is_some() {
            return Err(NotDone("the set is done: undo it first".to_owned()));
        }
        doing.sets.remove(set);
        Ok(())
    }

    /// Attaches a file to a set, or to the exercise when `set` is `None`.
    pub(crate) fn attach(
        &mut self,
        at: usize,
        set: Option<usize>,
        file: Attached,
    ) -> Result<(), NotDone> {
        let doing = self.doing(at)?;
        let list = match set {
            Some(set) => &mut doing.sets.get_mut(set).ok_or_else(|| no_set(set))?.media,
            None => &mut doing.media,
        };
        if !list.contains(&file) {
            list.push(file);
        }
        Ok(())
    }

    /// Seconds to rest after a set of this exercise.
    pub(crate) fn rest(&self, at: usize) -> u32 {
        let fallback = match self.kind {
            Kind::Strength => REST_STRENGTH_S,
            Kind::Physio => REST_PHYSIO_S,
        };
        self.exercises
            .get(at)
            .and_then(|d| d.rest_s)
            .or(self.rest_s)
            .unwrap_or(fallback)
    }

    /// Every file attached, once each.
    pub(crate) fn files(&self) -> Vec<Attached> {
        let mut files: Vec<Attached> = Vec::new();
        for doing in &self.exercises {
            if doing.sets.iter().all(|s| s.done_ms.is_none()) {
                continue;
            }
            let sets = doing.sets.iter().filter(|s| s.done_ms.is_some());
            for file in doing.media.iter().chain(sets.flat_map(|s| &s.media)) {
                if !files.contains(file) {
                    files.push(file.clone());
                }
            }
        }
        files
    }

    /// The log: only the sets marked done, each at the time it was done.
    pub(crate) fn to_log(&self, catalog: &BTreeMap<String, Exercise>) -> StrengthLog {
        let reference = |file: &Attached| MediaRef {
            media: file.hash.clone(),
            role: Role::FormCheck,
        };
        let exercises = self
            .exercises
            .iter()
            .filter_map(|doing| {
                let load = catalog.get(&doing.exercise).map(|e| e.load);
                let sets: Vec<LoggedSet> = doing
                    .sets
                    .iter()
                    .filter_map(|set| {
                        let done = set.done_ms?;
                        let weight = set.weight.filter(|_| load != Some(Load::None));
                        Some(LoggedSet {
                            at: Timestamp::from_millisecond(done).ok()?,
                            side: set.side,
                            kind: set.kind,
                            weight,
                            unit: weight.map(|_| self.unit),
                            reps: set.reps,
                            rir: set.rir,
                            hold_s: set.hold_s,
                            fatigue: set.fatigue,
                            media: set.media.iter().map(reference).collect(),
                        })
                    })
                    .collect();
                (!sets.is_empty()).then(|| LoggedExercise {
                    exercise: doing.exercise.clone(),
                    setup: None,
                    media: doing.media.iter().map(reference).collect(),
                    sets,
                })
            })
            .collect();
        StrengthLog {
            format: FORMAT,
            by: By::Athlete,
            kind: self.kind,
            utc_offset_s: self.utc_offset_s,
            planned: self.planned.clone(),
            recording: None,
            notes: self.notes.clone(),
            media: Vec::new(),
            exercises,
            withdrawn: false,
        }
    }

    /// Sets done, and sets in all.
    pub(crate) fn progress(&self) -> (u32, u32) {
        let sets = self.exercises.iter().flat_map(|d| &d.sets);
        let (mut done, mut all) = (0, 0);
        for set in sets {
            all += 1;
            if set.done_ms.is_some() {
                done += 1;
            }
        }
        (done, all)
    }

    fn doing(&mut self, at: usize) -> Result<&mut Doing, NotDone> {
        self.exercises
            .get_mut(at)
            .ok_or_else(|| NotDone(format!("there is no exercise {at}")))
    }
}

fn no_set(set: usize) -> NotDone {
    NotDone(format!("there is no set {set}"))
}

fn blank(side: Option<Side>) -> Set {
    Set {
        side,
        kind: SetKind::Working,
        weight: None,
        reps: None,
        rir: None,
        hold_s: None,
        fatigue: None,
        done_ms: None,
        media: Vec::new(),
    }
}

/// The sides in the order they are done: the exercise's starting side
/// first, right unless it says.
fn sides(exercise: &Exercise) -> Vec<Option<Side>> {
    if !exercise.unilateral {
        return vec![None];
    }
    match exercise.start_side {
        Some(Side::Left) => vec![Some(Side::Left), Some(Side::Right)],
        _ => vec![Some(Side::Right), Some(Side::Left)],
    }
}

/// No weight for exercises that have none.
fn weighed(exercise: &Exercise, weight: Option<f64>) -> Option<f64> {
    weight.filter(|_| exercise.load != Load::None)
}

/// The planned sets, side after side for each set.
fn planned_sets(
    planned: &PlannedExercise,
    exercise: &Exercise,
    before: &[Before],
    unit: Unit,
) -> Vec<Set> {
    let from_plan = planned.weight.map(|w| {
        let from = planned.unit.unwrap_or(unit);
        if from == unit {
            w
        } else {
            (w * from.kg() / unit.kg() * 10.0).round() / 10.0
        }
    });
    let mut sets = Vec::new();
    for _ in 0..planned.sets {
        for side in sides(exercise) {
            let last_time = before
                .iter()
                .find(|b| b.side == side && b.kind.as_deref().is_none_or(|k| k == "working"))
                .and_then(|b| b.weight);
            let hold_s = match exercise.mode {
                Mode::Hold => planned.hold_s,
                Mode::Reps | Mode::ToFatigue => None,
            };
            sets.push(Set {
                weight: weighed(exercise, from_plan.or(last_time)),
                reps: planned.reps,
                hold_s,
                ..blank(side)
            });
        }
    }
    sets
}

#[cfg(test)]
mod tests;
