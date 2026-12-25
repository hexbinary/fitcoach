//! Looking inside a session. All values are invented.

// clippy.toml allows this in `#[test]` functions, but not in their helpers.
#![allow(clippy::unwrap_used, clippy::float_cmp)]

#[path = "shared/fit.rs"]
mod fit;

use fit::{Moment, START, START_UNIX, define, file, recording, timer};
use fitcoach_core::effort::{Output, effort, periods};
use fitcoach_core::samples::{Sample, add_bike, from_fit, from_peloton};
use fitcoach_core::session::{
    Band, bouts, class, has_targets, in_band, laps, part, per_beat_change, thirds,
};
use fitcoach_core::{body, check, threshold};
use jiff::civil::{Date, date};
use serde_json::{Value, json};

const EASY: Band = Band {
    low: 120.0,
    high: 130.0,
};

const fn at(second: u32) -> Moment {
    Moment {
        second,
        hr: 125,
        steps: 160,
        speed: 2500,
        height: 1000,
        distance: second * 250,
    }
}

/// One sample a second with this heart rate, cadence and speed.
fn steady(from: i64, seconds: i64, hr: f64, cadence: f64, speed: f64) -> Vec<Sample> {
    let sample = |second| Sample {
        at: from + second,
        seconds: 1.0,
        hr: Some(hr),
        cadence: Some(cadence),
        speed: Some(speed),
        ..Sample::default()
    };
    (0..seconds).map(sample).collect()
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} is not {b}");
}

#[test]
fn a_fit_file_gives_its_measurements_in_everyday_units() {
    let samples = from_fit(&recording(&[at(0), at(1)], &[]), true).unwrap();
    assert_eq!(samples.len(), 2);
    assert_eq!(
        samples[1],
        Sample {
            at: START_UNIX + 1,
            seconds: 1.0,
            hr: Some(125.0),
            speed: Some(2.5),
            power: Some(250.0),
            cadence: Some(160.0),
            altitude: Some(100.0),
            distance: Some(2.5),
            left_pct: Some(49.0),
            contact_ms: Some(250.0),
            ..Sample::default()
        }
    );
    // On a bike, a turn is a turn.
    let ride = from_fit(&recording(&[at(0)], &[]), false).unwrap();
    assert_eq!(ride[0].cadence, Some(80.0));
}

#[test]
fn what_was_not_measured_is_unknown() {
    let mut data = define(0, 20, &[(253, 4), (3, 1), (7, 2)]);
    data.push(0);
    data.extend(START.to_le_bytes());
    data.extend([255, 255, 255]);
    let samples = from_fit(&file(&data), true).unwrap();
    assert_eq!((samples[0].hr, samples[0].power), (None, None));
}

#[test]
fn both_byte_orders_other_makers_fields_and_short_times_are_read() {
    // Big-endian, with one field of another maker: a flag of 0x20.
    let mut data = vec![0x60, 0, 1, 0, 20, 2, 253, 4, 0, 3, 1, 0, 1, 9, 3, 0];
    data.push(0);
    data.extend(START.to_be_bytes());
    data.extend([120, 1, 2, 3]);
    // A message without a time, whose header says 33 seconds later: its
    // last five bits have gone round once.
    data.extend(define(1, 20, &[(3, 1)]));
    for later in [1_u32, 31, 33] {
        let short = u8::try_from((START + later) & 0x1f).unwrap();
        data.extend([0x80 | (1 << 5) | short, 121]);
    }
    let samples = from_fit(&file(&data), true).unwrap();
    let times: Vec<i64> = samples.iter().map(|s| s.at - START_UNIX).collect();
    assert_eq!(times, [0, 1, 31, 33]);
    assert_eq!(samples[3].hr, Some(121.0));
}

