//! Garmin: daily wellness, and activities with their FIT files.

use std::collections::BTreeMap;
use std::future::Future;

use connectstack::activities::{ActivityQuery, DetailsOptions};
use connectstack::ids::ActivityId;
use connectstack::{Client, DateRange, Error, Object};
use fitcoach_store::{Content, RawError, RawStore, Source};
use jiff::civil::Date;
use jiff::{SignedDuration, Timestamp};
use serde_json::Value;

use crate::run::{
    Halt, Options, RECHECK_RECENT, ReadError, Report, Run, days_after, list, utc_day,
};

const PAGE: u32 = 100;
/// A server that never sends a short page must not keep us busy for ever.
const MOST_PAGES: u32 = 1_000;
/// What changes rarely is asked for about once a day.
const DAILY: SignedDuration = SignedDuration::from_hours(20);
/// Garmin's exercise list changes a few times a year.
const WEEKLY: SignedDuration = SignedDuration::from_hours(24 * 7);
/// The most weeks Garmin's weekly totals cover in one read.
const WEEKS: u32 = 52;
/// Looking for data older than the oldest known: stop after this many years
/// without any.
const EMPTY_YEARS: u32 = 3;

/// Something to read from Garmin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GarminAsk {
    /// Units, physical data, sleep times.
    UserSettings,
    /// The account's devices, with the day each was registered.
    Devices,
    /// The device that last uploaded, and when.
    LastUpload,
    /// Heart-rate zones per sport.
    HrZones,
    /// Garmin's exercise list: two public files, as connectstack reads
    /// them. No account data.
    ExerciseCatalog,
    /// Step totals for the 52 weeks up to a day; weeks without data
    /// are left out.
    WeeklySteps(Date),
    /// Body battery, first to last day: a month at most.
    BodyBattery(Date, Date),
    /// Nightly HRV summaries, first to last day.
    HrvNights(Date, Date),
    /// Training readiness, first to last day.
    Readiness(Date, Date),
    /// VO2 max estimates, first to last day.
    MaxMetrics(Date, Date),
    /// Weigh-ins, first to last day.
    WeighIns(Date, Date),
    /// A day's totals.
    DailySummary(Date),
    /// A night's sleep.
    Sleep(Date),
    /// A night's HRV readings.
    Hrv(Date),
    /// A day's heart-rate readings.
    HeartRate(Date),
    /// A day's stress readings.
    Stress(Date),
    /// Training status as of a day.
    TrainingStatus(Date),
    /// Activities, newest first, skipping this many.
    Activities(u32),
    /// One activity.
    Activity(ActivityId),
    /// An activity's laps.
    Splits(ActivityId),
    /// A strength activity's sets.
    ExerciseSets(ActivityId),
    /// The FIT file the device recorded.
    Fit(ActivityId),
    /// An activity's samples as Garmin charts them.
    Details(ActivityId),
}

/// Garmin, or a stand-in for tests.
pub trait Garmin {
    /// Reads one thing.
    fn read(&self, ask: GarminAsk) -> impl Future<Output = Result<Content, ReadError>>;
}

