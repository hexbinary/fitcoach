//! What was measured during a session, moment by moment (ADR-0014).

use std::collections::BTreeMap;

use serde_json::Value;

use crate::fit::{self, Fields};
use crate::json::positive;

/// The longest a sample counts for, in seconds.
pub const LONGEST: f64 = 30.0;

/// One moment. `None` is not measured.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Sample {
    /// When, in Unix seconds.
    pub at: i64,
    /// The time it counts for: until the next one or a pause.
    pub seconds: f64,
    /// Heart rate.
    pub hr: Option<f64>,
    /// Metres a second.
    pub speed: Option<f64>,
    /// Watts.
    pub power: Option<f64>,
    /// Steps a minute on foot, turns of the pedals on a bike.
    pub cadence: Option<f64>,
    /// Metres above the sea.
    pub altitude: Option<f64>,
    /// Metres since the start.
    pub distance: Option<f64>,
    /// The left foot's share of the time on the ground, in percent.
    pub left_pct: Option<f64>,
    /// Milliseconds a foot is on the ground.
    pub contact_ms: Option<f64>,
    /// Up and down with each step, in millimetres.
    pub bounce_mm: Option<f64>,
    /// The length of a step, in millimetres.
    pub step_mm: Option<f64>,
    /// The bike's resistance, in percent.
    pub resistance: Option<f64>,
}

/// The samples of a Garmin FIT file. On foot, the file counts the steps of
/// one leg.
///
/// # Errors
///
/// Why it cannot be read as one.
pub fn from_fit(file: &[u8], on_foot: bool) -> Result<Vec<Sample>, &'static str> {
    let fit = fit::read(file)?;
    let mut by_time: BTreeMap<i64, Fields> = BTreeMap::new();
    for (at, fields) in fit.records {
        // Two of one second: each can have what the other lacks.
        by_time.entry(at).or_default().extend(fields);
    }
    let samples = by_time.iter().map(|(at, fields)| {
        let field = |number: u8| fields.get(&number).copied().map(f64::from);
        let above_zero = |number: u8| field(number).filter(|n| *n > 0.0);
        let cadence = field(4).map(|n| n + field(53).unwrap_or(0.0) / 128.0);
        Sample {
            at: *at,
            seconds: 0.0,
            hr: above_zero(3),
            // The second of each pair is the older, coarser field.
            speed: field(73).or_else(|| field(6)).map(|n| n / 1000.0),
            power: field(7),
            cadence: cadence.map(|n| if on_foot { n * 2.0 } else { n }),
            altitude: field(78).or_else(|| field(2)).map(|n| n / 5.0 - 500.0),
            distance: field(5).map(|n| n / 100.0),
            left_pct: above_zero(84).map(|n| n / 100.0),
            contact_ms: above_zero(41).map(|n| n / 10.0),
            bounce_mm: above_zero(39).map(|n| n / 10.0),
            step_mm: above_zero(85).map(|n| n / 10.0),
            resistance: None,
        }
    });
    Ok(timed(samples.collect(), &fit.stops))
}

/// The samples of a Peloton workout.
#[must_use]
pub fn from_peloton(workout: &Value, graph: &Value) -> Vec<Sample> {
    let (Some(start), Some(times)) = (
        workout["start_time"].as_i64(),
        graph["seconds_since_pedaling_start"].as_array(),
    ) else {
        return Vec::new();
    };
    let values = |slug: &str| {
        let metrics = graph["metrics"].as_array()?;
        let metric = metrics.iter().find(|m| m["slug"] == slug)?;
        // Speed is in the athlete's unit, and simulated: left out.
        metric["values"].as_array()
    };
    let at = |values: Option<&Vec<Value>>, place: usize| values?.get(place)?.as_f64();
    let (hr, power) = (values("heart_rate"), values("output"));
    let (cadence, resistance) = (values("cadence"), values("resistance"));
    let samples = times.iter().enumerate().filter_map(|(place, second)| {
        Some(Sample {
            at: start.checked_add(second.as_i64()?)?,
            hr: hr.and_then(|hr| positive(hr.get(place)?)),
            power: at(power, place),
            cadence: at(cadence, place),
            resistance: at(resistance, place),
            ..Sample::default()
        })
    });
    timed(samples.collect(), &[])
}

/// Adds what the bike measured to the watch's samples, by time.
pub fn add_bike(watch: &mut [Sample], bike: &[Sample]) {
    let by_time: BTreeMap<i64, &Sample> = bike.iter().map(|sample| (sample.at, sample)).collect();
    for sample in watch {
        let nearest = by_time.range(sample.at - 2..=sample.at).next_back();
        if let Some((_, bike)) = nearest {
            sample.hr = sample.hr.or(bike.hr);
            sample.power = bike.power.or(sample.power);
            sample.cadence = bike.cadence.or(sample.cadence);
            sample.resistance = bike.resistance;
        }
    }
}

/// Gives each sample the time until the next one or a stop of the timer.
fn timed(mut samples: Vec<Sample>, stops: &[i64]) -> Vec<Sample> {
    samples.sort_by_key(|sample| sample.at);
    let mut stops = stops.to_vec();
    stops.sort_unstable();
    let nexts: Vec<i64> = samples.iter().skip(1).map(|sample| sample.at).collect();
    for (place, sample) in samples.iter_mut().enumerate() {
        // After the last one, one second.
        let next = nexts.get(place).copied().unwrap_or(sample.at + 1);
        let stop = stops.get(stops.partition_point(|stop| *stop < sample.at));
        let end = stop.map_or(next, |stop| next.min(*stop));
        sample.seconds = seconds(end - sample.at).clamp(0.0, LONGEST);
    }
    samples
}

#[allow(clippy::cast_precision_loss, reason = "seconds within one session")]
pub(crate) const fn seconds(number: i64) -> f64 {
    number as f64
}
