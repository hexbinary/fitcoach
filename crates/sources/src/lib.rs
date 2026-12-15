//! Brings a person's Garmin and Peloton data into the raw store (ADR-0002).
//!
//! The first sync fetches all history and later ones only what is new or
//! may have changed: both are the same code. What is missing is worked out
//! from the raw store itself, so a sync can stop anywhere and the next one
//! carries on. Reads only: nothing here writes to Garmin or Peloton, and
//! nothing here can log in.

mod garmin;
mod peloton;
mod run;
mod session;

pub use garmin::{Garmin, GarminAsk, sync as sync_garmin};
pub use peloton::{Peloton, PelotonAsk, sync as sync_peloton};
pub use run::{Options, Outcome, Problem, ReadError, Report};
pub use session::{SessionError, garmin as garmin_session, peloton as peloton_session};