#[test]
fn a_file_cut_short_anywhere_is_an_error_and_never_a_panic() {
    let whole = recording(&[at(0), at(1)], &[1]);
    assert_eq!(from_fit(&[], true).unwrap(), []);
    for end in 1..whole.len() {
        assert!(from_fit(&whole[..end], true).is_err(), "cut at {end}");
    }
    assert!(from_fit(&[0; 40], true).is_err());
    // Two files in one are read as one.
    let two = [whole.clone(), recording(&[at(5)], &[])].concat();
    assert_eq!(from_fit(&two, true).unwrap().len(), 3);
}

#[test]
fn a_sample_counts_until_the_next_one_but_not_through_a_pause() {
    // Seven seconds apart, then a stop after two, then a lost signal.
    let moments = [at(0), at(7), at(600), at(1000), at(1001)];
    let samples = from_fit(&recording(&moments, &[9]), true).unwrap();
    let seconds: Vec<f64> = samples.iter().map(|s| s.seconds).collect();
    assert_eq!(seconds, [7.0, 2.0, 30.0, 1.0, 1.0]);
    // The events may also come in another order.
    let mut data = define(1, 21, &[(253, 4), (0, 1), (1, 1)]);
    data.extend(timer(9, 0));
    assert_eq!(from_fit(&file(&data), true).unwrap(), []);
}

#[test]
fn averages_weigh_by_time_and_not_by_sample() {
    let mut samples = steady(0, 2, 100.0, 160.0, 2.0);
    samples[1].hr = Some(140.0);
    samples[1].seconds = 3.0;
    let found = part(&samples, 0);
    assert_eq!((found.hr, found.max_hr), (Some(130.0), Some(140.0)));
    assert_eq!(found.seconds, 4.0);
    assert_eq!(found.power, None);
}

#[test]
fn the_heart_rate_range_includes_its_ends() {
    let samples = [
        steady(0, 60, 119.0, 160.0, 2.0),
        steady(60, 60, 120.0, 160.0, 2.0),
        steady(120, 60, 130.0, 160.0, 2.0),
        steady(180, 30, 131.0, 160.0, 2.0),
        // Back in the range for a moment, which does not end the stretch.
        steady(210, 8, 130.0, 160.0, 2.0),
        steady(218, 30, 135.0, 160.0, 2.0),
        steady(248, 20, 125.0, 160.0, 2.0),
        steady(268, 40, 131.0, 160.0, 2.0),
    ]
    .concat();
    let found = in_band(&samples, EASY);
    assert_eq!((found.below, found.inside), (60.0, 148.0));
    assert_eq!((found.above, found.longest_above), (100.0, 60.0));
    let mut without = samples;
    for sample in &mut without {
        sample.hr = None;
    }
    assert_eq!(in_band(&without, EASY).below, 0.0);
}

#[test]
fn thirds_show_a_heart_that_works_harder_for_the_same_pace() {
    let samples = [
        steady(0, 300, 120.0, 160.0, 2.4),
        steady(300, 300, 126.0, 160.0, 2.4),
        steady(600, 300, 132.0, 160.0, 2.4),
    ]
    .concat();
    let [first, second, last] = thirds(&samples).unwrap();
    assert_eq!(
        (first.hr, second.hr, last.hr),
        (Some(120.0), Some(126.0), Some(132.0))
    );
    assert_eq!(last.from, 600.0);
    close(
        per_beat_change(&first, &last, false).unwrap(),
        -100.0 / 11.0,
    );
    assert_eq!(per_beat_change(&first, &last, true), None, "no power");
    assert_eq!(thirds(&samples[..500]), None, "too short");
    assert_eq!(thirds(&[]), None);
}

#[test]
fn climbing_leaves_out_the_noise() {
    let mut samples = steady(0, 6, 120.0, 160.0, 2.0);
    for (sample, height) in samples
        .iter_mut()
        .zip([100.0, 101.0, 100.0, 110.0, 90.0, 95.0])
    {
        sample.altitude = Some(height);
    }
    assert_eq!(part(&samples, 0).climb, Some(15.0));
}

