//! Daily values, such as weight and steps, as 7-day averages (ADR-0014).

use std::collections::BTreeMap;

use jiff::civil::Date;

use crate::weeks::days_later;

/// The days of one average, and the fewest that need a value.
pub const DAYS: (i64, usize) = (7, 3);

/// Seven days.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Average {
    /// The first day.
    pub from: Date,
    /// The last day.
    pub to: Date,
    /// How many of the days have a value.
    pub days: usize,
    /// Their average. `None` when there are too few.
    pub mean: Option<f64>,
}

/// The `count` last stretches of seven days that end with `day`, newest
/// first.
#[must_use]
pub fn averages(values: &BTreeMap<Date, f64>, day: Date, count: u32) -> Vec<Average> {
    (0..i64::from(count))
        .map(|back| {
            let to = days_later(day, -DAYS.0 * back);
            let from = days_later(to, 1 - DAYS.0);
            let (mut sum, mut days) = (0.0, 0_u8);
            for (_, value) in values.range(from..=to) {
                sum += value;
                days += 1;
            }
            let enough = usize::from(days) >= DAYS.1;
            Average {
                from,
                to,
                days: days.into(),
                mean: enough.then(|| sum / f64::from(days)),
            }
        })
        .collect()
}