impl Garmin for Client {
    async fn read(&self, ask: GarminAsk) -> Result<Content, ReadError> {
        use GarminAsk as Ask;
        let range = |from, to| DateRange::new(from, to);
        Ok(match ask {
            Ask::UserSettings => one(self.user_settings().await?.into_object()),
            Ask::Devices => many(
                self.devices().await?,
                connectstack::devices::Device::into_object,
            ),
            Ask::LastUpload => maybe(
                self.device_last_used()
                    .await?
                    .map(connectstack::devices::LastUsedDevice::into_object),
            ),
            Ask::HrZones => many(
                self.hr_zones().await?,
                connectstack::training::HrZones::into_object,
            ),
            Ask::ExerciseCatalog => Content::Json(
                serde_json::to_value(self.exercises().await?)
                    .map_err(|err| ReadError::Failed(err.to_string()))?,
            ),
            // No method in connectstack for the next three yet.
            Ask::WeeklySteps(end) => {
                let path = format!("/usersummary-service/stats/steps/weekly/{end}/{WEEKS}");
                Content::Json(self.get_json(&path, &[]).await?)
            }
            Ask::HrvNights(from, to) => {
                let path = format!("/hrv-service/hrv/daily/{from}/{to}");
                Content::Json(self.get_json(&path, &[]).await?)
            }
            Ask::Readiness(from, to) => {
                let path = format!("/metrics-service/metrics/trainingreadiness/{from}/{to}");
                Content::Json(self.get_json(&path, &[]).await?)
            }
            Ask::BodyBattery(from, to) => many(self.body_battery(range(from, to)?).await?, |d| {
                d.into_object()
            }),
            Ask::MaxMetrics(from, to) => many(self.max_metrics(range(from, to)?).await?, |d| {
                d.into_object()
            }),
            Ask::WeighIns(from, to) => one(self.weigh_ins(range(from, to)?).await?.into_object()),
            Ask::DailySummary(day) => maybe(
                self.daily_summary(day)
                    .await?
                    .map(connectstack::wellness::DailySummary::into_object),
            ),
            Ask::Sleep(day) => maybe(
                self.sleep(day)
                    .await?
                    .map(connectstack::wellness::Sleep::into_object),
            ),
            Ask::Hrv(day) => maybe(
                self.hrv(day)
                    .await?
                    .map(connectstack::wellness::Hrv::into_object),
            ),
            Ask::HeartRate(day) => maybe(
                self.heart_rates(day)
                    .await?
                    .map(connectstack::wellness::HeartRates::into_object),
            ),
            Ask::Stress(day) => maybe(
                self.stress(day)
                    .await?
                    .map(connectstack::wellness::Stress::into_object),
            ),
            Ask::TrainingStatus(day) => maybe(
                self.training_status(day)
                    .await?
                    .map(connectstack::training::TrainingStatus::into_object),
            ),
            Ask::Activities(skip) => {
                let query = ActivityQuery::latest(PAGE).skip(skip);
                many(
                    self.activities(&query).await?,
                    connectstack::activities::ActivitySummary::into_object,
                )
            }
            Ask::Activity(id) => one(self.activity(id).await?.into_object()),
            Ask::Splits(id) => one(self.activity_splits(id).await?.into_object()),
            Ask::ExerciseSets(id) => one(self.exercise_sets(id).await?.into_object()),
            Ask::Details(id) => one(self
                .activity_details(id, DetailsOptions::default())
                .await?
                .into_object()),
            Ask::Fit(id) => {
                let bytes = self.original_file(id).await?;
                // Bytes 8 to 11 of every FIT file. An upload can also be
                // GPX or TCX, which Garmin's own samples then cover.
                if bytes.get(8..12) != Some(b".FIT") {
                    return Err(ReadError::NotFound);
                }
                Content::Fit(bytes)
            }
        })
    }
}

fn one(object: Object) -> Content {
    Content::Json(Value::Object(object.into_map()))
}

fn maybe(object: Option<Object>) -> Content {
    object.map_or(Content::Json(Value::Null), one)
}

fn many<T>(items: Vec<T>, object: impl Fn(T) -> Object) -> Content {
    let items = items.into_iter();
    Content::Json(items.map(|i| Value::Object(object(i).into_map())).collect())
}

impl From<Error> for ReadError {
    fn from(err: Error) -> Self {
        match err {
            Error::NotFound => Self::NotFound,
            Error::RateLimited { .. } => Self::RateLimited,
            Error::LoginRequired { .. } | Error::LoginCoolingDown { .. } => Self::LoginRequired,
            err => Self::Failed(err.to_string()),
        }
    }
}

/// Brings the store up to date with Garmin, newest first.
///
/// `note` is told which month is being fetched.
///
/// # Errors
///
/// Only if the raw store fails. Trouble with Garmin is in the [`Report`].
pub async fn sync(
    garmin: &impl Garmin,
    raw: &mut RawStore,
    options: Options,
    clock: &dyn Fn() -> Timestamp,
    note: &mut dyn FnMut(&str),
) -> Result<Report, RawError> {
    let mut run = Run::new(raw, Source::Garmin, options, clock);
    let result = everything(garmin, &mut run, note).await;
    run.finish(result)
}

