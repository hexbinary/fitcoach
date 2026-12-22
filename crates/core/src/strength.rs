//! Strength and physio records from entered data and the watch's own sets
//! (ADR-0004).
//!
//! A log joins a recording by the times of its sets, never by date alone.
//! When the answer is not clear, nothing is guessed: the log stands on its
//! own and an issue says why.

use std::collections::{BTreeMap, BTreeSet};

use fitcoach_api::{
    Exercise, Fatigue, Kind, Load, LoggedSet, Mode, PlannedSession, SetKind, Side, StrengthLog,
    Unit, read,
};
use jiff::tz::Offset;
use jiff::{SignedDuration, Timestamp};

use crate::json::positive;
use crate::{Activity, Raw, Records, Sport};

/// Sets spread over more than this were entered after the fact, so their
/// times say nothing about when the session was.
const LONGEST: SignedDuration = SignedDuration::from_hours(3);
/// A set can be logged a little before the watch starts or after it stops.
const SLACK: SignedDuration = SignedDuration::from_mins(5);

/// One catalog entry as it is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExerciseRecord {
    /// Its id.
    pub id: String,
    /// Its name.
    pub name: String,
    /// `reps`, `hold` or `to_fatigue`.
    pub mode: &'static str,
    /// How its weight is counted.
    pub load: &'static str,
    /// Done one side at a time.
    pub unilateral: bool,
    /// Garmin's name for it, `CATEGORY` or `CATEGORY/NAME`.
    pub garmin: Option<String>,
    /// No longer offered.
    pub retired: bool,
}

/// One planned session.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedRecord {
    /// Its id.
    pub id: String,
    /// The day it is for.
    pub date: jiff::civil::Date,
    /// Its name.
    pub name: String,
    /// `strength` or `physio`.
    pub kind: &'static str,
    /// What to do, in order.
    pub exercises: Vec<PlannedExerciseRecord>,
    /// The log that carried it out, if any.
    pub done_by: Option<String>,
}

/// One exercise of a planned session.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedExerciseRecord {
    /// A catalog id.
    pub exercise: String,
    /// Sets.
    pub sets: u32,
    /// Repetitions per set.
    pub reps: Option<u32>,
    /// The weight to start at, in `unit`.
    pub weight: Option<f64>,
    /// The weight's unit.
    pub unit: Option<&'static str>,
    /// Seconds to hold.
    pub hold_s: Option<u32>,
}

/// One strength or physio session: a log, or the watch's own sets when
/// nothing was logged.
#[derive(Debug, Clone, PartialEq)]
pub struct StrengthSession {
    /// `entered:<log id>` or `garmin:<activity id>`.
    pub id: String,
    /// `log` or `watch`.
    pub source: &'static str,
    /// The log, for a logged session.
    pub log_id: Option<String>,
    /// The recording it belongs to.
    pub recording_id: Option<String>,
    /// The activity it is part of. Its id can change from one rebuild to
    /// the next; the recording's does not.
    pub activity_id: Option<String>,
    /// The planned session it carried out.
    pub planned_id: Option<String>,
    /// `strength` or `physio`.
    pub kind: &'static str,
    /// The first set, or the recording's start.
    pub start: Timestamp,
    /// The last set.
    pub end: Option<Timestamp>,
    /// The day it counts towards, where the athlete was.
    pub local_date: jiff::civil::Date,
    /// Why it belongs to its recording, or to none.
    pub joined: String,
    /// Notes for the coach.
    pub notes: Option<String>,
    /// Images and videos attached anywhere in it.
    pub media: usize,
}

