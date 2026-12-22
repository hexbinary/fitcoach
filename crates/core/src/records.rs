//! The records themselves, and the original data they are made from.

use jiff::Timestamp;
use jiff::civil::Date;
use serde_json::Value;

use crate::Sport;
use crate::strength::{ExerciseRecord, PlannedRecord, StrengthSession, StrengthSet};

/// One original answer: the source's own id or date, and what it said.
pub type RawItem = (String, Value);

/// The latest original answers, by kind.
#[derive(Clone, Default)]
pub struct Raw {
    /// Garmin `activity`, by activity id.
    pub garmin_activities: Vec<RawItem>,
    /// Garmin `daily_summary`, by date.
    pub garmin_days: Vec<RawItem>,
    /// Garmin `sleep`, by date.
    pub garmin_sleep: Vec<RawItem>,
    /// Garmin `hrv`, by date.
    pub garmin_hrv: Vec<RawItem>,
    /// Garmin `weigh_ins_month`, by month.
    pub garmin_weigh_ins: Vec<RawItem>,
    /// Peloton `workout`, by workout id.
    pub peloton_workouts: Vec<RawItem>,
    /// Peloton `performance_graph`, by workout id.
    pub peloton_graphs: Vec<RawItem>,
    /// Garmin `exercise_sets`, by activity id.
    pub garmin_exercise_sets: Vec<RawItem>,
    /// Entered `exercise`, by id.
    pub entered_exercises: Vec<RawItem>,
    /// Entered `planned_session`, by id.
    pub entered_planned: Vec<RawItem>,
    /// Entered `strength_log`, by id.
    pub entered_logs: Vec<RawItem>,
}

/// Says nothing of what is in it: `Debug` output ends up in logs.
impl std::fmt::Debug for Raw {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Raw").finish_non_exhaustive()
    }
}

/// Everything rebuilt from the original data.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Records {
    /// Real sessions, oldest first.
    pub activities: Vec<Activity>,
    /// What recorded them, oldest first.
    pub recordings: Vec<Recording>,
    /// Days, oldest first.
    pub days: Vec<Day>,
    /// Weight measurements, oldest first.
    pub weigh_ins: Vec<WeighIn>,
    /// The exercise catalog, by id.
    pub exercises: Vec<ExerciseRecord>,
    /// Planned sessions, by date.
    pub planned: Vec<PlannedRecord>,
    /// Strength and physio sessions, oldest first.
    pub strength_sessions: Vec<StrengthSession>,
    /// Their sets, by session and position.
    pub strength_sets: Vec<StrengthSet>,
    /// What is doubtful.
    pub issues: Vec<Issue>,
    /// Original data that could not be read: what, and why. Also in
    /// [`Records::issues`].
    pub unreadable: Vec<(String, &'static str)>,
}

impl Records {
    pub(crate) fn doubt(&mut self, about: impl Into<String>, field: &str, reason: &str) {
        self.issues.push(Issue {
            about: about.into(),
            field: field.to_owned(),
            reason: reason.to_owned(),
        });
    }

    pub(crate) fn cannot_read(&mut self, about: String, field: &str, why: &'static str) {
        self.doubt(about.clone(), field, &format!("unreadable: {why}"));
        self.unreadable.push((about, why));
    }

    pub(crate) fn sort(&mut self) {
        self.activities
            .sort_by(|a, b| (a.start, &a.id).cmp(&(b.start, &b.id)));
        self.recordings
            .sort_by(|a, b| (a.start, &a.id).cmp(&(b.start, &b.id)));
        self.weigh_ins
            .sort_by(|a, b| (a.date, &a.id).cmp(&(b.date, &b.id)));
        self.exercises.sort_by(|a, b| a.id.cmp(&b.id));
        self.planned
            .sort_by(|a, b| (a.date, &a.id).cmp(&(b.date, &b.id)));
        self.strength_sessions
            .sort_by(|a, b| (a.start, &a.id).cmp(&(b.start, &b.id)));
        self.strength_sets
            .sort_by(|a, b| (&a.session_id, a.position).cmp(&(&b.session_id, b.position)));
        self.issues.sort();
        self.issues.dedup();
        self.unreadable.sort();
    }
}