async fn everything(
    garmin: &impl Garmin,
    run: &mut Run<'_>,
    note: &mut dyn FnMut(&str),
) -> Result<(), Halt> {
    for (kind, ask) in [
        ("user_settings", GarminAsk::UserSettings),
        ("devices", GarminAsk::Devices),
        ("hr_zones", GarminAsk::HrZones),
    ] {
        if run.older_than(kind, "self", DAILY)? {
            run.ask(kind, "self", garmin.read(ask)).await?;
        }
    }
    if run.older_than("exercise_catalog", "garmin", WEEKLY)? {
        let read = garmin.read(GarminAsk::ExerciseCatalog);
        run.ask("exercise_catalog", "garmin", read).await?;
    }
    if run.older_than("last_upload", "self", RECHECK_RECENT)? {
        let read = garmin.read(GarminAsk::LastUpload);
        run.ask("last_upload", "self", read).await?;
    }
    let activities = activities(garmin, run).await?;
    let wellness = first_wellness_day(garmin, run).await?;
    let first_activity = activities.values().map(|a| a.day).min();
    run.report.history_from = wellness.into_iter().chain(first_activity).min();
    let Some(mut first) = run.report.history_from else {
        return Ok(());
    };
    if let Some(since) = run.options.since {
        first = first.max(since);
    }
    let wellness = wellness.map(|day| day.max(first));
    let mut watch = Watch::new(run)?;

    let mut month = run.options.today.first_of_month();
    while month >= first.first_of_month() {
        let from = month.max(first);
        let to = month.last_of_month().min(run.options.today);
        note(&month_name(month));
        if let Some(wellness) = wellness.filter(|day| *day <= to) {
            wellness_month(garmin, run, &mut watch, from.max(wellness), to).await?;
        }
        let name = month_name(month);
        if run.due("weigh_ins_month", &name, month.last_of_month())? {
            let ask = GarminAsk::WeighIns(month, to);
            run.ask("weigh_ins_month", &name, garmin.read(ask)).await?;
        }
        let in_month = activities
            .iter()
            .rev()
            .filter(|(_, a)| a.day >= from && a.day.first_of_month() == month);
        for (id, about) in in_month {
            activity(garmin, run, *id, about).await?;
        }
        month = days_after(month, -1).first_of_month();
    }
    Ok(())
}

/// `2030-01`: how a month is named in the store.
fn month_name(month: Date) -> String {
    month.strftime("%Y-%m").to_string()
}

/// When the watch's data was first seen. A watch can go days without
/// uploading, and it uploads in order: once a later day has data, a day's
/// next answer is its last.
struct Watch {
    /// For each day with data.
    seen: BTreeMap<Date, Timestamp>,
    /// The earliest of the days after the one being read. Days are read
    /// newest first.
    later: Option<Timestamp>,
}

impl Watch {
    fn new(run: &Run<'_>) -> Result<Self, Halt> {
        let mut seen = BTreeMap::new();
        // Oldest answer first, so the first one with data is kept.
        for (item, at, summary) in run.first_seen("daily_summary")? {
            if has_data(&summary)
                && let Ok(day) = item.parse()
            {
                seen.entry(day).or_insert(at);
            }
        }
        Ok(Self { seen, later: None })
    }

    /// Moves on from `day` to the day before it.
    fn passed(&mut self, run: &mut Run<'_>, day: Date) -> Result<(), Halt> {
        let item = day.to_string();
        let mut at = self.seen.get(&day).copied();
        if at.is_none()
            && run
                .latest_json("daily_summary", &item)?
                .is_some_and(|s| has_data(&s))
        {
            at = run.fetched_at("daily_summary", &item)?;
        }
        self.later = self.later.into_iter().chain(at).min();
        Ok(())
    }
}

/// Whether a day's summary says the watch recorded something.
fn has_data(summary: &Value) -> bool {
    summary["includesWellnessData"] == Value::Bool(true)
}

