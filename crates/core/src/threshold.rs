//! The athlete's own limits, such as the heart rate for easy sessions, on
//! the day they held (ADR-0014).

use fitcoach_api::{Limit, Threshold};
use jiff::civil::Date;

use crate::Sport;

/// The limit that held on `day` for `sport`. One for the sport goes before
/// one for all sports, and then the newest.
#[must_use]
pub fn in_force(
    entered: &[Threshold],
    limit: Limit,
    sport: Option<Sport>,
    day: Date,
) -> Option<&Threshold> {
    entered
        .iter()
        .filter(|t| t.limit == limit && t.from <= day && !t.withdrawn)
        .filter(|t| t.sport.is_none() || t.sport.as_deref() == sport.map(Sport::name))
        .max_by_key(|t| (t.sport.is_some(), t.from))
}

/// Its item in the raw store: one for each limit, sport and day.
#[must_use]
pub fn id(threshold: &Threshold) -> String {
    let sport = threshold.sport.as_deref().unwrap_or("all");
    format!("{}-{sport}-{}", threshold.limit.name(), threshold.from)
}
