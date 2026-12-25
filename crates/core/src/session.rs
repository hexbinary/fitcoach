//! One session in detail (ADR-0014). Only numbers, no judgement.

use serde_json::Value;

use crate::samples::{Sample, seconds};

/// From this many steps a minute on, it is running.
pub const RUNNING: f64 = 140.0;
/// A shorter stretch of running or walking joins the one before.
pub const SHORTEST_BOUT: f64 = 15.0;
/// Climbing smaller than this is noise, in metres.
const CLIMB_NOISE: f64 = 3.0;
/// A stretch in a heart-rate range may leave it for this long.
pub(crate) const SLACK: f64 = 10.0;

/// A range of heart rates, both ends included.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Band {
    /// The lowest in it.
    pub low: f64,
    /// The highest in it.
    pub high: f64,
}

impl Band {
    pub(crate) fn has(self, hr: f64) -> bool {
        (self.low..=self.high).contains(&hr)
    }
}

/// What a part of a session was like: averages over time. `None` is not
/// measured.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[allow(missing_docs, reason = "the same as in `Sample`")]
pub struct Part {
    /// Seconds after the start of the session, pauses included.
    pub from: f64,
    /// The time it took, without pauses.
    pub seconds: f64,
    pub hr: Option<f64>,
    pub max_hr: Option<f64>,
    pub speed: Option<f64>,
    pub power: Option<f64>,
    pub cadence: Option<f64>,
    /// Metres climbed.
    pub climb: Option<f64>,
    pub left_pct: Option<f64>,
    pub contact_ms: Option<f64>,
    pub bounce_mm: Option<f64>,
    pub step_mm: Option<f64>,
    pub resistance: Option<f64>,
}

/// The average over time of those that have a value.
pub(crate) fn average<'a>(
    samples: impl IntoIterator<Item = &'a Sample>,
    value: impl Fn(&Sample) -> Option<f64>,
) -> Option<f64> {
    let (mut sum, mut time) = (0.0, 0.0);
    for sample in samples {
        if let Some(value) = value(sample) {
            sum += value * sample.seconds;
            time += sample.seconds;
        }
    }
    (time > 0.0).then_some(sum / time)
}

/// The time of the samples that count, in seconds.
#[must_use]
pub fn time(samples: &[Sample], counts: impl Fn(&Sample) -> bool) -> f64 {
    let counted = samples.iter().filter(|sample| counts(sample));
    // Not `sum`, which gives -0 for nothing.
    counted.fold(0.0, |sum, sample| sum + sample.seconds)
}

/// Describes some samples of a session that began at `start`.
#[must_use]
pub fn part(samples: &[Sample], start: i64) -> Part {
    let mean = |value: fn(&Sample) -> Option<f64>| average(samples, value);
    let highest = samples.iter().filter_map(|sample| sample.hr);
    Part {
        from: samples.first().map_or(0.0, |s| seconds(s.at - start)),
        seconds: time(samples, |_| true),
        hr: mean(|s| s.hr),
        max_hr: highest.max_by(f64::total_cmp),
        speed: mean(|s| s.speed),
        power: mean(|s| s.power),
        cadence: mean(|s| s.cadence),
        climb: climb(samples),
        left_pct: mean(|s| s.left_pct),
        contact_ms: mean(|s| s.contact_ms),
        bounce_mm: mean(|s| s.bounce_mm),
        step_mm: mean(|s| s.step_mm),
        resistance: mean(|s| s.resistance),
    }
}

fn climb(samples: &[Sample]) -> Option<f64> {
    let mut heights = samples.iter().filter_map(|sample| sample.altitude);
    let mut lowest = heights.next()?;
    let mut climbed = 0.0;
    for height in heights {
        if height > lowest + CLIMB_NOISE {
            climbed += height - lowest;
            lowest = height;
        } else {
            lowest = lowest.min(height);
        }
    }
    Some(climbed)
}

/// The session cut in three, each a third of its time. `None` when it is
/// shorter than ten minutes.
#[must_use]
pub fn thirds(samples: &[Sample]) -> Option<[Part; 3]> {
    let start = samples.first()?.at;
    let total = time(samples, |_| true);
    if total < 600.0 {
        return None;
    }
    let ends = [total / 3.0, total * 2.0 / 3.0].map(|end| {
        let mut passed = 0.0;
        samples
            .iter()
            .position(|sample| {
                passed += sample.seconds;
                passed > end
            })
            .unwrap_or(samples.len())
    });
    let [first, second] = ends;
    Some([
        part(samples.get(..first)?, start),
        part(samples.get(first..second)?, start),
        part(samples.get(second..)?, start),
    ])
}

