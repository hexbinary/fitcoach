//! Syncing from a pretend Garmin with an invented athlete.

// clippy.toml allows this in `#[test]` functions, but not in their helpers.
#![allow(clippy::unwrap_used)]
// The pretend service answers at once, but stands in for one that does not.
#![allow(clippy::unused_async_trait_impl)]

use std::cell::{Cell, RefCell};
use std::collections::HashSet;

use fitcoach_sources::{
    Garmin, GarminAsk as Ask, Options, Outcome, ReadError, Report, sync_garmin,
};
use fitcoach_store::{Content, DataFolder, RawStore, Source};
use jiff::civil::{Date, date};
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

/// Pretend Garmin. Everything asked is written down.
struct World {
    /// The only device still on the account was registered on this day.
    registered: Option<Date>,
    /// The watch was worn on these days.
    worn: Vec<Date>,
    /// Activities, newest first: id, day, and whether a device recorded it.
    activities: RefCell<Vec<(u64, Date, bool)>>,
    asked: RefCell<Vec<Ask>>,
    /// Answers to give instead of the real one.
    trouble: Box<dyn Fn(Ask) -> Option<ReadError>>,
}

impl World {
    fn new(registered: Date, worn: Vec<Date>) -> Self {
        Self {
            registered: Some(registered),
            worn,
            activities: RefCell::default(),
            asked: RefCell::default(),
            trouble: Box::new(|_| None),
        }
    }

    fn asked(&self) -> Vec<Ask> {
        self.asked.take()
    }

    fn days(&self, from: Date, to: Date) -> Value {
        let worn = self.worn.iter().filter(|d| (from..=to).contains(d));
        worn.map(|d| json!({ "calendarDate": d.to_string() }))
            .collect()
    }
}

impl Garmin for World {
    async fn read(&self, ask: Ask) -> Result<Content, ReadError> {
        self.asked.borrow_mut().push(ask);
        if let Some(err) = (self.trouble)(ask) {
            return Err(err);
        }
        Ok(Content::Json(match ask {
            Ask::Devices => {
                let day = self.registered.map(|d| d.to_string());
                json!([{ "deviceId": 1, "registeredDate": day }])
            }
            Ask::WeeklySteps(end) => {
                let from = end.saturating_sub(SignedDuration::from_hours(24 * 7 * 52));
                let worn = self.worn.iter().filter(|d| (from..=end).contains(d));
                worn.map(
                    |d| json!({ "calendarDate": d.to_string(), "values": { "totalSteps": 9 } }),
                )
                .collect()
            }
            Ask::HrvNights(from, to) => json!({ "hrvSummaries": self.days(from, to) }),
            Ask::BodyBattery(from, to)
            | Ask::Readiness(from, to)
            | Ask::MaxMetrics(from, to)
            | Ask::WeighIns(from, to) => self.days(from, to),
            Ask::DailySummary(day) => {
                let worn = self.worn.contains(&day);
                json!({
                    "calendarDate": day.to_string(),
                    "includesWellnessData": worn,
                    "sleepingSeconds": worn.then_some(25_000),
                    "maxHeartRate": worn.then_some(150),
                })
            }
            Ask::Activities(skip) => {
                let all = self.activities.borrow();
                let page = all.iter().skip(skip as usize).take(100);
                page.map(|(id, day, _)| {
                    json!({
                        "activityId": id,
                        "startTimeLocal": format!("{day} 07:00:00"),
                        "activityType": { "typeKey": "running" },
                    })
                })
                .collect()
            }
            Ask::Fit(id) => {
                let all = self.activities.borrow();
                if !all
                    .iter()
                    .any(|(i, _, recorded)| *i == id.get() && *recorded)
                {
                    return Err(ReadError::NotFound);
                }
                return Ok(Content::Fit(id.get().to_le_bytes().to_vec()));
            }
            other => json!({ "about": format!("{other:?}") }),
        }))
    }
}

/// A data folder and a clock that moves a little at each look.
struct Home {
    _tmp: tempfile::TempDir,
    raw: RawStore,
    now: Cell<Timestamp>,
    limit: Option<u64>,
    since: Option<Date>,
}

const TODAY: Date = date(2030, 3, 20);

