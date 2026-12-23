//! Worked examples of recovery. All values are invented.

#![allow(clippy::unwrap_used, clippy::float_cmp)]

use std::collections::BTreeMap;

use fitcoach_core::recovery::{Usual, recovery};
use jiff::civil::{Date, date};
use jiff::{SignedDuration, ToSpan};

const DAY: Date = date(2030, 6, 30);

/// A night this many days before the day looked at.
fn ago(days: i64) -> Date {
    DAY.checked_sub(days.days()).unwrap()
}

#[test]
fn the_last_seven_nights_are_not_in_what_is_usual() {
    // 60 usual nights, 1 to 60, then a week at 100, and older ones at 999.
    let mut nights: BTreeMap<Date, f64> = (0..7).map(|d| (ago(d), 100.0)).collect();
    nights.extend((1..=60_i32).map(|n| (ago(i64::from(6 + n)), f64::from(n))));
    nights.extend((67..90).map(|d| (ago(d), 999.0)));
    let found = recovery(&nights, DAY);
    assert_eq!(found.latest, Some((DAY, 100.0)));
    assert_eq!((found.recent, found.recent_nights), (Some(100.0), 7));
    assert_eq!(found.usual_nights, 60);
    // Of 1 to 60: the middle is 30.5, and 5.9 steps in from each end.
    let usual = found.usual.unwrap();
    assert_eq!(usual.median, 30.5);
    assert!((usual.low - 6.9).abs() < 1e-9 && (usual.high - 54.1).abs() < 1e-9);
}

#[test]
fn too_few_nights_are_unknown_and_still_counted() {
    let two = BTreeMap::from([(ago(0), 50.0), (ago(6), 60.0)]);
    let found = recovery(&two, DAY);
    assert_eq!((found.recent, found.recent_nights), (None, 2));
    let three = BTreeMap::from([(ago(0), 50.0), (ago(3), 90.0), (ago(6), 60.0)]);
    assert_eq!(recovery(&three, DAY).recent, Some(60.0));

    let usual = |count: i64| {
        let nights = (0..count).map(|n| (ago(7 + 2 * n), 50.0)).collect();
        let found = recovery(&nights, DAY);
        (found.usual_nights, found.usual)
    };
    assert_eq!(usual(29), (29, None));
    let same = Usual {
        median: 50.0,
        low: 50.0,
        high: 50.0,
    };
    assert_eq!(usual(30), (30, Some(same)));
}

#[test]
fn one_wild_night_moves_neither_middle() {
    let mut nights: BTreeMap<Date, f64> = (0..67).map(|d| (ago(d), 50.0)).collect();
    nights.insert(ago(2), 120.0);
    nights.insert(ago(20), 120.0);
    let found = recovery(&nights, DAY);
    assert_eq!(found.recent, Some(50.0));
    assert_eq!(found.usual.unwrap().high, 50.0);
}

#[test]
fn old_data_is_not_recent_and_later_nights_do_not_count() {
    let later = DAY.saturating_add(SignedDuration::from_hours(24));
    let nights = BTreeMap::from([(ago(12), 48.0), (later, 70.0)]);
    let found = recovery(&nights, DAY);
    assert_eq!(found.latest, Some((ago(12), 48.0)));
    assert_eq!((found.recent, found.recent_nights), (None, 0));
    assert_eq!(recovery(&BTreeMap::new(), DAY).latest, None);
}