/// How much more, in percent, each heartbeat gave in `last` than in
/// `first`: watts when `by_power`, otherwise speed.
#[must_use]
pub fn per_beat_change(first: &Part, last: &Part, by_power: bool) -> Option<f64> {
    let per_beat = |part: &Part| {
        let output = if by_power { part.power } else { part.speed };
        output
            .filter(|n| *n > 0.0)
            .zip(part.hr)
            .map(|(o, hr)| o / hr)
    };
    let first = per_beat(first)?;
    Some((per_beat(last)? / first - 1.0) * 100.0)
}

/// Time in and around a heart-rate range, in seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
#[allow(missing_docs, reason = "they say what they are")]
pub struct InBand {
    pub below: f64,
    pub inside: f64,
    pub above: f64,
    /// The longest stretch above it. Up to ten seconds back in the range
    /// do not end one.
    pub longest_above: f64,
}

/// Where the heart rate was. Moments without one are in none of the parts.
#[must_use]
pub fn in_band(samples: &[Sample], band: Band) -> InBand {
    let when = |test: &dyn Fn(f64) -> bool| time(samples, |s| s.hr.is_some_and(test));
    let above = |sample: &Sample| sample.hr.is_some_and(|hr| hr > band.high);
    let longest = stretches(samples, above).into_iter().max_by(f64::total_cmp);
    InBand {
        below: when(&|hr| hr < band.low),
        inside: when(&|hr| band.has(hr)),
        above: when(&|hr| hr > band.high),
        longest_above: longest.unwrap_or(0.0),
    }
}

/// The time of each stretch of samples that count, without the short breaks
/// in it.
pub(crate) fn stretches(samples: &[Sample], counts: impl Fn(&Sample) -> bool) -> Vec<f64> {
    let mut found: Vec<f64> = Vec::new();
    let mut ended = f64::NEG_INFINITY;
    let start = samples.first().map_or(0, |sample| sample.at);
    for sample in samples.iter().filter(|sample| counts(sample)) {
        let from = seconds(sample.at - start);
        match found.last_mut() {
            Some(last) if from - ended <= SLACK => *last += sample.seconds,
            _ => found.push(sample.seconds),
        }
        ended = from + sample.seconds;
    }
    found
}

/// A stretch of running, or of walking or standing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bout {
    /// Whether it is running.
    pub running: bool,
    /// What it was like.
    pub part: Part,
}

/// Whether a moment is running. `None` without a cadence.
#[must_use]
pub fn is_running(sample: &Sample) -> Option<bool> {
    sample.cadence.map(|steps| steps >= RUNNING)
}

/// Cuts a run into running and walking. Empty when the steps were not
/// measured for at least nine tenths of it.
#[must_use]
pub fn bouts(samples: &[Sample]) -> Vec<Bout> {
    let known = time(samples, |s| s.cadence.is_some());
    let Some(start) = samples.first().map(|sample| sample.at) else {
        return Vec::new();
    };
    if known < 0.9 * time(samples, |_| true) {
        return Vec::new();
    }
    // Where each stretch starts and ends, in samples.
    let mut found: Vec<(bool, usize, usize)> = Vec::new();
    for (place, sample) in samples.iter().enumerate() {
        let before = found.last().map(|(running, ..)| *running);
        let running = is_running(sample).or(before).unwrap_or(false);
        match found.last_mut() {
            Some(last) if last.0 == running => last.2 = place + 1,
            _ => found.push((running, place, place + 1)),
        }
    }
    let long = |from: usize, to: usize| {
        let cut = samples.get(from..to).unwrap_or_default();
        time(cut, |_| true) >= SHORTEST_BOUT
    };
    let mut kept: Vec<(bool, usize, usize)> = Vec::new();
    for (running, from, to) in found {
        match kept.last_mut() {
            Some(last) if last.0 == running || !long(from, to) => last.2 = to,
            // A short start takes the kind of what follows it.
            Some(last) if !long(last.1, last.2) => *last = (running, last.1, to),
            _ => kept.push((running, from, to)),
        }
    }
    kept.into_iter()
        .filter_map(|(running, from, to)| {
            let part = part(samples.get(from..to)?, start);
            Some(Bout { running, part })
        })
        .collect()
}

/// One lap of a Garmin activity.
#[derive(Debug, Clone, PartialEq)]
pub struct Lap {
    /// The workout step's kind, such as `warmup`, if there was one.
    pub step: Option<String>,
    /// Metres.
    pub distance: Option<f64>,
    /// What it was like. Its climbing is Garmin's.
    pub part: Part,
}

