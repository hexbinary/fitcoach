//! Pace or power at the same heart rate, from session to session (ADR-0014).

use jiff::civil::Date;

use crate::samples::Sample;
use crate::session::{Band, average, is_running, stretches, time};
use crate::weeks::days_later;

/// Flat ground: at most this steep, in percent.
pub const FLAT: f64 = 3.0;
/// The least time in the range that says something, in seconds.
pub const LEAST: f64 = 300.0;
/// Its least share of the session.
pub const LEAST_SHARE: f64 = 0.1;
/// The least average stretch in the range, in seconds. On foot only: there,
/// short stretches mean running and walking in turns.
pub const LEAST_STRETCH: f64 = 60.0;
/// The days of one period, and the fewest sessions in it.
pub const PERIOD: (i64, usize) = (28, 3);
/// Steepness is measured over this many metres before and after.
const HALF_WINDOW: f64 = 25.0;
/// Slower than this is standing still, in metres a second.
const STANDING: f64 = 0.5;

/// What the heart rate is compared with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    /// Speed on flat ground, for runs and walks.
    Speed {
        /// Whether it was indoors, where no height is measured.
        indoor: bool,
    },
    /// Watts, for rides.
    Power,
}

/// One session at the chosen heart rate.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Effort {
    /// The time that counted, in seconds.
    pub seconds: f64,
    /// The average length of a stretch in it, in seconds.
    pub stretch: f64,
    /// Metres a second, or watts. `None` when no time counted.
    pub output: Option<f64>,
    /// The share of that time that was run, not walked, in percent.
    pub run_pct: Option<f64>,
    /// Whether there is enough of it, in one piece, to compare.
    pub comparable: bool,
}

/// How steep it is at each sample, in percent. `None` is unknown.
fn steepness(samples: &[Sample]) -> Vec<Option<f64>> {
    let (mut from, mut to) = (0, 0);
    let point = |place: usize| {
        let sample = samples.get(place)?;
        Some((sample.distance?, sample.altitude?))
    };
    let mut steepness = Vec::with_capacity(samples.len());
    for sample in samples {
        let Some(here) = sample.distance else {
            steepness.push(None);
            continue;
        };
        let far = |place: usize| samples.get(place).and_then(|s| s.distance);
        while far(from).is_none_or(|d| d < here - HALF_WINDOW) && from < samples.len() {
            from += 1;
        }
        while to + 1 < samples.len() && far(to).is_none_or(|d| d < here + HALF_WINDOW) {
            to += 1;
        }
        steepness.push(point(from).zip(point(to)).and_then(|(a, b)| {
            let along = b.0 - a.0;
            (along >= HALF_WINDOW).then_some((b.1 - a.1) / along * 100.0)
        }));
    }
    steepness
}

/// Measures one session at a heart rate in `band`.
#[must_use]
pub fn effort(samples: &[Sample], band: Band, output: Output) -> Effort {
    let counted: Vec<Sample> = match output {
        Output::Power => samples
            .iter()
            .filter(|s| s.hr.is_some_and(|hr| band.has(hr)) && s.power.is_some())
            .copied()
            .collect(),
        Output::Speed { indoor } => samples
            .iter()
            .zip(steepness(samples))
            .filter(|(s, steep)| {
                let flat = steep.map_or(indoor, |steep| steep.abs() <= FLAT);
                let moving = s.speed.is_some_and(|speed| speed > STANDING);
                s.hr.is_some_and(|hr| band.has(hr)) && moving && flat
            })
            .map(|(sample, _)| *sample)
            .collect(),
    };
    let all = |_: &Sample| true;
    let seconds = time(&counted, all);
    let count = stretches(&counted, all).len();
    let stretch = u32::try_from(count).map_or(0.0, |n| seconds / f64::from(n.max(1)));
    let on_foot = matches!(output, Output::Speed { .. });
    Effort {
        seconds,
        stretch,
        output: average(&counted, |s| if on_foot { s.speed } else { s.power }),
        run_pct: average(&counted, |s| {
            is_running(s).map(|running| if running { 100.0 } else { 0.0 })
        })
        .filter(|_| on_foot),
        comparable: seconds >= LEAST
            && seconds >= LEAST_SHARE * time(samples, all)
            && (!on_foot || stretch >= LEAST_STRETCH),
    }
}

/// The comparable sessions of one period.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Period {
    /// Its first day.
    pub from: Date,
    /// Its last day.
    pub to: Date,
    /// How many there are.
    pub sessions: usize,
    /// The median of their output. `None` when there are too few.
    pub median: Option<f64>,
}

/// The last 28 days up to `day`, and the 28 before. `found` has the output of
/// each comparable session.
#[must_use]
pub fn periods(found: &[(Date, f64)], day: Date) -> [Period; 2] {
    [0, 1].map(|back| {
        let to = days_later(day, -PERIOD.0 * back);
        let from = days_later(to, 1 - PERIOD.0);
        let within = found.iter().filter(|(date, _)| (from..=to).contains(date));
        let mut values: Vec<f64> = within.map(|(_, output)| *output).collect();
        values.sort_by(f64::total_cmp);
        Period {
            from,
            to,
            sessions: values.len(),
            median: crate::recovery::median(&values).filter(|_| values.len() >= PERIOD.1),
        }
    })
}
