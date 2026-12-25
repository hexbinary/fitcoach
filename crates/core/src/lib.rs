//! What fitcoach works out from the original data.
//!
//! Pure functions: the same input always gives the same answer. This crate
//! does not read files, the network or the clock. [`clean`] turns what
//! Garmin and Peloton said into one list of what happened (ADR-0003).
//! [`check`] decides whether entered data makes sense (ADR-0004). [`weeks`]
//! adds up the training and [`gaps`] finds where it stopped, and
//! [`recovery`] compares the last nights with the usual ones (ADR-0009).
//! [`session`] looks inside one session, [`effort`] compares sessions at the
//! same heart rate and [`body`] averages weight and steps (ADR-0014).
//! [`library`] cuts documents into passages and asks for them by their words
//! (ADR-0010), and [`results`] compares and converts laboratory results
//! (ADR-0011).

pub mod body;
pub mod check;
mod days;
pub mod effort;
mod fit;
pub mod gaps;
mod garmin;
mod json;
pub mod library;
mod merge;
pub mod next;
mod peloton;
mod records;
pub mod recovery;
pub mod results;
pub mod samples;
pub mod session;
mod sport;
mod strength;
pub mod threshold;
pub mod watch;
pub mod weeks;

pub use garmin::suggestions as garmin_suggestions;
pub use records::{Activity, Day, Issue, Raw, RawItem, Recording, Records, Sleep, WeighIn};
pub use sport::Sport;
pub use strength::{
    ExerciseRecord, PlannedExerciseRecord, PlannedRecord, StrengthSession, StrengthSet,
};

/// Raised whenever the same original data would give other records.
pub const RULES: i64 = 4;

/// Turns original data into clean records, in a fixed order.
#[must_use]
pub fn clean(raw: &Raw) -> Records {
    let mut records = Records::default();
    let mut sessions = garmin::sessions(raw, &mut records);
    sessions.extend(peloton::sessions(raw, &mut records));
    merge::merge(sessions, &mut records);
    strength::build(raw, &mut records);
    days::days(raw, &mut records);
    days::weigh_ins(raw, &mut records);
    records.sort();
    records
}
