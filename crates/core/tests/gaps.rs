//! Worked examples of breaks in training. All values are invented.

#![allow(clippy::unwrap_used, clippy::float_cmp)]

use std::collections::BTreeSet;

use fitcoach_core::Sport;
use fitcoach_core::gaps::{Gap, MIN_DAYS, gaps};
use fitcoach_core::weeks::{Session, Total};
use jiff::civil::{Date, date};

const NONE: BTreeSet<Date> = BTreeSet::new();

fn done(on: Date, sport: Sport) -> Session {
    Session {
        date: on,
        sport,
        seconds: Some(1800.0),
        moving: None,
        physio: false,
        possible_duplicate: false,
    }
}

fn runs(days: &[Date]) -> Vec<Session> {
    days.iter().map(|day| done(*day, Sport::Run)).collect()
}

fn found(sessions: &[Session], known_through: Date) -> Vec<Gap> {
    gaps(sessions, &NONE, known_through, None, MIN_DAYS)
}

const fn total(sessions: u32) -> Total {
    Total {
        sessions,
        seconds: 1800.0 * sessions as f64,
        without_time: 0,
        moving: 0.0,
        without_moving: sessions,
    }
}

#[test]
fn seven_full_days_are_a_gap_and_six_are_not() {
    let known = date(2030, 3, 20);
    let six = runs(&[date(2030, 3, 4), date(2030, 3, 11), date(2030, 3, 18)]);
    assert_eq!(found(&six, known), []);
    let seven = runs(&[date(2030, 3, 4), date(2030, 3, 12), date(2030, 3, 18)]);
    let gap = &found(&seven, known)[0];
    assert_eq!((gap.last, gap.days), (date(2030, 3, 4), 7));
    assert_eq!(gap.next, Some(date(2030, 3, 12)));
    assert_eq!(gap.ongoing, Some(false));
    assert_eq!(gaps(&six, &NONE, known, None, 6).len(), 2);
}

#[test]
fn an_open_gap_counts_only_days_that_are_over_and_known() {
    let sessions = runs(&[date(2030, 3, 4)]);
    assert_eq!(found(&sessions, date(2030, 3, 11)), []);
    let gap = &found(&sessions, date(2030, 3, 12))[0];
    assert_eq!((gap.days, gap.next, gap.ongoing), (7, None, Some(true)));
    assert_eq!(gap.after, [None; 4]);
}

#[test]
fn a_log_after_the_last_known_day_leaves_the_end_unknown() {
    let sessions = [
        done(date(2030, 3, 4), Sport::Run),
        done(date(2030, 3, 30), Sport::Strength),
    ];
    let gap = &found(&sessions, date(2030, 3, 14))[0];
    assert_eq!((gap.days, gap.next, gap.ongoing), (9, None, None));
    // Too little is known for a gap at all.
    assert_eq!(found(&sessions, date(2030, 3, 6)), []);
}

#[test]
fn walks_mobility_and_physio_are_inside_a_gap_and_do_not_end_it() {
    let mut physio = done(date(2030, 3, 8), Sport::Strength);
    physio.physio = true;
    let mut sessions = vec![
        done(date(2030, 3, 4), Sport::Run),
        done(date(2030, 3, 6), Sport::Walk),
        done(date(2030, 3, 7), Sport::Mobility),
        physio,
        done(date(2030, 3, 14), Sport::Hike),
    ];
    let known = date(2030, 3, 15);
    let gap = &found(&sessions, known)[0];
    assert_eq!(gap.days, 9);
    assert_eq!(gap.inside.values().map(|t| t.sessions).sum::<u32>(), 3);
    // The same session as strength does end it.
    sessions[3].physio = false;
    assert_eq!(found(&sessions, known), []);
}

#[test]
fn one_sport_can_stop_while_others_go_on() {
    let sessions = [
        done(date(2030, 3, 4), Sport::Run),
        done(date(2030, 3, 9), Sport::Ride),
        done(date(2030, 3, 14), Sport::Ride),
        done(date(2030, 3, 19), Sport::Run),
    ];
    let known = date(2030, 3, 20);
    assert_eq!(found(&sessions, known), []);
    let gap = &gaps(&sessions, &NONE, known, Some(Sport::Run), MIN_DAYS)[0];
    assert_eq!(gap.days, 14);
    assert_eq!(gap.inside[&Sport::Ride], total(2));
}

#[test]
fn a_return_is_next_to_what_came_before() {
    // Every other day for 28 days, two weeks off, then once, twice, never.
    let mut days: Vec<Date> = (1..=27).step_by(2).map(|d| date(2030, 1, d)).collect();
    days.push(date(2030, 1, 28));
    days.extend([
        date(2030, 2, 12),
        date(2030, 2, 19),
        date(2030, 2, 25),
        date(2030, 3, 5),
    ]);
    let gap = |known| {
        let all = gaps(&runs(&days), &NONE, known, None, 14);
        all[0].clone()
    };
    let late = gap(date(2030, 3, 12));
    assert_eq!(late.days, 14);
    assert_eq!(late.before, Some(total(15)));
    assert_eq!(
        late.after,
        [
            Some(total(1)),
            Some(total(2)),
            Some(total(0)),
            Some(total(1))
        ]
    );
    // The last block ends on 11 March, so on that day it is not over.
    assert_eq!(gap(date(2030, 3, 11)).after[3], None);
}

#[test]
fn before_is_unknown_when_the_history_is_shorter() {
    let short = runs(&[date(2030, 1, 2), date(2030, 1, 28)]);
    let known = date(2030, 2, 20);
    let last = |sessions: &[Session]| found(sessions, known).last().unwrap().before;
    assert_eq!(last(&short), None);
    let enough = runs(&[date(2030, 1, 1), date(2030, 1, 28)]);
    assert_eq!(last(&enough), Some(total(2)));
}

#[test]
fn watch_days_are_the_full_days_inside() {
    let sessions = runs(&[date(2030, 3, 4), date(2030, 3, 14)]);
    let watch = (4..=14).map(|d| date(2030, 3, d)).collect();
    let all = gaps(&sessions, &watch, date(2030, 3, 14), None, MIN_DAYS);
    assert_eq!((all[0].days, all[0].watch_days), (9, 9));
    assert_eq!(found(&[], date(2030, 3, 14)), []);
}
