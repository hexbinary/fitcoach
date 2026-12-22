//! Decides which recordings are one session (ADR-0003 §5).

use std::collections::BTreeMap;

use jiff::Timestamp;
use jiff::tz::Offset;

use crate::{Activity, Recording, Records, Sport};

/// This much of the shorter recording has to overlap to merge two.
const SAME: f64 = 0.8;
/// From here on an overlap is worth a flag.
const DOUBTFUL: f64 = 0.5;
/// How far, in seconds, a part may stick out of its total.
const SLACK_S: f64 = 300.0;
/// How far a total's distance may be from the sum of its parts.
const SUM_WITHIN: f64 = 0.01;

/// One recording, in common terms.
pub(crate) struct Session {
    pub(crate) id: String,
    pub(crate) source: &'static str,
    pub(crate) sport: Sport,
    pub(crate) source_sport: String,
    pub(crate) indoor: Option<bool>,
    pub(crate) title: Option<String>,
    pub(crate) start: Timestamp,
    pub(crate) offset: Offset,
    pub(crate) elapsed_s: f64,
    pub(crate) duration_s: f64,
    pub(crate) moving_s: Option<f64>,
    pub(crate) distance_m: Option<f64>,
    pub(crate) climb_m: Option<f64>,
    pub(crate) avg_hr: Option<f64>,
    pub(crate) max_hr: Option<f64>,
    pub(crate) avg_power_w: Option<f64>,
    /// Garmin's mark for an activity made of several.
    pub(crate) multisport: bool,
}

impl Session {
    /// When `other` starts, in seconds after this one.
    fn until(&self, other: &Self) -> f64 {
        other.start.duration_since(self.start).as_secs_f64()
    }

    /// The share of the shorter of the two that overlaps.
    fn overlap(&self, other: &Self) -> f64 {
        let later = self.until(other);
        let together = self.elapsed_s.min(later + other.elapsed_s) - later.max(0.0);
        together.max(0.0) / self.elapsed_s.min(other.elapsed_s)
    }

    fn spans(&self, other: &Self) -> bool {
        let later = self.until(other);
        self.elapsed_s > other.elapsed_s
            && later >= -SLACK_S
            && later + other.elapsed_s <= self.elapsed_s + SLACK_S
    }
}

pub(crate) fn merge(mut sessions: Vec<Session>, records: &mut Records) {
    sessions.sort_by(|a, b| (a.start, &a.id).cmp(&(b.start, &b.id)));
    // Started and ended at once: it was recorded, but nothing was done.
    let (sessions, empty): (Vec<_>, Vec<_>) =
        sessions.into_iter().partition(|s| s.duration_s > 0.0);
    for session in empty {
        records
            .recordings
            .push(recording(&session, None, "no time recorded".to_owned()));
    }
    let (totals, sessions) = split_totals(sessions);
    for (total, parts) in totals {
        records
            .recordings
            .push(recording(&total, None, format!("total of {parts} others")));
    }

    let (partner, doubts) = compare(&sessions);
    // Each group is one Garmin recording and its classes, or one recording.
    let mut groups: BTreeMap<usize, Vec<&Session>> = BTreeMap::new();
    for (i, session) in sessions.iter().enumerate() {
        let group = partner.get(&i).copied().unwrap_or(i);
        groups.entry(group).or_default().push(session);
    }
    let mut activity_of: BTreeMap<&str, String> = BTreeMap::new();
    for mut group in groups.into_values() {
        // The longest first. The sort is stable and Garmin's comes before
        // Peloton's, so the watch wins a tie.
        group.sort_by(|a, b| a.source.cmp(b.source));
        group.sort_by(|a, b| b.elapsed_s.total_cmp(&a.elapsed_s));
        let Some((main, others)) = group.split_first() else {
            continue;
        };
        for session in &group {
            let reason = if others.is_empty() {
                "only recording"
            } else if session.id == main.id {
                "main recording"
            } else {
                "same time and sport"
            };
            activity_of.insert(&session.id, main.id.clone());
            records
                .recordings
                .push(recording(session, Some(&main.id), reason.to_owned()));
        }
        let activity = activity(main, others);
        implausible(&activity, records);
        records.activities.push(activity);
    }
    for (a, b) in doubts {
        for (one, other) in [(a, b), (b, a)] {
            let (one, other) = (&sessions[one].id, &sessions[other].id);
            let about = activity_of.get(one.as_str()).unwrap_or(one).clone();
            records.doubt(
                about,
                "recording",
                &format!("possible duplicate of {other}"),
            );
        }
    }
}