/// One real session, whatever recorded it.
#[derive(Debug, Clone, PartialEq)]
pub struct Activity {
    /// The id of its main recording.
    pub id: String,
    /// What was done.
    pub sport: Sport,
    /// Whether it was indoors, if known.
    pub indoor: Option<bool>,
    /// The source's title.
    pub title: Option<String>,
    /// When it started.
    pub start: Timestamp,
    /// The day it counts towards, where the athlete was.
    pub local_date: Date,
    /// Local time minus UTC, in seconds.
    pub utc_offset_s: i32,
    /// From start to end, with pauses. Unknown for a session logged
    /// without a watch.
    pub elapsed_s: Option<f64>,
    /// While the recording ran: the training time. Unknown for a session
    /// logged without a watch.
    pub duration_s: Option<f64>,
    /// While moving.
    pub moving_s: Option<f64>,
    /// Metres. A Peloton's is simulated.
    pub distance_m: Option<f64>,
    /// Metres climbed. Unknown for skiing with lifts.
    pub climb_m: Option<f64>,
    /// Average heart rate.
    pub avg_hr: Option<f64>,
    /// Highest heart rate.
    pub max_hr: Option<f64>,
    /// Average power in watts.
    pub avg_power_w: Option<f64>,
    /// The recording the heart rate is from.
    pub hr_from: Option<String>,
    /// The recording the power is from.
    pub power_from: Option<String>,
}

/// One Garmin activity or Peloton workout.
#[derive(Debug, Clone, PartialEq)]
pub struct Recording {
    /// `garmin:` or `peloton:` and the source's own id. Never changes.
    pub id: String,
    /// The session it recorded. `None` for a total of other
    /// recordings, and for one without any time.
    pub activity_id: Option<String>,
    /// `garmin` or `peloton`.
    pub source: &'static str,
    /// The source's own name for the sport.
    pub source_sport: String,
    /// When it started.
    pub start: Timestamp,
    /// From start to end, with pauses.
    pub elapsed_s: f64,
    /// Why it belongs to that activity, or to none.
    pub match_reason: String,
}

/// One date Garmin was asked about. Empty means unknown.
#[derive(Debug, Clone, PartialEq)]
pub struct Day {
    /// The date. Sleep belongs to the day it ended.
    pub date: Date,
    /// Whether a watch recorded anything that day.
    pub has_watch_data: bool,
    /// Steps.
    pub steps: Option<i64>,
    /// Resting heart rate.
    pub resting_hr: Option<i64>,
    /// Last night's average heart rate variability, in milliseconds.
    pub hrv_ms: Option<f64>,
    /// Last night's sleep.
    pub sleep: Option<Sleep>,
}

/// One night.
#[derive(Debug, Clone, PartialEq)]
pub struct Sleep {
    /// When it began.
    pub start: Option<Timestamp>,
    /// When it ended.
    pub end: Option<Timestamp>,
    /// Seconds asleep.
    pub total_s: i64,
    /// Seconds in deep sleep.
    pub deep_s: Option<i64>,
    /// Seconds in light sleep.
    pub light_s: Option<i64>,
    /// Seconds in REM sleep. Older watches cannot tell.
    pub rem_s: Option<i64>,
    /// Seconds awake in between.
    pub awake_s: Option<i64>,
}

/// One weight measurement.
#[derive(Debug, Clone, PartialEq)]
pub struct WeighIn {
    /// `garmin:` and Garmin's own id.
    pub id: String,
    /// The date it counts towards.
    pub date: Date,
    /// The moment, if known.
    pub measured: Option<Timestamp>,
    /// Kilograms.
    pub weight_kg: f64,
    /// Body fat, in percent.
    pub body_fat_pct: Option<f64>,
    /// How it was entered, such as `index_scale`: Garmin's name for it.
    pub method: String,
}

/// Something doubtful, kept visible.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Issue {
    /// The id of an activity, recording or weigh-in, or a date.
    pub about: String,
    /// Which value.
    pub field: String,
    /// Why.
    pub reason: String,
}