#[test]
fn a_slow_jog_is_running_and_a_faster_walk_is_not() {
    let samples = [
        steady(0, 5, 100.0, 80.0, 1.0),
        steady(5, 300, 128.0, 152.0, 1.6),
        // Ten seconds at a crossing do not cut a run in two.
        steady(305, 10, 128.0, 0.0, 0.0),
        steady(315, 100, 130.0, 152.0, 1.6),
        steady(415, 120, 118.0, 124.0, 1.8),
        steady(535, 60, 128.0, 152.0, 1.6),
    ]
    .concat();
    let found: Vec<(bool, f64, f64)> = bouts(&samples)
        .iter()
        .map(|bout| (bout.running, bout.part.from, bout.part.seconds))
        .collect();
    assert_eq!(
        found,
        [
            (true, 0.0, 415.0),
            (false, 415.0, 120.0),
            (true, 535.0, 60.0)
        ]
    );
    let mut unknown = samples;
    for sample in unknown.iter_mut().take(100) {
        sample.cadence = None;
    }
    assert_eq!(bouts(&unknown), [], "steps are missing for too long");
}

#[test]
fn laps_come_with_the_step_of_the_workout() {
    let lap = |kind: Value, seconds: f64| {
        json!({
            "intensityType": kind, "duration": seconds, "elapsedDuration": seconds + 5.0,
            "distance": 500.0, "averageHR": 125.0, "maxHR": 131.0,
            "averageRunCadence": 150.0, "elevationGain": 0.0,
        })
    };
    let one = json!({ "lapDTOs": [lap(Value::Null, 200.0)] });
    assert_eq!(laps(&one, true), []);
    let two = json!({ "lapDTOs": [lap("WARMUP".into(), 200.0), lap(Value::Null, 250.0)] });
    let found = laps(&two, true);
    assert_eq!(found[0].step.as_deref(), Some("warmup"));
    assert_eq!(
        (found[1].part.from, found[1].part.speed),
        (205.0, Some(2.0))
    );
    assert_eq!(laps(&Value::Null, true), []);
}

/// Ten minutes of riding in a class with a lead-in of 60 seconds.
fn ride() -> (Value, Value) {
    let target = |from: i64, to: i64, low: i64| {
        json!({
            "offsets": { "start": from, "end": to }, "segment_type": "cycling",
            "metrics": [
                { "name": "resistance", "lower": low, "upper": low + 5 },
                { "name": "cadence", "lower": 80, "upper": 90 },
            ],
        })
    };
    let seconds: Vec<i64> = (1..=600).collect();
    let resistance: Vec<i64> = seconds
        .iter()
        .map(|s| if *s < 300 { 32 } else { 42 })
        .collect();
    let metric = |slug: &str, values: Value| json!({ "slug": slug, "values": values });
    let workout = json!({ "start_time": START_UNIX, "ride": { "pedaling_start_offset": 60 } });
    let graph = json!({
        "seconds_since_pedaling_start": seconds,
        "metrics": [
            metric("resistance", json!(resistance)),
            metric("cadence", json!(vec![70; 600])),
            metric("output", json!(vec![110; 600])),
            metric("heart_rate", json!(vec![0; 600])),
        ],
        "target_metrics_performance_data": { "target_metrics": [
            target(60, 200, 30), target(201, 359, 30), target(360, 660, 40),
        ] },
    });
    (workout, graph)
}

#[test]
fn a_ride_is_compared_with_its_class_without_the_lead_in() {
    let (workout, graph) = ride();
    let samples = from_peloton(&workout, &graph);
    assert_eq!((samples[0].at, samples[0].hr), (START_UNIX + 1, None));
    let found = class(&workout, &graph, &samples).unwrap();
    // With the lead-in left in, a minute would be compared with the wrong
    // block.
    assert_eq!(
        found.in_range,
        [
            ("resistance".to_owned(), 100.0),
            ("cadence".to_owned(), 0.0)
        ]
    );
    // Two targets in a row that are the same are one block.
    let blocks: Vec<(f64, f64)> = found.blocks.iter().map(|b| (b.from, b.to)).collect();
    assert_eq!(blocks, [(0.0, 300.0), (300.0, 601.0)]);
    assert_eq!(found.blocks[1].targets[0].done, Some(42.0));

    let mut free = graph.clone();
    free["target_metrics_performance_data"] = Value::Null;
    assert_eq!(class(&workout, &free, &samples), None);
    assert!(!has_targets(&free) && has_targets(&graph));
    // Power zones need a tested power, which the class does not say.
    let zones = &mut free["target_metrics_performance_data"]["target_metrics"];
    *zones = json!([{ "offsets": { "start": 60, "end": 90 },
        "metrics": [{ "name": "power_zone", "lower": 2, "upper": 2 }] }]);
    assert_eq!(class(&workout, &free, &samples), None);
    assert!(has_targets(&free));
    assert_eq!(from_peloton(&Value::Null, &graph), []);
}

