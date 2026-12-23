//! A suggested next weight (docs/next-weight.md). A default taken from an
//! earlier coach's rule, which rested on few sessions: it is shown, never
//! applied, and whoever writes the plan decides.

use fitcoach_api::{Exercise, Load, Mode, Side, Unit};
use jiff::civil::Date;

/// After this many days without the exercise, the last session says too
/// little: coming back is a ramp, which is not this rule's to give.
pub const TOO_LONG_DAYS: i32 = 21;

/// Where the rule comes from, said wherever it is shown.
pub const SOURCE: &str =
    "a default: an earlier coach's rule, based on few sessions. The plan decides";

/// One working set of the last session.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DoneSet {
    /// For exercises done one side at a time.
    pub side: Option<Side>,
    /// In the athlete's unit.
    pub weight: Option<f64>,
    /// Repetitions.
    pub reps: Option<u32>,
    /// Reps in reserve; 0 for a set taken to failure.
    pub rir: Option<u8>,
}

/// What the plan asked for: sets, per side when done one side at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asked {
    /// Sets.
    pub sets: u32,
    /// Repetitions in each.
    pub reps: u32,
}

/// The last session of an exercise.
#[derive(Debug, Clone, Copy)]
pub struct Last<'a> {
    /// Its day.
    pub date: Date,
    /// Its working sets, in order.
    pub sets: &'a [DoneSet],
    /// What was planned, if it is known.
    pub asked: Option<Asked>,
}

/// What the rule says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Go up.
    Raise,
    /// The same weight again.
    Stay,
    /// It has nothing to say.
    Unknown,
}

/// A suggestion and its reason.
#[derive(Debug, Clone, PartialEq)]
pub struct Next {
    /// Up, the same, or nothing to say.
    pub step: Step,
    /// The weight, in the athlete's unit.
    pub weight: Option<f64>,
    /// Why, in a sentence.
    pub why: String,
}

/// The heaviest of some sets.
#[must_use]
pub fn top_weight(sets: &[DoneSet]) -> Option<f64> {
    sets.iter().filter_map(|s| s.weight).reduce(f64::max)
}

/// The next weight for an exercise. `None` when the rule is not for it: no
/// weight, not counted in reps, or a clinician decides.
#[must_use]
pub fn next(exercise: &Exercise, last: &Last<'_>, today: Date, unit: Unit) -> Option<Next> {
    if exercise.clinician.is_some() || exercise.mode != Mode::Reps || exercise.load == Load::None {
        return None;
    }
    let top = top_weight(last.sets).filter(|w| *w > 0.0)?;
    let days = (today - last.date).get_days();
    if days > TOO_LONG_DAYS {
        return Some(Next {
            step: Step::Unknown,
            weight: None,
            why: format!("last done {days} days ago, too long for this rule"),
        });
    }
    let stay = |why: &str| {
        Some(Next {
            step: Step::Stay,
            weight: Some(top),
            why: why.to_owned(),
        })
    };

    let sides: &[Option<Side>] = if exercise.unilateral {
        &[Some(Side::Left), Some(Side::Right)]
    } else {
        &[None]
    };
    let of_side = |side: Option<Side>| {
        last.sets
            .iter()
            .filter(move |s| !exercise.unilateral || s.side == side)
    };
    let finals: Vec<Option<&DoneSet>> = sides.iter().map(|s| of_side(*s).next_back()).collect();
    // The harder side decides, so both have to be known.
    let mut reserve = u8::MAX;
    for set in &finals {
        let Some(set) = set else {
            return stay("one side has no sets");
        };
        let Some(rir) = set.rir else {
            return stay("the last set has no reps in reserve");
        };
        reserve = reserve.min(rir);
    }
    if reserve == 0 {
        return stay("nothing left in reserve on the last set");
    }
    // Reserve on a lighter set says nothing about the heaviest.
    if finals.iter().flatten().any(|s| s.weight != Some(top)) {
        return stay("the last set was not at the heaviest weight");
    }
    let Some(asked) = last.asked else {
        return stay("no planned reps to compare with");
    };
    let all_done = sides.iter().all(|side| {
        of_side(*side).count() >= usize::try_from(asked.sets).unwrap_or(usize::MAX)
            && of_side(*side).all(|s| s.reps.is_some_and(|r| r >= asked.reps))
    });
    if !all_done {
        return stay("fewer sets or reps than planned: reps first");
    }
    let step = increase(top, reserve, unit);
    Some(Next {
        step: Step::Raise,
        weight: Some(top + step),
        why: format!(
            "every planned rep done, {}{} in reserve",
            reserve,
            if reserve >= 3 { " or more" } else { "" }
        ),
    })
}

/// Smaller steps for light weights, larger when it was easy. Kilograms use
/// the nearest usual steps.
fn increase(top: f64, reserve: u8, unit: Unit) -> f64 {
    let (light, small, large) = match unit {
        Unit::Lb => (25.0, 2.5, 5.0),
        Unit::Kg => (12.0, 1.0, 2.0),
    };
    let step = if top <= light { small } else { large };
    if reserve >= 3 { step * 2.0 } else { step }
}