/// Takes out the recordings that only add up others, each with how many.
fn split_totals(sessions: Vec<Session>) -> (Vec<(Session, usize)>, Vec<Session>) {
    let parts: Vec<Option<usize>> = sessions
        .iter()
        .map(|total| {
            let parts: Vec<&Session> = sessions
                .iter()
                .filter(|s| s.source == total.source && s.id != total.id && total.spans(s))
                .collect();
            let sum: f64 = parts.iter().filter_map(|s| s.distance_m).sum();
            let adds_up = total
                .distance_m
                .is_some_and(|d| (d - sum).abs() <= d * SUM_WITHIN);
            (parts.len() >= 2 && (adds_up || total.multisport)).then_some(parts.len())
        })
        .collect();
    let mut totals = Vec::new();
    let mut rest = Vec::new();
    for (session, parts) in sessions.into_iter().zip(parts) {
        match parts {
            Some(parts) => totals.push((session, parts)),
            None => rest.push(session),
        }
    }
    (totals, rest)
}

/// Finds which Garmin recording each Peloton workout belongs to, and the
/// pairs that overlap without a clear answer.
fn compare(sessions: &[Session]) -> (BTreeMap<usize, usize>, Vec<(usize, usize)>) {
    let mut candidates: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut doubts = Vec::new();
    for (i, a) in sessions.iter().enumerate() {
        for (j, b) in sessions.iter().enumerate().skip(i + 1) {
            // They are sorted by start, so nothing later overlaps either.
            if a.until(b) >= a.elapsed_s {
                break;
            }
            let overlap = a.overlap(b);
            if a.source != b.source && a.sport.fits(b.sport) && overlap >= SAME {
                let (garmin, peloton) = if a.source == "garmin" { (i, j) } else { (j, i) };
                candidates.entry(peloton).or_default().push(garmin);
            } else if overlap >= DOUBTFUL {
                doubts.push((i, j));
            }
        }
    }
    let mut partner = BTreeMap::new();
    for (peloton, garmins) in candidates {
        if let [garmin] = garmins[..] {
            partner.insert(peloton, garmin);
        } else {
            // The watch was stopped and started again during a class.
            doubts.extend(garmins.into_iter().map(|garmin| (garmin, peloton)));
        }
    }
    (partner, doubts)
}

fn recording(session: &Session, activity: Option<&String>, match_reason: String) -> Recording {
    Recording {
        id: session.id.clone(),
        activity_id: activity.cloned(),
        source: session.source,
        source_sport: session.source_sport.clone(),
        start: session.start,
        elapsed_s: session.elapsed_s,
        match_reason,
    }
}

/// `others` come longest first. What `main` lacks is taken from them.
fn activity(main: &Session, others: &[&Session]) -> Activity {
    let all = || std::iter::once(main).chain(others.iter().copied());
    let hr = all().find(|s| s.avg_hr.is_some());
    let power = all().find(|s| s.avg_power_w.is_some());
    // Several classes in one recording each have their own distance.
    let added: f64 = others.iter().filter_map(|s| s.distance_m).sum();
    Activity {
        id: main.id.clone(),
        sport: main.sport,
        indoor: all().find_map(|s| s.indoor),
        title: all().find_map(|s| s.title.clone()),
        start: main.start,
        local_date: main.offset.to_datetime(main.start).date(),
        utc_offset_s: main.offset.seconds(),
        elapsed_s: Some(main.elapsed_s),
        duration_s: Some(main.duration_s),
        moving_s: main.moving_s,
        distance_m: main.distance_m.or((added > 0.0).then_some(added)),
        climb_m: main.climb_m,
        avg_hr: hr.and_then(|s| s.avg_hr),
        max_hr: hr.and_then(|s| s.max_hr),
        avg_power_w: power.and_then(|s| s.avg_power_w),
        hr_from: hr.map(|s| s.id.clone()),
        power_from: power.map(|s| s.id.clone()),
    }
}

fn implausible(activity: &Activity, records: &mut Records) {
    for (field, value) in [("avg_hr", activity.avg_hr), ("max_hr", activity.max_hr)] {
        if value.is_some_and(|hr| !(40.0..=220.0).contains(&hr)) {
            records.doubt(&activity.id, field, "implausible value");
        }
    }
}
