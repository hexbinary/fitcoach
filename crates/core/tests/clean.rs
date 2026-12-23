//! From what the sources say to clean records. All values are invented.

// clippy.toml allows this in `#[test]` functions, but not in their helpers.
#![allow(clippy::unwrap_used)]

use fitcoach_core::{Activity, Issue, Raw, Records, Sport, clean};
use serde_json::{Value, json};

/// Starts at 18:00 UTC plus `minute`, seven hours behind UTC.
fn garmin(id: &str, sport: &str, minute: i64, minutes: f64) -> (String, Value) {
    let time = |hour: i64| {
        format!(
            "2030-03-04T{:02}:{:02}:00.0",
            hour + minute / 60,
            minute % 60
        )
    };
    let value = json!({
        "activityName": "Session",
        "activityTypeDTO": { "typeKey": sport },
        "isMultiSportParent": false,
        "summaryDTO": {
            "startTimeGMT": time(18),
            "startTimeLocal": time(11),
            "duration": minutes * 60.0,
            "elapsedDuration": minutes * 60.0,
            "movingDuration": 0.0,
            "distance": 0.0,
            "averageHR": 120.0,
            "maxHR": 150.0,
        }
    });
    (id.to_owned(), value)
}

fn peloton(id: &str, sport: &str, minute: i64, minutes: i64) -> (String, Value) {
    let start = "2030-03-04T18:00:00Z"
        .parse::<jiff::Timestamp>()
        .unwrap()
        .as_second()
        + minute * 60;
    let value = json!({
        "status": "COMPLETE",
        "fitness_discipline": sport,
        "start_time": start,
        "end_time": start + minutes * 60,
        "created_at": start,
        // One second off, as the real ones sometimes are.
        "device_time_created_at": start - 7 * 3600 - 1,
        "is_outdoor": false,
        "pause_time_elapsed": null,
        "ride": { "title": "Class" },
    });
    (id.to_owned(), value)
}

fn graph(id: &str) -> (String, Value) {
    let value = json!({
        "metrics": [
            { "slug": "output", "average_value": 140, "max_value": 300 },
            { "slug": "heart_rate", "average_value": 130, "max_value": 160 },
        ],
        "summaries": [{ "slug": "distance", "display_unit": "km", "value": 10.5 }],
    });
    (id.to_owned(), value)
}

fn sessions(garmin: Vec<(String, Value)>, peloton: Vec<(String, Value)>) -> Records {
    clean(&Raw {
        garmin_activities: garmin,
        peloton_workouts: peloton,
        ..Raw::default()
    })
}

fn ids(records: &Records) -> Vec<&str> {
    records.activities.iter().map(|a| a.id.as_str()).collect()
}

fn only(records: &Records) -> &Activity {
    assert_eq!(records.activities.len(), 1);
    &records.activities[0]
}

fn doubt(about: &str, field: &str, reason: &str) -> Issue {
    Issue {
        about: about.to_owned(),
        field: field.to_owned(),
        reason: reason.to_owned(),
    }
}

#[test]
fn a_ride_in_both_sources_is_one_activity_with_the_best_of_each() {
    let records = clean(&Raw {
        garmin_activities: vec![garmin("1", "indoor_cycling", 0, 32.0)],
        peloton_workouts: vec![peloton("a", "cycling", 1, 30)],
        peloton_graphs: vec![graph("a")],
        ..Raw::default()
    });
    let ride = only(&records);
    assert_eq!((ride.id.as_str(), ride.sport), ("garmin:1", Sport::Ride));
    assert_eq!(ride.indoor, Some(true));
    assert_eq!(ride.avg_hr, Some(120.0));
    assert_eq!(ride.hr_from.as_deref(), Some("garmin:1"));
    assert_eq!(ride.avg_power_w, Some(140.0));
    assert_eq!(ride.power_from.as_deref(), Some("peloton:a"));
    assert_eq!(ride.distance_m, Some(10_500.0));
    assert_eq!(records.recordings.len(), 2);
    assert!(
        records
            .recordings
            .iter()
            .all(|r| r.activity_id.as_deref() == Some("garmin:1"))
    );
    assert_eq!(records.issues, []);
}