/// One set. Empty is not measured.
#[derive(Debug, Clone, PartialEq)]
pub struct StrengthSet {
    /// Its session.
    pub session_id: String,
    /// Its place in the session, from 1.
    pub position: u32,
    /// A catalog id, if known.
    pub exercise_id: Option<String>,
    /// Garmin's name for the exercise, for the watch's own sets.
    pub watch_exercise: Option<String>,
    /// `left` or `right`.
    pub side: Option<&'static str>,
    /// `warmup`, `working`, `dropset` or `failure`.
    pub kind: &'static str,
    /// When it was done or logged.
    pub at: Option<Timestamp>,
    /// The weight as entered.
    pub weight: Option<f64>,
    /// Its unit; empty for the watch's, which are in kilograms.
    pub unit: Option<&'static str>,
    /// The weight in kilograms, for calculations.
    pub weight_kg: Option<f64>,
    /// Repetitions.
    pub reps: Option<u32>,
    /// Reps in reserve.
    pub rir: Option<u8>,
    /// Seconds held.
    pub hold_s: Option<u32>,
    /// Whether the target muscle fatigued.
    pub fatigue: Option<&'static str>,
}

/// A log that counts, with the times of its sets.
struct Logged {
    id: String,
    log: StrengthLog,
    first: Timestamp,
    last: Timestamp,
}

/// Builds the catalog, planned sessions and strength sessions. Runs after
/// activities are built, since logs join their recordings.
pub(crate) fn build(raw: &Raw, records: &mut Records) {
    let catalog = catalog(raw, records);
    let mut planned = planned(raw, records);
    let logs = logs(raw, records);
    let claims = claims(&logs, records);
    let mut logged_activities = BTreeSet::new();
    for logged in &logs {
        let claim = &claims[&logged.id];
        if let Some(activity) = &claim.activity {
            logged_activities.insert(activity.clone());
        }
        session(logged, claim, &catalog, records);
        if let Some(plan) = logged
            .log
            .planned
            .as_ref()
            .and_then(|id| planned.get_mut(id))
            && plan.done_by.is_none()
        {
            plan.done_by = Some(logged.id.clone());
        }
    }
    watch_sets(raw, &catalog, &logged_activities, records);
    records.planned.extend(planned.into_values());
}

fn catalog(raw: &Raw, records: &mut Records) -> BTreeMap<String, Exercise> {
    let mut catalog = BTreeMap::new();
    for (id, value) in &raw.entered_exercises {
        match read::<Exercise>(value) {
            Ok(exercise) => {
                records.exercises.push(ExerciseRecord {
                    id: id.clone(),
                    name: exercise.name.clone(),
                    mode: mode(exercise.mode),
                    load: load(exercise.load),
                    unilateral: exercise.unilateral,
                    garmin: exercise.ids.get("garmin").cloned(),
                    retired: exercise.retired,
                });
                catalog.insert(id.clone(), exercise);
            }
            Err(_) => {
                records.cannot_read(format!("exercise:{id}"), "exercise", "not a known format");
            }
        }
    }
    catalog
}

fn planned(raw: &Raw, records: &mut Records) -> BTreeMap<String, PlannedRecord> {
    let mut planned = BTreeMap::new();
    for (id, value) in &raw.entered_planned {
        let Ok(session) = read::<PlannedSession>(value) else {
            records.cannot_read(
                format!("plan:{id}"),
                "planned_session",
                "not a known format",
            );
            continue;
        };
        if session.withdrawn {
            continue;
        }
        let exercises = session
            .exercises
            .iter()
            .map(|e| PlannedExerciseRecord {
                exercise: e.exercise.clone(),
                sets: e.sets,
                reps: e.reps,
                weight: e.weight,
                unit: e.unit.map(Unit::name),
                hold_s: e.hold_s,
            })
            .collect();
        planned.insert(
            id.clone(),
            PlannedRecord {
                id: id.clone(),
                date: session.date,
                name: session.name,
                kind: kind(session.kind),
                exercises,
                done_by: None,
            },
        );
    }
    planned
}

fn logs(raw: &Raw, records: &mut Records) -> Vec<Logged> {
    let mut logs = Vec::new();
    for (id, value) in &raw.entered_logs {
        let Ok(log) = read::<StrengthLog>(value) else {
            records.cannot_read(
                format!("entered:{id}"),
                "strength_log",
                "not a known format",
            );
            continue;
        };
        if log.withdrawn {
            continue;
        }
        let times = log
            .exercises
            .iter()
            .flat_map(|e| e.sets.iter().map(|s| s.at));
        let (Some(first), Some(last)) = (times.clone().min(), times.max()) else {
            records.cannot_read(format!("entered:{id}"), "strength_log", "it has no sets");
            continue;
        };
        logs.push(Logged {
            id: id.clone(),
            log,
            first,
            last,
        });
    }
    logs.sort_by(|a, b| (a.first, &a.id).cmp(&(b.first, &b.id)));
    logs
}