impl Home {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let folder = DataFolder::at(tmp.path().join("data")).unwrap();
        Self {
            raw: RawStore::open(&folder).unwrap(),
            _tmp: tmp,
            now: Cell::new("2030-03-20T12:00:00Z".parse().unwrap()),
            limit: None,
            since: None,
        }
    }

    async fn sync(&mut self, world: &World) -> Report {
        let options = Options {
            today: jiff::tz::Offset::UTC.to_datetime(self.now.get()).date(),
            since: self.since,
            limit: self.limit,
        };
        let now = &self.now;
        let clock = move || {
            now.set(now.get() + SignedDuration::from_millis(10));
            now.get()
        };
        sync_garmin(world, &mut self.raw, options, &clock, &mut |_| {})
            .await
            .unwrap()
    }

    fn wait(&self, hours: i64) {
        self.now
            .set(self.now.get() + SignedDuration::from_hours(hours));
    }

    fn items(&self, kind: &str) -> Vec<String> {
        self.raw.items(Source::Garmin, kind).unwrap()
    }
}

fn days(from: Date, count: i64) -> Vec<Date> {
    (0..count)
        .map(|n| from.saturating_add(SignedDuration::from_hours(24 * n)))
        .collect()
}

#[tokio::test]
async fn the_first_sync_finds_where_history_starts() {
    let start = date(2030, 1, 10);
    let world = World::new(start, days(start, 70));
    let mut home = Home::new();
    let report = home.sync(&world).await;
    assert_eq!(report.outcome, Outcome::Complete);
    assert_eq!(report.history_from, Some(start));
    let summaries = home.items("daily_summary");
    assert_eq!(summaries.first().unwrap(), "2030-01-10");
    assert_eq!(summaries.last().unwrap(), "2030-03-20");
    assert_eq!(summaries.len(), 70);
    for kind in ["sleep", "hrv", "heart_rate", "stress", "training_status"] {
        assert_eq!(home.items(kind), summaries, "{kind}");
    }
    assert_eq!(
        home.items("body_battery_month"),
        ["2030-01", "2030-02", "2030-03"]
    );
}

#[tokio::test]
async fn data_from_a_device_since_removed_is_found() {
    let mut worn = days(date(2027, 10, 1), 10);
    worn.extend(days(date(2030, 3, 1), 5));
    let world = World::new(date(2030, 3, 1), worn);
    let mut home = Home::new();
    home.sync(&world).await;
    let summaries = home.items("daily_summary");
    // Weeks have no exact first day, so a few days more are asked for.
    assert_eq!(summaries.first().unwrap(), "2027-09-25");
    assert_eq!(home.items("sleep").len(), 15);
}

#[tokio::test]
async fn nothing_on_the_account_is_not_a_failure() {
    let mut world = World::new(TODAY, Vec::new());
    world.registered = None;
    let mut home = Home::new();
    let report = home.sync(&world).await;
    assert_eq!(report.outcome, Outcome::Complete);
    assert_eq!(report.history_from, None);
}

#[tokio::test]
async fn days_without_the_watch_cost_one_read() {
    let world = World::new(date(2030, 3, 1), vec![date(2030, 3, 2)]);
    let mut home = Home::new();
    home.sync(&world).await;
    assert_eq!(home.items("daily_summary").len(), 20);
    assert_eq!(home.items("sleep"), ["2030-03-02"]);
    assert_eq!(home.items("stress"), ["2030-03-02"]);
}