/// One month of wellness. What Garmin serves by the month is read by the
/// month; the rest is read by the day, and only for days that can have it.
async fn wellness_month(
    garmin: &impl Garmin,
    run: &mut Run<'_>,
    watch: &mut Watch,
    from: Date,
    to: Date,
) -> Result<(), Halt> {
    let month = to.first_of_month();
    let name = month_name(month);
    // From the first of the month, so the answer never depends on `since`.
    for (kind, ask) in [
        ("hrv_month", GarminAsk::HrvNights(month, to)),
        ("training_readiness_month", GarminAsk::Readiness(month, to)),
        ("body_battery_month", GarminAsk::BodyBattery(month, to)),
        ("max_metrics_month", GarminAsk::MaxMetrics(month, to)),
    ] {
        if run.due_since(kind, &name, month.last_of_month(), watch.later)? {
            run.ask(kind, &name, garmin.read(ask)).await?;
        }
    }
    let nights: Vec<Date> = run
        .latest_json("hrv_month", &name)?
        .iter()
        .flat_map(|answer| list(&answer["hrvSummaries"]))
        .filter_map(|night| date(&night["calendarDate"]))
        .collect();

    let mut day = to;
    while day >= from {
        wellness_day(garmin, run, day, nights.contains(&day), watch.later).await?;
        watch.passed(run, day)?;
        day = days_after(day, -1);
    }
    Ok(())
}

async fn wellness_day(
    garmin: &impl Garmin,
    run: &mut Run<'_>,
    day: Date,
    has_hrv: bool,
    later: Option<Timestamp>,
) -> Result<(), Halt> {
    let item = day.to_string();
    if run.due_since("daily_summary", &item, day, later)? {
        let read = garmin.read(GarminAsk::DailySummary(day));
        run.ask("daily_summary", &item, read).await?;
    }
    if has_hrv && run.due_since("hrv", &item, day, later)? {
        run.ask("hrv", &item, garmin.read(GarminAsk::Hrv(day)))
            .await?;
    }
    // The summary says what else there can be. A field it does not have at
    // all says nothing, so then we ask.
    let Some(summary) = run.latest_json("daily_summary", &item)? else {
        return Ok(());
    };
    if summary.is_null() || summary.get("includesWellnessData") == Some(&Value::Bool(false)) {
        return Ok(());
    }
    let slept = summary
        .get("sleepingSeconds")
        .is_none_or(|s| s.as_f64().is_some_and(|s| s > 0.0));
    let heart = summary.get("maxHeartRate").is_none_or(|h| !h.is_null());
    for (kind, ask, possible) in [
        ("sleep", GarminAsk::Sleep(day), slept),
        ("heart_rate", GarminAsk::HeartRate(day), heart),
        ("stress", GarminAsk::Stress(day), true),
        ("training_status", GarminAsk::TrainingStatus(day), true),
    ] {
        if possible && run.due_since(kind, &item, day, later)? {
            run.ask(kind, &item, garmin.read(ask)).await?;
        }
    }
    Ok(())
}

/// The first day with wellness data: the day the oldest device was
/// registered, or earlier if Garmin has step totals from before that (a
/// device since removed from the account).
async fn first_wellness_day(garmin: &impl Garmin, run: &mut Run<'_>) -> Result<Option<Date>, Halt> {
    let mut first = run
        .latest_json("devices", "self")?
        .iter()
        .flat_map(list)
        .filter_map(|device| date(&device["registeredDate"]))
        .min();
    let mut end = first.map_or(run.options.today, |day| days_after(day, -1));
    let mut empty = 0;
    while empty < EMPTY_YEARS {
        let item = end.to_string();
        if !run.has("steps_weekly", &item)? {
            let read = garmin.read(GarminAsk::WeeklySteps(end));
            run.ask("steps_weekly", &item, read).await?;
        }
        let Some(weeks) = run.latest_json("steps_weekly", &item)? else {
            // It could not be read. The next sync asks again.
            break;
        };
        let oldest = list(&weeks)
            .iter()
            .filter(|week| {
                week["values"]["totalSteps"]
                    .as_f64()
                    .is_some_and(|s| s > 0.0)
            })
            .filter_map(|week| date(&week["calendarDate"]))
            .min();
        // A week is named by one of its days, so it can start up to six
        // days earlier.
        match oldest.map(|week| days_after(week, -6)) {
            Some(week) if first.is_none_or(|known| week < known) => {
                first = Some(week);
                end = days_after(week, -1);
                empty = 0;
            }
            _ => {
                end = days_after(end, -7 * i64::from(WEEKS));
                empty += 1;
            }
        }
    }
    Ok(first)
}