/// The activity at the time of a log's sets, when there is exactly one.
fn by_time(logged: &Logged, records: &Records, sport_of: &BTreeMap<&str, Sport>) -> Claim {
    let mut overlapping: BTreeSet<&str> = BTreeSet::new();
    for recording in &records.recordings {
        let Some(activity) = recording.activity_id.as_deref() else {
            continue;
        };
        let indoor_work = sport_of
            .get(activity)
            .is_some_and(|s| matches!(s, Sport::Strength | Sport::Mobility | Sport::Cardio));
        let end = add_seconds(recording.start, recording.elapsed_s);
        if indoor_work
            && end.is_some_and(|end| overlaps(logged.first, logged.last, recording.start, end))
        {
            overlapping.insert(activity);
        }
    }
    match overlapping.len() {
        0 => Claim {
            activity: None,
            reason: "on its own: no recording at that time".to_owned(),
            doubt: None,
        },
        1 => Claim {
            activity: overlapping.first().map(|a| (*a).to_owned()),
            reason: "same time".to_owned(),
            doubt: None,
        },
        n => Claim {
            activity: None,
            reason: "on its own".to_owned(),
            doubt: Some(format!(
                "it overlaps {n} recordings: name the right one to join it"
            )),
        },
    }
}

/// Which activity each log belongs to, and why.
struct Claim {
    activity: Option<String>,
    reason: String,
    doubt: Option<String>,
}

fn claims(logs: &[Logged], records: &Records) -> BTreeMap<String, Claim> {
    let sport_of: BTreeMap<&str, Sport> = records
        .activities
        .iter()
        .map(|a| (a.id.as_str(), a.sport))
        .collect();
    let mut claims = BTreeMap::new();
    // Logs that could belong to each activity, by their overlap alone.
    let mut wanted: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for logged in logs {
        let claim = if let Some(named) = &logged.log.recording {
            let found = records
                .recordings
                .iter()
                .find(|r| &r.id == named)
                .and_then(|r| r.activity_id.clone());
            match found {
                Some(activity) => Claim {
                    activity: Some(activity),
                    reason: "named by the athlete".to_owned(),
                    doubt: None,
                },
                None => Claim {
                    activity: None,
                    reason: "on its own".to_owned(),
                    doubt: Some(format!("the recording it names, {named}, is not known")),
                },
            }
        } else if logged.last.duration_since(logged.first) > LONGEST {
            Claim {
                activity: None,
                reason: "on its own".to_owned(),
                doubt: Some(
                    "its sets span more than 3 hours, so they were entered after the fact: \
                     name its recording to join one"
                        .to_owned(),
                ),
            }
        } else {
            let claim = by_time(logged, records, &sport_of);
            if let Some(activity) = &claim.activity {
                wanted.entry(activity.clone()).or_default().push(&logged.id);
            }
            claim
        };
        claims.insert(logged.id.clone(), claim);
    }
    // Two logs at the time of one recording: neither is guessed.
    for (activity, ids) in wanted {
        if ids.len() < 2 {
            continue;
        }
        for id in &ids {
            let others: Vec<&str> = ids.iter().filter(|o| *o != id).copied().collect();
            if let Some(claim) = claims.get_mut(*id) {
                *claim = Claim {
                    activity: None,
                    reason: "on its own".to_owned(),
                    doubt: Some(format!(
                        "{activity} is also at the time of {}: name the right recording",
                        others.join(", ")
                    )),
                };
            }
        }
    }
    claims
}