#[tokio::test]
async fn a_sync_stopped_anywhere_carries_on_without_asking_twice() {
    let start = date(2030, 2, 1);
    let world = World::new(start, days(start, 48));
    *world.activities.borrow_mut() = (1..=130)
        .rev()
        .map(|id| (id, date(2030, 2, 1 + i8::try_from(id / 10).unwrap()), true))
        .collect();
    let mut whole = Home::new();
    whole.sync(&world).await;
    let expected: HashSet<String> = world.asked().iter().map(|a| format!("{a:?}")).collect();

    let mut home = Home::new();
    home.limit = Some(7);
    let mut runs = 0;
    while home.sync(&world).await.outcome == Outcome::Limit {
        runs += 1;
        assert!(runs < 1_000, "it never ends");
    }
    let mut asked: Vec<String> = world
        .asked()
        .iter()
        // Each sync looks at the list first: something may be new. This
        // month's and today's answers can still change.
        .filter(|ask| match ask {
            Ask::Activities(_) => false,
            Ask::BodyBattery(_, to)
            | Ask::HrvNights(_, to)
            | Ask::Readiness(_, to)
            | Ask::MaxMetrics(_, to)
            | Ask::WeighIns(_, to) => *to < date(2030, 3, 1),
            Ask::DailySummary(d)
            | Ask::Sleep(d)
            | Ask::Hrv(d)
            | Ask::HeartRate(d)
            | Ask::Stress(d)
            | Ask::TrainingStatus(d) => *d < date(2030, 3, 19),
            _ => true,
        })
        .map(|ask| format!("{ask:?}"))
        .collect();
    let total = asked.len();
    asked.sort();
    asked.dedup();
    assert_eq!(asked.len(), total, "something was asked twice");
    for kind in [
        "activity",
        "activity_fit",
        "daily_summary",
        "sleep",
        "hrv_month",
    ] {
        assert_eq!(home.items(kind), whole.items(kind), "{kind}");
    }
    assert!(asked.iter().all(|ask| expected.contains(ask)));
}

#[tokio::test]
async fn a_day_is_asked_again_until_it_settles() {
    let start = date(2030, 3, 1);
    let mut world = World::new(start, Vec::new());
    let mut home = Home::new();
    home.sync(&world).await;
    assert_eq!(home.items("sleep").len(), 0);
    // The watch syncs two days late.
    world.worn = vec![TODAY];
    home.wait(48);
    home.sync(&world).await;
    assert_eq!(home.items("sleep"), ["2030-03-20"]);
    // A month later nothing from then is asked for again, after one last
    // look at what had not settled.
    home.wait(24 * 30);
    home.sync(&world).await;
    world.asked();
    home.wait(24);
    home.sync(&world).await;
    let old = |ask: &Ask| matches!(ask, Ask::DailySummary(d) if *d < date(2030, 4, 1));
    assert!(!world.asked().iter().any(old));
}

#[tokio::test]
async fn a_watch_that_uploads_after_a_long_gap_fills_every_day_of_it() {
    let start = date(2030, 3, 1);
    let mut world = World::new(start, days(start, 20));
    let mut home = Home::new();
    home.sync(&world).await;
    // Synced every day, but the watch uploads nothing for twelve days.
    for _ in 0..12 {
        home.wait(24);
        home.sync(&world).await;
    }
    assert_eq!(home.items("sleep").len(), 20);
    world.asked();

    // Then it uploads everything. The sync is stopped again and again, and
    // the newest days come in first.
    world.worn = days(start, 32);
    home.wait(1);
    home.limit = Some(5);
    while home.sync(&world).await.outcome == Outcome::Limit {}
    assert_eq!(home.items("sleep").len(), 32);
    let asked = world.asked();
    let times = |day| {
        let summary = Ask::DailySummary(day);
        asked.iter().filter(|ask| **ask == summary).count()
    };
    // The last day before the gap was only partly uploaded then.
    assert_eq!(times(TODAY), 1);
    // The day before it was complete.
    assert_eq!(times(date(2030, 3, 19)), 0);

    // And that was the last time.
    home.limit = None;
    home.wait(24);
    home.sync(&world).await;
    let old = |ask: &Ask| matches!(ask, Ask::DailySummary(d) if *d < date(2030, 3, 25));
    assert!(!world.asked().iter().any(old));
}

#[tokio::test]
async fn asked_to_slow_down_or_log_in_it_stops_at_once() {
    for (err, outcome) in [
        (ReadError::RateLimited, Outcome::RateLimited),
        (ReadError::LoginRequired, Outcome::LoginRequired),
    ] {
        let mut world = World::new(date(2030, 3, 1), days(date(2030, 3, 1), 20));
        world.trouble = Box::new(move |ask| matches!(ask, Ask::Sleep(_)).then(|| err.clone()));
        let mut home = Home::new();
        assert_eq!(home.sync(&world).await.outcome, outcome);
        let sleeps = |ask: &&Ask| matches!(ask, Ask::Sleep(_));
        let asked = world.asked();
        assert_eq!(asked.iter().filter(sleeps).count(), 1);
        assert!(matches!(asked.last(), Some(Ask::Sleep(_))));
    }
}

