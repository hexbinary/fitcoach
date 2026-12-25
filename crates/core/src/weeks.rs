//! Training by week, Monday to Sunday (ADR-0009).

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;
use jiff::{SignedDuration, civil::Weekday};

use crate::Sport;

/// What is needed of one session.
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    /// The day it counts towards.
    pub date: Date,
    /// What was done.
    pub sport: Sport,
    /// The training time. `None` is unknown.
    pub seconds: Option<f64>,
    /// The part of it Garmin saw moving. `None` is unknown.
    pub moving: Option<f64>,
    /// Whether it was logged as physio, whatever its sport.
    pub physio: bool,
    /// Whether it may be the same as another one.
    pub possible_duplicate: bool,
}

/// Sessions added up.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Total {
    /// How many, with or without a time.
    pub sessions: u32,
    /// The time of those that have one.
    pub seconds: f64,
    /// How many have no known time.
    pub without_time: u32,
    /// The time Garmin saw moving, of those that have one.
    pub moving: f64,
    /// How many have no known moving time.
    pub without_moving: u32,
}

impl Total {
    pub(crate) fn add(&mut self, session: &Session) {
        self.sessions += 1;
        match session.seconds {
            Some(seconds) => self.seconds += seconds,
            None => self.without_time += 1,
        }
        match session.moving {
            Some(seconds) => self.moving += seconds,
            None => self.without_moving += 1,
        }
    }

    /// The training time: `None` when there were sessions and none of them
    /// has a time.
    #[must_use]
    pub fn known_seconds(&self) -> Option<f64> {
        (self.sessions == 0 || self.without_time < self.sessions).then_some(self.seconds)
    }
}

/// One week.
#[derive(Debug, Clone, PartialEq)]
pub struct Week {
    /// Its Monday.
    pub monday: Date,
    /// Whether everything in it can be known.
    pub complete: bool,
    /// All sports together.
    pub total: Total,
    /// Each sport that was done.
    pub sports: BTreeMap<Sport, Total>,
    /// On how many of its days a watch recorded anything.
    pub watch_days: usize,
    /// How many of the sessions may be the same as another one.
    pub possible_duplicates: u32,
}

/// The Monday of this day's week.
#[must_use]
pub fn monday(day: Date) -> Date {
    let since = day.weekday().since(Weekday::Monday);
    days_later(day, -i64::from(since))
}

pub(crate) fn days_later(day: Date, days: i64) -> Date {
    day.saturating_add(SignedDuration::from_hours(24 * days))
}

/// Every week from the first session on, oldest first, those without
/// training included. `known_through` is the last day anything is known
/// about. Weeks wholly after it are left out, unless there is a session in
/// them or after them.
#[must_use]
pub fn weeks(sessions: &[Session], watch: &BTreeSet<Date>, known_through: Date) -> Vec<Week> {
    let dates = || sessions.iter().map(|session| session.date);
    let (Some(first), Some(last)) = (dates().min(), dates().max()) else {
        return Vec::new();
    };
    let last = monday(last.max(known_through));
    let mut weeks: BTreeMap<Date, Week> = BTreeMap::new();
    let mut at = monday(first);
    loop {
        let sunday = days_later(at, 6);
        weeks.insert(
            at,
            Week {
                monday: at,
                // Of the last known day itself, only a part is known.
                complete: sunday < known_through,
                total: Total::default(),
                sports: BTreeMap::new(),
                watch_days: watch.range(at..=sunday).count(),
                possible_duplicates: 0,
            },
        );
        let next = days_later(at, 7);
        // The second is for the end of the calendar.
        if next > last || next == at {
            break;
        }
        at = next;
    }
    for session in sessions {
        if let Some(week) = weeks.get_mut(&monday(session.date)) {
            week.total.add(session);
            week.sports.entry(session.sport).or_default().add(session);
            week.possible_duplicates += u32::from(session.possible_duplicate);
        }
    }
    weeks.into_values().collect()
}