#[test]
fn a_peloton_ride_alone_keeps_its_own_values() {
    let mut workout = peloton("a", "cycling", 0, 60);
    workout.1["pause_time_elapsed"] = json!(600);
    let records = clean(&Raw {
        peloton_workouts: vec![workout],
        peloton_graphs: vec![graph("a")],
        ..Raw::default()
    });
    let ride = only(&records);
    assert_eq!(ride.utc_offset_s, -7 * 3600);
    assert_eq!(ride.local_date.to_string(), "2030-03-04");
    assert_eq!(
        (ride.elapsed_s, ride.duration_s),
        (Some(3600.0), Some(3000.0))
    );
    assert_eq!((ride.avg_hr, ride.max_hr), (Some(130.0), Some(160.0)));
}

#[test]
fn one_watch_recording_can_cover_several_classes() {
    let records = sessions(
        vec![garmin("1", "indoor_cycling", 0, 60.0)],
        vec![
            peloton("a", "cycling", 1, 10),
            peloton("b", "cycling", 12, 45),
        ],
    );
    assert_eq!(ids(&records), ["garmin:1"]);
    assert_eq!(records.recordings.len(), 3);
}

#[test]
fn a_watch_started_late_does_not_shorten_the_class() {
    let records = sessions(
        vec![garmin("1", "indoor_cycling", 30, 15.0)],
        vec![peloton("a", "cycling", 0, 45)],
    );
    let ride = only(&records);
    assert_eq!(ride.id, "peloton:a");
    assert_eq!(ride.duration_s, Some(2700.0));
    assert_eq!(ride.hr_from.as_deref(), Some("garmin:1"));
}

#[test]
fn sessions_back_to_back_stay_apart() {
    let records = sessions(
        vec![garmin("1", "strength_training", 0, 30.0)],
        vec![peloton("a", "strength", 29, 30)],
    );
    assert_eq!(ids(&records), ["garmin:1", "peloton:a"]);
    assert_eq!(records.issues, []);
}

#[test]
fn another_sport_at_the_same_time_is_flagged_not_merged() {
    let records = sessions(
        vec![garmin("1", "trail_running", 0, 30.0)],
        vec![peloton("a", "cycling", 0, 30)],
    );
    assert_eq!(ids(&records), ["garmin:1", "peloton:a"]);
    assert_eq!(
        records.issues,
        [
            doubt("garmin:1", "recording", "possible duplicate of peloton:a"),
            doubt("peloton:a", "recording", "possible duplicate of garmin:1"),
        ]
    );
}

#[test]
fn a_partly_overlapping_ride_is_flagged() {
    let records = sessions(
        vec![garmin("1", "indoor_cycling", 0, 30.0)],
        vec![peloton("a", "cycling", 12, 30)],
    );
    assert_eq!(records.activities.len(), 2);
    assert_eq!(records.issues.len(), 2);
}

#[test]
fn a_watch_restarted_during_a_class_is_flagged() {
    let records = sessions(
        vec![
            garmin("1", "indoor_cycling", 0, 20.0),
            garmin("2", "indoor_cycling", 22, 20.0),
        ],
        vec![peloton("a", "cycling", 0, 45)],
    );
    assert_eq!(records.activities.len(), 3);
    assert_eq!(records.issues.len(), 4);
}