fn session(
    logged: &Logged,
    claim: &Claim,
    catalog: &BTreeMap<String, Exercise>,
    records: &mut Records,
) {
    let id = format!("entered:{}", logged.id);
    let log = &logged.log;
    let offset = Offset::from_seconds(log.utc_offset_s).unwrap_or(Offset::UTC);
    let joined_activity: Option<(String, jiff::civil::Date)> = claim
        .activity
        .as_ref()
        .and_then(|a| records.activities.iter().find(|act| &act.id == a))
        .map(|a| (a.id.clone(), a.local_date));
    let local_date = joined_activity.as_ref().map_or_else(
        || offset.to_datetime(logged.first).date(),
        |(_, date)| *date,
    );
    if joined_activity.is_none() {
        records.activities.push(Activity {
            id: id.clone(),
            sport: match log.kind {
                Kind::Strength => Sport::Strength,
                Kind::Physio => Sport::Mobility,
            },
            indoor: None,
            title: None,
            start: logged.first,
            local_date,
            utc_offset_s: offset.seconds(),
            elapsed_s: None,
            duration_s: None,
            moving_s: None,
            distance_m: None,
            climb_m: None,
            avg_hr: None,
            max_hr: None,
            avg_power_w: None,
            hr_from: None,
            power_from: None,
        });
    }
    if let Some(doubt) = &claim.doubt {
        records.doubt(&id, "recording", doubt);
    }
    let mut media = log.media.len();
    let mut position = 0;
    for logged_exercise in &log.exercises {
        media += logged_exercise.media.len();
        if !catalog.contains_key(&logged_exercise.exercise) {
            records.doubt(
                &id,
                "exercise",
                &format!("{} is not in the catalog", logged_exercise.exercise),
            );
        }
        for set in &logged_exercise.sets {
            media += set.media.len();
            position += 1;
            records
                .strength_sets
                .push(logged_set(&id, position, &logged_exercise.exercise, set));
        }
    }
    records.strength_sessions.push(StrengthSession {
        id,
        source: "log",
        log_id: Some(logged.id.clone()),
        recording_id: joined_activity.as_ref().map(|(a, _)| a.clone()),
        activity_id: joined_activity.map(|(a, _)| a),
        planned_id: log.planned.clone(),
        kind: kind(log.kind),
        start: logged.first,
        end: Some(logged.last),
        local_date,
        joined: claim.reason.clone(),
        notes: log.notes.clone(),
        media,
    });
}

fn logged_set(session: &str, position: u32, exercise: &str, set: &LoggedSet) -> StrengthSet {
    StrengthSet {
        session_id: session.to_owned(),
        position,
        exercise_id: Some(exercise.to_owned()),
        watch_exercise: None,
        side: set.side.map(side),
        kind: set_kind(set.kind),
        at: Some(set.at),
        weight: set.weight,
        unit: set.unit.map(Unit::name),
        weight_kg: set.weight.zip(set.unit).map(|(w, u)| w * u.kg()),
        reps: set.reps,
        rir: set.rir,
        hold_s: set.hold_s,
        fatigue: set.fatigue.map(fatigue),
    }
}

/// The sets a Garmin watch recorded, for strength activities nobody logged.
fn watch_sets(
    raw: &Raw,
    catalog: &BTreeMap<String, Exercise>,
    logged: &BTreeSet<String>,
    records: &mut Records,
) {
    let activity_of: BTreeMap<String, Option<String>> = records
        .recordings
        .iter()
        .map(|r| (r.id.clone(), r.activity_id.clone()))
        .collect();
    for (item, value) in &raw.garmin_exercise_sets {
        let recording = format!("garmin:{item}");
        let Some(Some(activity)) = activity_of.get(&recording) else {
            continue;
        };
        if logged.contains(activity) {
            continue;
        }
        let Some(found) = records.activities.iter().find(|a| &a.id == activity) else {
            continue;
        };
        let (start, local_date) = (found.start, found.local_date);
        let Some(sets) = value["exerciseSets"].as_array() else {
            continue;
        };
        let mut added = Vec::new();
        let active = sets.iter().filter(|s| s["setType"] == "ACTIVE");
        for (position, set) in (1..).zip(active) {
            let first = &set["exercises"][0];
            let watch_exercise = first["category"].as_str().map(|category| {
                first["name"]
                    .as_str()
                    .map_or_else(|| category.to_owned(), |name| format!("{category}/{name}"))
            });
            let weight_kg = positive(&set["weight"]).map(|grams| grams / 1000.0);
            added.push(StrengthSet {
                session_id: recording.clone(),
                position,
                exercise_id: watch_exercise
                    .as_deref()
                    .and_then(|name| from_garmin(name, catalog)),
                watch_exercise,
                side: None,
                kind: "working",
                at: set["startTime"]
                    .as_str()
                    .and_then(|t| t.parse::<jiff::civil::DateTime>().ok())
                    .and_then(|t| Offset::UTC.to_timestamp(t).ok()),
                weight: weight_kg,
                unit: None,
                weight_kg,
                reps: set["repetitionCount"]
                    .as_u64()
                    .filter(|r| *r > 0)
                    .and_then(|r| u32::try_from(r).ok()),
                rir: None,
                hold_s: None,
                fatigue: None,
            });
        }
        if added.is_empty() {
            continue;
        }
        let end = added.iter().filter_map(|s| s.at).max();
        records.strength_sets.extend(added);
        records.strength_sessions.push(StrengthSession {
            id: recording.clone(),
            source: "watch",
            log_id: None,
            recording_id: Some(recording),
            activity_id: Some(activity.clone()),
            planned_id: None,
            kind: "strength",
            start,
            end,
            local_date,
            joined: "recorded by the watch".to_owned(),
            notes: None,
            media: 0,
        });
    }
}