/// The laps in Garmin's `activity_splits`. A session of one lap has none
/// worth telling.
#[must_use]
pub fn laps(splits: &Value, on_foot: bool) -> Vec<Lap> {
    let found = splits["lapDTOs"].as_array().map_or(&[][..], Vec::as_slice);
    if found.len() < 2 {
        return Vec::new();
    }
    let mut from = 0.0;
    found
        .iter()
        .map(|lap| {
            let number = |field: &str| lap[field].as_f64().filter(|n| n.is_finite());
            let above_zero = |field: &str| number(field).filter(|n| *n > 0.0);
            let time = number("duration").unwrap_or(0.0);
            let distance = above_zero("distance");
            let began = from;
            from += number("elapsedDuration").unwrap_or(time).max(time);
            let cadence = if on_foot {
                "averageRunCadence"
            } else {
                "averageBikeCadence"
            };
            Lap {
                step: lap["intensityType"].as_str().map(str::to_lowercase),
                distance,
                part: Part {
                    from: began,
                    seconds: time,
                    hr: above_zero("averageHR"),
                    max_hr: above_zero("maxHR"),
                    speed: distance.filter(|_| time > 0.0).map(|metres| metres / time),
                    power: above_zero("averagePower"),
                    cadence: above_zero(cadence),
                    climb: number("elevationGain"),
                    ..Part::default()
                },
            }
        })
        .collect()
}

/// A stretch of a Peloton class with one target, and what was done in it.
#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    /// Seconds after the start of the ride.
    pub from: f64,
    /// Until when.
    pub to: f64,
    /// Each measure.
    pub targets: Vec<Target>,
}

/// One measure of a block.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    /// `cadence` or `resistance`.
    pub measure: String,
    /// The class's range.
    pub range: Band,
    /// The average that was done.
    pub done: Option<f64>,
}

/// A ride next to its class.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Class {
    /// For each measure, the percentage of its time that was in the range.
    pub in_range: Vec<(String, f64)>,
    /// The blocks, in order.
    pub blocks: Vec<Block>,
}

/// Whether a Peloton class came with targets, of any kind.
#[must_use]
pub fn has_targets(graph: &Value) -> bool {
    let targets = &graph["target_metrics_performance_data"]["target_metrics"];
    targets
        .as_array()
        .is_some_and(|targets| !targets.is_empty())
}

/// Compares a Peloton ride with its class. `None` for a class without
/// targets, or a ride without cadence and resistance.
#[must_use]
pub fn class(workout: &Value, graph: &Value, samples: &[Sample]) -> Option<Class> {
    let start = workout["start_time"].as_i64()?;
    let targets = graph["target_metrics_performance_data"]["target_metrics"].as_array()?;
    // The class starts with a lead-in, during which nobody pedals yet.
    let lead_in = workout["ride"]["pedaling_start_offset"]
        .as_i64()
        .or_else(|| targets.first()?["offsets"]["start"].as_i64())?;
    let measured = |measure: &str| -> Option<fn(&Sample) -> Option<f64>> {
        match measure {
            "cadence" => Some(|s| s.cadence),
            "resistance" => Some(|s| s.resistance),
            _ => None,
        }
    };
    let mut blocks: Vec<Block> = Vec::new();
    for block in targets {
        let place = |end: &str| block["offsets"][end].as_i64().map(|s| s - lead_in);
        let (Some(from), Some(to)) = (place("start"), place("end")) else {
            continue;
        };
        let (from, to) = (from.max(0), to + 1);
        let found = block["metrics"].as_array().into_iter().flatten();
        let targets: Vec<Target> = found
            .filter_map(|target| {
                let measure = target["name"].as_str()?;
                measured(measure)?;
                Some(Target {
                    measure: measure.to_owned(),
                    range: Band {
                        low: target["lower"].as_f64()?,
                        high: target["upper"].as_f64()?,
                    },
                    done: None,
                })
            })
            .collect();
        if targets.is_empty() || to <= from {
            continue;
        }
        match blocks.last_mut() {
            Some(last) if last.targets == targets => last.to = seconds(to),
            _ => blocks.push(Block {
                from: seconds(from),
                to: seconds(to),
                targets,
            }),
        }
    }
    let mut shares: Vec<(String, f64, f64)> = Vec::new();
    for block in &mut blocks {
        let during = |sample: &&Sample| {
            let at = seconds(sample.at - start);
            at >= block.from && at < block.to
        };
        let done: Vec<Sample> = samples.iter().filter(during).copied().collect();
        for target in &mut block.targets {
            let value = measured(&target.measure)?;
            let known = time(&done, |s| value(s).is_some());
            let hit = time(&done, |s| value(s).is_some_and(|n| target.range.has(n)));
            target.done = average(&done, value);
            match shares.iter_mut().find(|(name, ..)| *name == target.measure) {
                Some(share) => {
                    share.1 += hit;
                    share.2 += known;
                }
                None => shares.push((target.measure.clone(), hit, known)),
            }
        }
    }
    let in_range: Vec<(String, f64)> = shares
        .into_iter()
        .filter(|(.., known)| *known > 0.0)
        .map(|(name, hit, known)| (name, hit / known * 100.0))
        .collect();
    (!in_range.is_empty()).then_some(Class { in_range, blocks })
}