#[test]
fn the_bikes_power_joins_the_watchs_heart_rate_by_time() {
    let (workout, graph) = ride();
    let mut watch = steady(START_UNIX - 10, 100, 125.0, 0.0, 0.0);
    add_bike(&mut watch, &from_peloton(&workout, &graph));
    assert_eq!((watch[0].power, watch[0].hr), (None, Some(125.0)));
    assert_eq!(
        (watch[50].power, watch[50].cadence),
        (Some(110.0), Some(70.0))
    );
}

/// Running on ground that rises this many metres in a hundred.
fn sloped(seconds: i64, hr: f64, slope: f64) -> Vec<Sample> {
    let mut samples = steady(0, seconds, hr, 160.0, 2.5);
    let mut along = 0.0;
    for sample in &mut samples {
        sample.distance = Some(along);
        sample.altitude = Some(100.0 + along * slope / 100.0);
        along += 2.5;
    }
    samples
}

#[test]
fn the_same_effort_is_compared_on_flat_ground_only() {
    let outdoors = Output::Speed { indoor: false };
    let flat = effort(&sloped(900, 125.0, 1.0), EASY, outdoors);
    assert_eq!((flat.output, flat.run_pct), (Some(2.5), Some(100.0)));
    assert!(flat.comparable && flat.seconds > 850.0);
    let uphill = effort(&sloped(900, 125.0, 6.0), EASY, outdoors);
    assert_eq!((uphill.output, uphill.comparable), (None, false));
    // Without height it is unknown whether it was flat, unless indoors.
    let unknown = steady(0, 900, 125.0, 160.0, 2.5);
    assert_eq!(effort(&unknown, EASY, outdoors).output, None);
    assert!(effort(&unknown, EASY, Output::Speed { indoor: true }).comparable);
}

#[test]
fn too_little_or_too_scattered_is_not_comparable() {
    let indoor = Output::Speed { indoor: true };
    let short = steady(0, 299, 125.0, 160.0, 2.5);
    assert!(!effort(&short, EASY, indoor).comparable);
    // Six minutes of a two-hour run.
    let sliver = [
        steady(0, 360, 125.0, 160.0, 2.5),
        steady(360, 7200, 150.0, 160.0, 2.5),
    ]
    .concat();
    assert!(!effort(&sliver, EASY, indoor).comparable);
    // Half a minute in the range at a time.
    let mut patchy = Vec::new();
    for round in 0..20 {
        patchy.extend(steady(round * 60, 30, 125.0, 160.0, 2.5));
        patchy.extend(steady(round * 60 + 30, 30, 140.0, 160.0, 2.5));
    }
    let patchy = effort(&patchy, EASY, indoor);
    assert_eq!((patchy.seconds, patchy.stretch), (600.0, 30.0));
    assert!(!patchy.comparable);
    // On a bike the power goes on while the heart rate wavers.
    let mut ride = Vec::new();
    for round in 0..20 {
        ride.extend(steady(round * 60, 30, 125.0, 80.0, 0.0));
        ride.extend(steady(round * 60 + 30, 30, 132.0, 80.0, 0.0));
    }
    for sample in &mut ride {
        sample.power = Some(110.0);
    }
    let ride = effort(&ride, EASY, Output::Power);
    assert_eq!((ride.output, ride.run_pct), (Some(110.0), None));
    assert!(ride.comparable);
}