/// What the activity list says about an activity.
struct About {
    day: Date,
    strength: bool,
}

/// Every activity on the account. Reads the list until the pages hold only
/// activities already fetched; the first time, to its end.
async fn activities(
    garmin: &impl Garmin,
    run: &mut Run<'_>,
) -> Result<BTreeMap<ActivityId, About>, Halt> {
    const KIND: &str = "activity_pages";
    // Until the end was seen once, a page of known ones proves nothing.
    let complete = run.history(KIND)?.iter().any(is_last);
    for page in 0..MOST_PAGES {
        let read = garmin.read(GarminAsk::Activities(page * PAGE));
        let Some(Content::Json(answer)) = run.ask(KIND, &page.to_string(), read).await? else {
            // Going on would fetch the newest ones, and the next sync would
            // then stop before reaching those on the page we missed.
            return Ok(BTreeMap::new());
        };
        if is_last(&answer) {
            break;
        }
        let mut known = true;
        for id in list(&answer).iter().filter_map(activity_id) {
            known &= run.has("activity", &id.to_string())?;
        }
        if complete && known {
            break;
        }
    }
    let mut found = BTreeMap::new();
    // Every page ever read, not only the latest of each: activities move to
    // later pages as new ones arrive.
    for page in run.history(KIND)? {
        for entry in list(&page) {
            let day = entry["startTimeLocal"].as_str().and_then(|s| s.get(..10));
            let day = day.and_then(|day| day.parse().ok());
            if let (Some(id), Some(day)) = (activity_id(entry), day) {
                let strength = entry["activityType"]["typeKey"] == "strength_training";
                found.insert(id, About { day, strength });
            }
        }
    }
    Ok(found)
}

fn is_last(page: &Value) -> bool {
    list(page).len() < PAGE as usize
}

fn activity_id(entry: &Value) -> Option<ActivityId> {
    ActivityId::new(entry["activityId"].as_u64()?).ok()
}

async fn activity(
    garmin: &impl Garmin,
    run: &mut Run<'_>,
    id: ActivityId,
    about: &About,
) -> Result<(), Halt> {
    let item = id.to_string();
    for (kind, ask, possible) in [
        ("activity", GarminAsk::Activity(id), true),
        ("activity_splits", GarminAsk::Splits(id), true),
        ("exercise_sets", GarminAsk::ExerciseSets(id), about.strength),
    ] {
        if possible && run.due(kind, &item, about.day)? {
            run.ask(kind, &item, garmin.read(ask)).await?;
        }
    }
    // The recording itself never changes, so one is enough.
    let mut recorded = matches!(run.latest("activity_fit", &item)?, Some(Content::Fit(_)));
    if !recorded && run.due("activity_fit", &item, about.day)? {
        let answer = run
            .ask("activity_fit", &item, garmin.read(GarminAsk::Fit(id)))
            .await?;
        recorded = matches!(answer, Some(Content::Fit(_)));
    }
    // Garmin's charts are drawn from the recording. They are only worth
    // having when there is no recording.
    if !recorded && run.due("activity_details", &item, about.day)? {
        let read = garmin.read(GarminAsk::Details(id));
        run.ask("activity_details", &item, read).await?;
    }
    Ok(())
}

/// A date as Garmin writes it: text, or milliseconds.
fn date(value: &Value) -> Option<Date> {
    if let Some(ms) = value.as_i64() {
        let at = Timestamp::from_millisecond(ms).ok()?;
        return Some(utc_day(at));
    }
    value.as_str()?.get(..10)?.parse().ok()
}