#[test]
fn a_total_of_other_activities_counts_for_nothing() {
    let with = |mut activity: (String, Value), metres: f64| {
        activity.1["summaryDTO"]["distance"] = json!(metres);
        activity
    };
    let parts = || {
        vec![
            with(garmin("1", "hiking", 0, 60.0), 4000.0),
            with(garmin("2", "hiking", 90, 60.0), 5000.0),
        ]
    };
    let mut all = parts();
    all.push(with(garmin("9", "hiking", 0, 150.0), 9010.0));
    let records = sessions(all, vec![]);
    assert_eq!(ids(&records), ["garmin:1", "garmin:2"]);
    let total = records.recordings.iter().find(|r| r.id == "garmin:9");
    let total = total.unwrap();
    assert_eq!(total.activity_id, None);
    assert_eq!(total.match_reason, "total of 2 others");
    assert_eq!(records.issues, []);

    // The same span with a distance of its own: not ours to decide.
    let mut all = parts();
    all.push(with(garmin("9", "hiking", 0, 150.0), 12_000.0));
    let records = sessions(all, vec![]);
    assert_eq!(records.activities.len(), 3);
    assert_eq!(records.issues.len(), 4);
}

#[test]
fn a_workout_ended_at_once_is_kept_but_is_no_activity() {
    let records = sessions(
        vec![garmin("1", "running", 0, 0.0)],
        vec![peloton("a", "cycling", 0, 0)],
    );
    assert_eq!(records.activities, []);
    assert_eq!(records.unreadable, []);
    let reasons = records.recordings.iter().map(|r| r.match_reason.as_str());
    assert!(reasons.eq(["no time recorded"; 2]));
}

#[test]
fn what_a_lift_climbed_is_not_the_athletes() {
    let climb = |sport: &str| {
        let mut day = garmin("1", sport, 0, 90.0);
        day.1["summaryDTO"]["elevationGain"] = json!(1500.0);
        only(&sessions(vec![day], vec![])).climb_m
    };
    assert_eq!(climb("resort_skiing"), None);
    assert_eq!(climb("resort_skiing_snowboarding_ws"), None);
    assert_eq!(climb("backcountry_skiing"), Some(1500.0));
    assert_eq!(climb("hiking"), Some(1500.0));
}

#[test]
fn zero_is_unknown_and_the_local_day_counts() {
    let mut late = garmin("1", "running", 0, 30.0);
    late.1["summaryDTO"]["startTimeGMT"] = json!("2030-03-05T05:30:00.0");
    late.1["summaryDTO"]["startTimeLocal"] = json!("2030-03-04T22:30:00.0");
    let records = sessions(vec![late], vec![]);
    let run = only(&records);
    assert_eq!(run.local_date.to_string(), "2030-03-04");
    assert_eq!((run.distance_m, run.moving_s), (None, None));
}

#[test]
fn what_cannot_be_read_is_named_and_the_rest_is_kept() {
    let mut going_on = peloton("b", "cycling", 0, 30);
    going_on.1["status"] = json!("IN_PROGRESS");
    going_on.1["end_time"] = Value::Null;
    let records = sessions(
        vec![
            ("1".to_owned(), Value::Null),
            garmin("2", "running", 0, 30.0),
        ],
        vec![going_on],
    );
    assert_eq!(ids(&records), ["garmin:2"]);
    assert_eq!(
        records.unreadable,
        [("garmin:1".to_owned(), "no start time")]
    );
    assert_eq!(
        records.issues,
        [doubt("garmin:1", "recording", "unreadable: no start time")]
    );
}

