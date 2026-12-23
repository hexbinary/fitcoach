//! Whether the watch's data has stopped coming in, and where it stopped.

use jiff::SignedDuration;
use jiff::civil::Date;

/// Today and yesterday can be without data for ordinary reasons: a watch
/// uploads a few times a day.
const USUAL_DAYS: i64 = 1;

/// Why there may be no recent watch data here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gap {
    /// Garmin itself was last asked on this day, so nothing newer is known.
    NotSynced(Date),
    /// Garmin was asked, and has no watch data after this day. The watch was
    /// not uploaded, or not worn: this cannot tell which.
    NoData(Date),
}

/// The gap up to `today`, if there is one worth saying. `asked` is the day
/// Garmin was last asked, and `last_data` the last day with watch data.
/// Without either, nothing is known, and nothing is said.
#[must_use]
pub fn gap(today: Date, asked: Option<Date>, last_data: Option<Date>) -> Option<Gap> {
    let (asked, last_data) = (asked?, last_data?);
    let usual = today.saturating_sub(SignedDuration::from_hours(24 * USUAL_DAYS));
    if last_data >= usual {
        None
    } else if asked < usual {
        Some(Gap::NotSynced(asked))
    } else {
        Some(Gap::NoData(last_data))
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::{Gap, gap};

    #[test]
    fn a_gap_is_said_from_the_second_day_and_names_where_it_is() {
        let today = date(2030, 3, 20);
        let day = |d| Some(date(2030, 3, d));
        assert_eq!(gap(today, day(20), day(20)), None);
        assert_eq!(gap(today, day(20), day(19)), None);
        assert_eq!(
            gap(today, day(20), day(18)),
            Some(Gap::NoData(date(2030, 3, 18)))
        );
        // Not asked lately: the watch is not blamed.
        assert_eq!(
            gap(today, day(12), day(12)),
            Some(Gap::NotSynced(date(2030, 3, 12)))
        );
        assert_eq!(gap(today, None, day(12)), None);
        assert_eq!(gap(today, day(20), None), None);
    }
}