/// The catalog entry Garmin's name stands for, when exactly one does.
fn from_garmin(name: &str, catalog: &BTreeMap<String, Exercise>) -> Option<String> {
    let mut found = catalog
        .iter()
        .filter(|(_, e)| e.ids.get("garmin").is_some_and(|g| g == name))
        .map(|(id, _)| id);
    let first = found.next()?;
    found.next().is_none().then(|| first.clone())
}

fn overlaps(first: Timestamp, last: Timestamp, start: Timestamp, end: Timestamp) -> bool {
    let (Ok(from), Ok(to)) = (start.checked_sub(SLACK), end.checked_add(SLACK)) else {
        return false;
    };
    first <= to && last >= from
}

fn add_seconds(start: Timestamp, seconds: f64) -> Option<Timestamp> {
    SignedDuration::try_from_secs_f64(seconds)
        .ok()
        .and_then(|d| start.checked_add(d).ok())
}

const fn mode(mode: Mode) -> &'static str {
    match mode {
        Mode::Reps => "reps",
        Mode::Hold => "hold",
        Mode::ToFatigue => "to_fatigue",
    }
}

const fn load(load: Load) -> &'static str {
    match load {
        Load::PerHand => "per_hand",
        Load::Total => "total",
        Load::BodyweightPlus => "bodyweight_plus",
        Load::None => "none",
    }
}

const fn kind(kind: Kind) -> &'static str {
    match kind {
        Kind::Strength => "strength",
        Kind::Physio => "physio",
    }
}

const fn side(side: Side) -> &'static str {
    match side {
        Side::Left => "left",
        Side::Right => "right",
    }
}

const fn set_kind(kind: SetKind) -> &'static str {
    match kind {
        SetKind::Warmup => "warmup",
        SetKind::Working => "working",
        SetKind::Dropset => "dropset",
        SetKind::Failure => "failure",
    }
}

const fn fatigue(fatigue: Fatigue) -> &'static str {
    match fatigue {
        Fatigue::None => "none",
        Fatigue::Some => "some",
        Fatigue::Fatigued => "fatigued",
        Fatigue::FormLost => "form_lost",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlap_allows_a_little_slack_and_no_more() {
        let t = |s: &str| s.parse::<Timestamp>().unwrap();
        let (start, end) = (t("2030-03-04T18:00:00Z"), t("2030-03-04T19:00:00Z"));
        assert!(overlaps(
            t("2030-03-04T19:04:00Z"),
            t("2030-03-04T19:10:00Z"),
            start,
            end
        ));
        assert!(!overlaps(
            t("2030-03-04T19:06:00Z"),
            t("2030-03-04T19:10:00Z"),
            start,
            end
        ));
        assert!(overlaps(
            t("2030-03-04T17:30:00Z"),
            t("2030-03-04T17:56:00Z"),
            start,
            end
        ));
    }
}