#[test]
fn a_day_says_what_is_known_and_flags_what_is_odd() {
    let day = |date: &str, value: Value| (date.to_owned(), value);
    let records = clean(&Raw {
        garmin_days: vec![
            day("2030-03-04", json!({ "includesWellnessData": false })),
            day(
                "2030-03-05",
                json!({ "includesWellnessData": true, "totalSteps": 0, "restingHeartRate": 130 }),
            ),
            day(
                "2030-03-06",
                json!({ "includesWellnessData": true, "totalSteps": 900, "restingHeartRate": 50 }),
            ),
        ],
        garmin_sleep: vec![
            day(
                "2030-03-05",
                json!({ "dailySleepDTO": { "sleepTimeSeconds": null, "deepSleepSeconds": 0 } }),
            ),
            day(
                "2030-03-06",
                json!({ "dailySleepDTO": {
                    "sleepTimeSeconds": 27000, "deepSleepSeconds": 0, "remSleepSeconds": null,
                    "sleepStartTimestampGMT": 1_899_007_200_000_i64,
                } }),
            ),
        ],
        garmin_hrv: vec![day(
            "2030-03-06",
            json!({ "hrvSummary": { "lastNightAvg": 60 } }),
        )],
        ..Raw::default()
    });
    let [away, odd, good] = &records.days[..] else {
        panic!("three days")
    };
    assert!(!away.has_watch_data && away.sleep.is_none());
    assert!(odd.has_watch_data);
    assert_eq!((odd.steps, odd.resting_hr), (None, Some(130)));
    assert_eq!(odd.sleep, None);
    assert_eq!((good.steps, good.hrv_ms), (Some(900), Some(60.0)));
    let night = good.sleep.as_ref().unwrap();
    assert_eq!(
        (night.total_s, night.deep_s, night.rem_s),
        (27000, Some(0), None)
    );
    assert!(night.start.is_some() && night.end.is_none());
    assert_eq!(
        records.issues,
        [doubt("2030-03-05", "resting_hr", "implausible value")]
    );
}

#[test]
fn a_weigh_in_counts_once_in_kilograms() {
    let month = |name: &str| {
        let one = json!({
            "samplePk": 5, "calendarDate": "2030-03-04", "weight": 70500.0,
            "bodyFat": null, "timestampGMT": null, "sourceType": "INDEX_SCALE",
        });
        let value = json!({ "dailyWeightSummaries": [{ "allWeightMetrics": [one] }] });
        (name.to_owned(), value)
    };
    let records = clean(&Raw {
        garmin_weigh_ins: vec![month("2030-03"), month("2030-04")],
        ..Raw::default()
    });
    assert_eq!(records.weigh_ins.len(), 1);
    assert_eq!(records.weigh_ins[0].weight_kg, 70.5);
    assert_eq!(records.weigh_ins[0].method, "index_scale");
}

#[test]
fn the_order_of_the_input_does_not_matter() {
    let all = || {
        (
            vec![
                garmin("1", "indoor_cycling", 0, 32.0),
                garmin("2", "running", 90, 30.0),
            ],
            vec![
                peloton("a", "cycling", 1, 30),
                peloton("b", "strength", 90, 30),
            ],
        )
    };
    let (garmins, pelotons) = all();
    let one = sessions(garmins, pelotons);
    let (mut garmins, mut pelotons) = all();
    garmins.reverse();
    pelotons.reverse();
    assert_eq!(sessions(garmins, pelotons), one);
}

#[test]
fn a_workout_s_time_zone_wins_over_a_wrong_bike_clock() {
    // 4 March is still winter time in Los Angeles: eight hours behind UTC.
    // The bike's clock in the helper says seven.
    let mut workout = peloton("a", "cycling", 0, 30);
    workout.1["timezone"] = json!("America/Los_Angeles");
    let records = sessions(vec![], vec![workout]);
    let ride = only(&records);
    assert_eq!(ride.utc_offset_s, -8 * 3600);
    assert_eq!(
        records.issues,
        [doubt(
            "peloton:a",
            "utc_offset_s",
            "the bike's clock was 60 minutes off its time zone, America/Los_Angeles"
        )]
    );
}

#[test]
fn a_clock_that_agrees_or_a_zone_that_says_nothing_raises_no_doubt() {
    let mut agrees = peloton("a", "cycling", 0, 30);
    agrees.1["timezone"] = json!("America/Denver");
    let mut utc = peloton("b", "cycling", 60, 30);
    utc.1["timezone"] = json!("Etc/UTC");
    let mut unknown = peloton("c", "cycling", 120, 30);
    unknown.1["timezone"] = json!("Nowhere/Atall");
    let records = sessions(vec![], vec![agrees, utc, unknown]);
    assert!(
        records
            .activities
            .iter()
            .all(|a| a.utc_offset_s == -7 * 3600)
    );
    assert_eq!(records.issues, []);
}
