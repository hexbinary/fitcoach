//! Worked examples of weekly totals. All values are invented.

#![allow(clippy::unwrap_used, clippy::float_cmp)]

use std::collections::BTreeSet;

use fitcoach_core::Sport;
use fitcoach_core::weeks::{Session, Total, monday, weeks};
use jiff::civil::{Date, date};

/// 2030-03-04 is a Monday.
const fn march(day: i8) -> Date {
    date(2030, 3, day)
}

fn done(day: i8, sport: Sport, minutes: Option<f64>) -> Session {
    Session {
        date: march(day),
        sport,
        seconds: minutes.map(|m| m * 60.0),
        moving: None,
        physio: false,
        possible_duplicate: false,
    }
}

const fn total(sessions: u32, minutes: f64, without_time: u32) -> Total {
    Total {
        sessions,
        seconds: minutes * 60.0,
        without_time,
        moving: 0.0,
        without_moving: sessions,
    }
}

#[test]
fn a_week_is_monday_to_sunday() {
    assert_eq!(monday(march(4)), march(4));
    assert_eq!(monday(march(10)), march(4));
    assert_eq!(monday(march(11)), march(11));
    // Across a new year.
    assert_eq!(monday(date(2030, 1, 1)), date(2029, 12, 31));

    let sessions = [
        done(10, Sport::Run, Some(60.0)),
        done(11, Sport::Run, Some(30.0)),
        done(4, Sport::Run, Some(40.0)),
        done(6, Sport::Ride, Some(45.0)),
    ];
    let found = weeks(&sessions, &BTreeSet::new(), march(20));
    assert_eq!(found[0].monday, march(4));
    assert_eq!(found[0].total, total(3, 145.0, 0));
    assert_eq!(found[0].sports[&Sport::Run], total(2, 100.0, 0));
    assert_eq!(found[0].sports[&Sport::Ride], total(1, 45.0, 0));
    assert_eq!(found[1].total, total(1, 30.0, 0));
}

#[test]
fn a_week_without_training_is_there_and_says_if_a_watch_was_worn() {
    let sessions = [
        done(5, Sport::Run, Some(40.0)),
        done(19, Sport::Run, Some(40.0)),
    ];
    let watch = BTreeSet::from([march(10), march(11), march(17), march(18)]);
    let found = weeks(&sessions, &watch, march(20));
    assert_eq!(found.len(), 3);
    assert_eq!(found[1].total, Total::default());
    assert_eq!(found[1].total.known_seconds(), Some(0.0));
    assert_eq!(found[1].sports.len(), 0);
    let worn: Vec<usize> = found.iter().map(|week| week.watch_days).collect();
    assert_eq!(worn, [1, 2, 1]);
}

#[test]
fn a_week_is_complete_once_the_day_after_it_is_known() {
    let sessions = [done(5, Sport::Run, Some(40.0))];
    let complete = |known_through| {
        let found = weeks(&sessions, &BTreeSet::new(), known_through);
        found.iter().map(|week| week.complete).collect::<Vec<_>>()
    };
    assert_eq!(complete(march(10)), [false]);
    assert_eq!(complete(march(11)), [true, false]);
}

#[test]
fn unknown_weeks_are_left_out_unless_something_was_logged() {
    let mut sessions = vec![done(5, Sport::Run, Some(40.0))];
    let known_through = march(6);
    assert_eq!(weeks(&sessions, &BTreeSet::new(), known_through).len(), 1);
    // Logged on the phone, with the watch not synced since.
    sessions.push(done(20, Sport::Strength, None));
    let found = weeks(&sessions, &BTreeSet::new(), known_through);
    assert_eq!(found.len(), 3);
    assert!(found.iter().all(|week| !week.complete));
}

#[test]
fn a_session_without_a_time_counts_and_its_minutes_are_unknown() {
    let sessions = [
        done(5, Sport::Strength, None),
        done(6, Sport::Run, Some(40.0)),
    ];
    let week = &weeks(&sessions, &BTreeSet::new(), march(20))[0];
    assert_eq!(week.total, total(2, 40.0, 1));
    assert_eq!(week.total.known_seconds(), Some(2400.0));
    assert_eq!(week.sports[&Sport::Strength].known_seconds(), None);
}

#[test]
fn possible_duplicates_count_and_are_said() {
    let mut twice = done(5, Sport::Run, Some(40.0));
    twice.possible_duplicate = true;
    let sessions = [twice.clone(), twice, done(6, Sport::Run, Some(40.0))];
    let week = &weeks(&sessions, &BTreeSet::new(), march(20))[0];
    assert_eq!(week.total.sessions, 3);
    assert_eq!(week.possible_duplicates, 2);
}

#[test]
fn all_weeks_add_up_to_every_session() {
    let sessions: Vec<Session> = (1..=31)
        .zip(Sport::ALL.into_iter().cycle())
        .map(|(day, sport)| done(day, sport, Some(f64::from(day))))
        .collect();
    let found = weeks(&sessions, &BTreeSet::new(), march(31));
    let count: u32 = found.iter().map(|week| week.total.sessions).sum();
    let seconds: f64 = found.iter().map(|week| week.total.seconds).sum();
    assert_eq!((count, seconds), (31, 496.0 * 60.0));
    assert_eq!(weeks(&[], &BTreeSet::new(), march(31)), []);
}

#[test]
fn moving_time_is_added_up_and_what_lacks_it_is_counted() {
    let mut runs = [
        done(4, Sport::Run, Some(60.0)),
        done(5, Sport::Run, Some(30.0)),
    ];
    runs[0].moving = Some(2400.0);
    let found = weeks(&runs, &BTreeSet::new(), march(11));
    let run = found[0].sports[&Sport::Run];
    assert!((run.moving - 2400.0).abs() < 1e-9);
    assert_eq!(run.without_moving, 1);
}