#[test]
fn a_period_needs_three_sessions() {
    let day = date(2030, 3, 31);
    let found = [
        (date(2030, 3, 4), 100.0),
        (date(2030, 3, 20), 130.0),
        (date(2030, 3, 31), 110.0),
        (date(2030, 3, 3), 90.0),
        (date(2030, 4, 1), 500.0),
    ];
    let [recent, before] = periods(&found, day);
    assert_eq!((recent.from, recent.to), (date(2030, 3, 4), day));
    assert_eq!((recent.sessions, recent.median), (3, Some(110.0)));
    assert_eq!(
        (before.to, before.sessions, before.median),
        (date(2030, 3, 3), 1, None)
    );
}

#[test]
fn seven_day_averages_say_how_many_days_they_rest_on() {
    let day = date(2030, 3, 14);
    let values = [(8, 70.0), (10, 71.0), (14, 72.0), (7, 90.0), (15, 90.0)];
    let values = values.map(|(d, value)| (date(2030, 3, d), value)).into();
    let found = body::averages(&values, day, 2);
    assert_eq!((found[0].from, found[0].days), (date(2030, 3, 8), 3));
    assert_eq!(found[0].mean, Some(71.0));
    assert_eq!((found[1].days, found[1].mean), (1, None));
}

fn easy(sport: Option<&str>, from: Date, high: f64) -> fitcoach_api::Threshold {
    let mut value = json!({
        "format": 1, "by": "athlete", "limit": "easy_hr", "low": 110.0, "value": high,
        "from": from, "basis": "estimate", "source": "an invented guess",
    });
    if let Some(sport) = sport {
        value["sport"] = sport.into();
    }
    fitcoach_api::read(&value).unwrap()
}

#[test]
fn a_session_is_read_with_the_limits_of_its_own_day() {
    use fitcoach_api::Limit::{EasyHr, MaxHr};
    use fitcoach_core::Sport::{Ride, Run};
    let (january, march) = (date(2030, 1, 1), date(2030, 3, 1));
    let mut all = vec![
        easy(None, january, 130.0),
        easy(None, march, 135.0),
        easy(Some("run"), january, 140.0),
    ];
    let high =
        |all: &[_], sport, day| threshold::in_force(all, EasyHr, Some(sport), day).map(|t| t.value);
    assert_eq!(high(&all, Ride, date(2030, 2, 28)), Some(130.0));
    assert_eq!(high(&all, Ride, march), Some(135.0));
    assert_eq!(high(&all, Run, march), Some(140.0), "the sport's own first");
    assert_eq!(high(&all, Run, date(2029, 12, 31)), None);
    assert_eq!(threshold::in_force(&all, MaxHr, None, march), None);
    all[2].withdrawn = true;
    assert_eq!(high(&all, Run, march), Some(135.0));
    assert_eq!(threshold::id(&all[2]), "easy_hr-run-2030-01-01");
}

#[test]
fn a_limit_that_makes_no_sense_is_refused() {
    let today = date(2030, 3, 1);
    let good = easy(None, today, 130.0);
    assert_eq!(check::threshold(&good), Vec::<String>::new());
    let wrong = |change: fn(&mut fitcoach_api::Threshold)| {
        let mut limit = good.clone();
        change(&mut limit);
        check::threshold(&limit).len()
    };
    assert_eq!(wrong(|t| t.value = 500.0), 1);
    assert_eq!(wrong(|t| t.value = f64::NAN), 1);
    assert_eq!(wrong(|t| t.low = None), 1);
    assert_eq!(wrong(|t| t.low = Some(130.0)), 1);
    assert_eq!(wrong(|t| t.limit = fitcoach_api::Limit::MaxHr), 1);
    assert_eq!(wrong(|t| t.sport = Some("chess".to_owned())), 1);
    assert_eq!(wrong(|t| t.source = " ".to_owned()), 1);
}
