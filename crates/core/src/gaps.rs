//! Breaks in training, and how it started again (ADR-0009).

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;

use crate::Sport;
use crate::weeks::{Session, Total, days_later};

/// From here on a stop is listed. Not a claim that fitness is lost.
pub const MIN_DAYS: i64 = 7;

/// How many 7-day blocks before and after a gap are looked at.
pub const BLOCKS: usize = 4;

/// Full days in a row without training.
#[derive(Debug, Clone, PartialEq)]
pub struct Gap {
    /// The last day with training before it.
    pub last: Date,
    /// The first day with training after it, if there was one.
    pub next: Option<Date>,
    /// Whether it still goes on. `None` when something was logged after the
    /// last known day: what happened in between is unknown.
    pub ongoing: Option<bool>,
    /// The full days in it, up to the last known day.
    pub days: i64,
    /// On how many of those a watch recorded anything.
    pub watch_days: usize,
    /// What was done in it that does not count as training here.
    pub inside: BTreeMap<Sport, Total>,
    /// The 28 days up to the last session. `None` when the history does not
    /// go back that far.
    pub before: Option<Total>,
    /// Each 7 days from the first session back. `None` for those that have
    /// not ended.
    pub after: [Option<Total>; BLOCKS],
}

/// Whether a session ends a gap. For one sport, only that sport does.
/// Physio is physio, also when the watch called it strength.
fn counts(session: &Session, sport: Option<Sport>) -> bool {
    match sport {
        Some(sport) => session.sport == sport && !(session.physio && sport == Sport::Strength),
        None => !session.physio && !matches!(session.sport, Sport::Walk | Sport::Mobility),
    }
}

/// Every gap of at least `min_days`, oldest first. The time before the
/// first session is not one. `known_through` is the last day anything is
/// known about.
#[must_use]
pub fn gaps(
    sessions: &[Session],
    watch: &BTreeSet<Date>,
    known_through: Date,
    sport: Option<Sport>,
    min_days: i64,
) -> Vec<Gap> {
    let training = || sessions.iter().filter(|s| counts(s, sport));
    let days: BTreeSet<Date> = training().map(|s| s.date).collect();
    let first_ever = sessions.iter().map(|s| s.date).min();
    let sum = |from: Date, to: Date| {
        let mut total = Total::default();
        for session in training().filter(|s| (from..=to).contains(&s.date)) {
            total.add(session);
        }
        total
    };
    let nexts = days.iter().skip(1).copied().map(Some).chain([None]);
    let mut found = Vec::new();
    for (&last, next) in days.iter().zip(nexts) {
        // A session after the last known day says nothing about the days
        // just before it.
        let known_next = next.filter(|next| *next <= known_through);
        let end = known_next.unwrap_or(known_through);
        let full_days = between(last, end);
        if full_days < min_days.max(1) {
            continue;
        }
        let (from, to) = (days_later(last, 1), days_later(end, -1));
        let mut inside: BTreeMap<Sport, Total> = BTreeMap::new();
        for session in sessions.iter().filter(|s| (from..=to).contains(&s.date)) {
            inside.entry(session.sport).or_default().add(session);
        }
        let month_before = days_later(last, -27);
        let mut after = [None; BLOCKS];
        if let Some(mut start) = known_next {
            for block in &mut after {
                let end = days_later(start, 6);
                *block = (end < known_through).then(|| sum(start, end));
                start = days_later(start, 7);
            }
        }
        found.push(Gap {
            last,
            next: known_next,
            ongoing: match (known_next, next) {
                (Some(_), _) => Some(false),
                (None, None) => Some(true),
                (None, Some(_)) => None,
            },
            days: full_days,
            watch_days: watch.range(from..=to).count(),
            inside,
            before: first_ever
                .is_some_and(|first| first <= month_before)
                .then(|| sum(month_before, last)),
            after,
        });
    }
    found
}

/// The full days between two.
fn between(last: Date, end: Date) -> i64 {
    end.duration_since(last).as_hours() / 24 - 1
}
