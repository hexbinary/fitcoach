//! The last nights next to what is usual for this athlete (ADR-0009). Only
//! numbers: which difference matters is not decided here.

use std::collections::BTreeMap;

use jiff::civil::Date;

use crate::weeks::days_later;

/// The nights that count as recent, and the fewest that say something.
pub const RECENT: (i64, usize) = (7, 3);
/// The nights before those that show what is usual, and the fewest.
pub const USUAL: (i64, usize) = (60, 30);

/// One value, such as sleep, over time.
#[derive(Debug, Clone, PartialEq)]
pub struct Recovery {
    /// The newest night with a value, however long ago.
    pub latest: Option<(Date, f64)>,
    /// How many recent nights have a value.
    pub recent_nights: usize,
    /// Their median. `None` when there are too few.
    pub recent: Option<f64>,
    /// How many of the nights before those have a value.
    pub usual_nights: usize,
    /// What is usual. `None` when there are too few.
    pub usual: Option<Usual>,
}

/// What most nights are like.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Usual {
    /// The median.
    pub median: f64,
    /// One night in ten is below this.
    pub low: f64,
    /// One night in ten is above this.
    pub high: f64,
}

/// Compares the nights up to `day` with those before. `nights` has only
/// those with a value that is not doubtful, by the day they ended.
#[must_use]
pub fn recovery(nights: &BTreeMap<Date, f64>, day: Date) -> Recovery {
    let sorted = |from: Date, to: Date| {
        let mut values: Vec<f64> = nights.range(from..=to).map(|(_, value)| *value).collect();
        values.sort_by(f64::total_cmp);
        values
    };
    let recent = sorted(days_later(day, 1 - RECENT.0), day);
    let usual = sorted(
        days_later(day, 1 - RECENT.0 - USUAL.0),
        days_later(day, -RECENT.0),
    );
    Recovery {
        latest: nights.range(..=day).next_back().map(|(d, v)| (*d, *v)),
        recent_nights: recent.len(),
        recent: enough(&recent, RECENT.1).and_then(|values| tenth(values, 5)),
        usual_nights: usual.len(),
        usual: enough(&usual, USUAL.1).and_then(|values| {
            Some(Usual {
                median: tenth(values, 5)?,
                low: tenth(values, 1)?,
                high: tenth(values, 9)?,
            })
        }),
    }
}

fn enough(values: &[f64], least: usize) -> Option<&[f64]> {
    (values.len() >= least).then_some(values)
}

pub(crate) fn median(sorted: &[f64]) -> Option<f64> {
    tenth(sorted, 5)
}

/// The value with this many tenths of the others below it. Between two
/// values, it is in proportion. Five tenths is the median.
fn tenth(sorted: &[f64], tenths: usize) -> Option<f64> {
    let place = sorted.len().checked_sub(1)? * tenths;
    let below = *sorted.get(place / 10)?;
    let above = sorted.get(place / 10 + 1).copied().unwrap_or(below);
    let part = f64::from(u8::try_from(place % 10).ok()?) / 10.0;
    Some((above - below).mul_add(part, below))
}