#[tokio::test]
async fn one_failure_is_reported_and_asked_again_next_time() {
    let day = date(2030, 3, 5);
    let mut world = World::new(date(2030, 3, 1), days(date(2030, 3, 1), 20));
    world.trouble =
        Box::new(move |ask| (ask == Ask::Sleep(day)).then(|| ReadError::Failed("oh".into())));
    let mut home = Home::new();
    let report = home.sync(&world).await;
    assert_eq!((report.outcome, report.failed), (Outcome::Complete, 1));
    assert_eq!(report.problems[0].item, "2030-03-05");
    assert!(!home.items("sleep").contains(&day.to_string()));
    world.trouble = Box::new(|_| None);
    assert_eq!(home.sync(&world).await.failed, 0);
    assert!(home.items("sleep").contains(&day.to_string()));
}

#[tokio::test]
async fn a_service_that_is_down_is_left_alone() {
    let mut world = World::new(TODAY, Vec::new());
    world.trouble = Box::new(|_| Some(ReadError::Failed("down".into())));
    let report = Home::new().sync(&world).await;
    assert_eq!((report.outcome, report.reads), (Outcome::Failing, 5));
}

#[tokio::test]
async fn no_activity_is_missed_when_a_page_fails_or_the_list_grows() {
    let day = date(2030, 3, 10);
    let mut world = World::new(day, Vec::new());
    let batch = |ids: std::ops::RangeInclusive<u64>| ids.rev().map(move |id| (id, day, true));
    *world.activities.borrow_mut() = batch(1..=150).collect();
    let mut home = Home::new();
    home.sync(&world).await;
    assert_eq!(home.items("activity").len(), 150);

    // 250 more, and the second page fails.
    *world.activities.borrow_mut() = batch(1..=400).collect();
    world.trouble =
        Box::new(|ask| (ask == Ask::Activities(100)).then(|| ReadError::Failed("oh".into())));
    assert_eq!(home.sync(&world).await.failed, 1);
    world.trouble = Box::new(|_| None);
    home.sync(&world).await;
    assert_eq!(home.items("activity").len(), 400);

    // All known now: one page is enough.
    world.asked();
    home.sync(&world).await;
    let lists = |ask: &&Ask| matches!(ask, Ask::Activities(_));
    assert_eq!(world.asked().iter().filter(lists).count(), 1);
}

#[tokio::test]
async fn an_earlier_since_still_leads_to_all_activities_later() {
    let world = World::new(date(2030, 1, 1), Vec::new());
    *world.activities.borrow_mut() = (1..=150)
        .rev()
        .map(|id| (id, date(2030, if id > 100 { 3 } else { 1 }, 5), true))
        .collect();
    let mut home = Home::new();
    home.since = Some(date(2030, 3, 1));
    home.sync(&world).await;
    assert_eq!(home.items("activity").len(), 50);
    assert_eq!(home.items("daily_summary").len(), 20);
    home.since = None;
    home.sync(&world).await;
    assert_eq!(home.items("activity").len(), 150);
}

#[tokio::test]
async fn charts_are_fetched_only_when_there_is_no_recording() {
    let world = World::new(date(2030, 3, 1), Vec::new());
    *world.activities.borrow_mut() =
        vec![(2, date(2030, 3, 2), true), (1, date(2030, 3, 2), false)];
    let mut home = Home::new();
    home.sync(&world).await;
    assert_eq!(home.items("activity_fit"), ["1", "2"]);
    assert_eq!(home.items("activity_details"), ["1"]);
}

#[tokio::test]
async fn garmin_s_exercise_list_is_read_once_a_week() {
    let world = World::new(TODAY, days(TODAY, 1));
    let mut home = Home::new();
    home.sync(&world).await;
    assert_eq!(home.items("exercise_catalog"), ["garmin"]);
    let catalog_asks =
        |asked: Vec<Ask>| asked.iter().filter(|a| **a == Ask::ExerciseCatalog).count();
    assert_eq!(catalog_asks(world.asked()), 1);
    home.wait(24);
    home.sync(&world).await;
    assert_eq!(catalog_asks(world.asked()), 0);
    home.wait(24 * 7);
    home.sync(&world).await;
    assert_eq!(catalog_asks(world.asked()), 1);
}
