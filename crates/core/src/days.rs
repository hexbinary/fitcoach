//! Days and weigh-ins.

use std::collections::{BTreeMap, BTreeSet};

use jiff::civil::Date;
use serde_json::Value;

use crate::json::{count, moment_ms, positive, text};
use crate::{Day, Raw, RawItem, Records, Sleep, WeighIn};

const HOUR: i64 = 3600;

pub(crate) fn days(raw: &Raw, records: &mut Records) {
    let summaries = by_date(&raw.garmin_days, "day", records);
    let nights = by_date(&raw.garmin_sleep, "sleep", records);
    let variability = by_date(&raw.garmin_hrv, "hrv", records);
    let dates: BTreeSet<Date> = [&summaries, &nights, &variability]
        .into_iter()
        .flat_map(|kind| kind.keys().copied())
        .collect();
    for date in dates {
        let get = |kind: &BTreeMap<Date, &Value>, path: &str| {
            let value = kind.get(&date).and_then(|value| value.pointer(path));
            value.cloned().unwrap_or_default()
        };
        let day = Day {
            date,
            has_watch_data: get(&summaries, "/includesWellnessData") == true,
            steps: count(&get(&summaries, "/totalSteps")),
            resting_hr: count(&get(&summaries, "/restingHeartRate")),
            hrv_ms: positive(&get(&variability, "/hrvSummary/lastNightAvg")),
            sleep: sleep(&get(&nights, "/dailySleepDTO")),
        };
        implausible(&day, records);
        records.days.push(day);
    }
}

fn by_date<'a>(
    items: &'a [RawItem],
    field: &str,
    records: &mut Records,
) -> BTreeMap<Date, &'a Value> {
    let mut found = BTreeMap::new();
    for (item, value) in items {
        match item.parse() {
            Ok(date) => {
                found.insert(date, value);
            }
            Err(_) => records.cannot_read(item.clone(), field, "its date is not a date"),
        }
    }
    found
}

fn sleep(night: &Value) -> Option<Sleep> {
    Some(Sleep {
        // Without this the night was not recorded, whatever else it says.
        total_s: count(&night["sleepTimeSeconds"])?,
        start: moment_ms(&night["sleepStartTimestampGMT"]),
        end: moment_ms(&night["sleepEndTimestampGMT"]),
        // None of a stage is a real answer, once there is a night.
        deep_s: night["deepSleepSeconds"].as_i64(),
        light_s: night["lightSleepSeconds"].as_i64(),
        rem_s: night["remSleepSeconds"].as_i64(),
        awake_s: night["awakeSleepSeconds"].as_i64(),
    })
}

fn implausible(day: &Day, records: &mut Records) {
    let checks = [
        (
            "resting_hr",
            day.resting_hr.is_some_and(|hr| !(30..=100).contains(&hr)),
        ),
        (
            "hrv_ms",
            day.hrv_ms.is_some_and(|ms| !(5.0..=250.0).contains(&ms)),
        ),
        (
            "sleep_s",
            day.sleep.as_ref().is_some_and(|s| s.total_s > 16 * HOUR),
        ),
    ];
    for (field, _) in checks.into_iter().filter(|(_, wrong)| *wrong) {
        records.doubt(day.date.to_string(), field, "implausible value");
    }
}

pub(crate) fn weigh_ins(raw: &Raw, records: &mut Records) {
    // By id: the same one could be in two months' answers.
    let mut found = BTreeMap::new();
    for (month, value) in &raw.garmin_weigh_ins {
        let days = value["dailyWeightSummaries"].as_array();
        let all = days.into_iter().flatten();
        for one in all.flat_map(|day| day["allWeightMetrics"].as_array().into_iter().flatten()) {
            match weigh_in(one) {
                Ok(weigh_in) => {
                    found.insert(weigh_in.id.clone(), weigh_in);
                }
                Err(why) => records.cannot_read(month.clone(), "weight_kg", why),
            }
        }
    }
    for weigh_in in found.into_values() {
        if !(25.0..=300.0).contains(&weigh_in.weight_kg) {
            records.doubt(&weigh_in.id, "weight_kg", "implausible value");
        }
        records.weigh_ins.push(weigh_in);
    }
}

fn weigh_in(value: &Value) -> Result<WeighIn, &'static str> {
    let date = value["calendarDate"].as_str().and_then(|d| d.parse().ok());
    Ok(WeighIn {
        id: format!(
            "garmin:{}",
            value["samplePk"].as_i64().ok_or("a weigh-in has no id")?
        ),
        date: date.ok_or("a weigh-in has no date")?,
        measured: moment_ms(&value["timestampGMT"]),
        // Garmin keeps grams.
        weight_kg: positive(&value["weight"]).ok_or("a weigh-in has no weight")? / 1000.0,
        body_fat_pct: positive(&value["bodyFat"]),
        method: text(&value["sourceType"])
            .unwrap_or_else(|| "unknown".to_owned())
            .to_lowercase(),
    })
}
