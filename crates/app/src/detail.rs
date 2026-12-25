//! One session in detail, sessions at the same effort, and weight and steps
//! as 7-day averages (ADR-0014).

use std::collections::BTreeMap;

use clap::Args;
use fitcoach_api::Limit;
use fitcoach_core::effort::{self, Effort, Output, Period};
use fitcoach_core::samples::{self, Sample};
use fitcoach_core::session::{self, Band, Bout, Class, Lap, Part};
use fitcoach_core::{Sport, body, threshold as limits};
use fitcoach_store::{ActivityRow, Content, DataFolder, Range, RawStore, Source};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use serde_json::{Value, json};

use crate::fail::AppError;
use crate::{list, threshold};

/// At most this many laps, bouts and class blocks are written out.
const ROWS: usize = 30;
const EFFORTS: u32 = 12;
const BLOCKS: u32 = 8;

/// Which session, and which heart rates to look for.
#[derive(Debug, Args)]
pub(crate) struct AskedSession {
    /// The id of an activity or a recording. Otherwise the newest.
    #[arg(conflicts_with_all = ["date", "sport"])]
    id: Option<String>,
    /// The last session of this day.
    #[arg(long, value_name = "YYYY-MM-DD")]
    date: Option<Date>,
    /// Only this sport.
    #[arg(long, value_parser = list::sport)]
    sport: Option<Sport>,
    /// Heart rates, such as 120-130. Otherwise the athlete's `easy_hr` of
    /// that day.
    #[arg(long, value_parser = band, value_name = "LOW-HIGH")]
    hr: Option<Band>,
}

/// Which sessions to compare.
#[derive(Debug, Args)]
pub(crate) struct AskedEffort {
    /// `run`, `walk` or `ride`.
    #[arg(long, value_parser = compared)]
    sport: Sport,
    /// Heart rates, such as 120-130. Otherwise the athlete's `easy_hr` of
    /// today, for every session.
    #[arg(long, value_parser = band, value_name = "LOW-HIGH")]
    hr: Option<Band>,
    /// As of this day. Otherwise today.
    #[arg(long, value_name = "YYYY-MM-DD")]
    date: Option<Date>,
    /// Show at most this many, up to 50. Otherwise 12.
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=50))]
    limit: Option<u32>,
}

/// How far back to average.
#[derive(Debug, Args)]
pub(crate) struct AskedBody {
    /// The last day. Otherwise today.
    #[arg(long, value_name = "YYYY-MM-DD")]
    date: Option<Date>,
    /// This many times seven days, up to 52. Otherwise 8.
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=52))]
    weeks: Option<u32>,
}

fn band(text: &str) -> Result<Band, String> {
    let (low, high) = threshold::range(text)?;
    if low < 30.0 || high > 250.0 {
        return Err("heart rates are between 30 and 250".to_owned());
    }
    Ok(Band { low, high })
}

fn compared(name: &str) -> Result<Sport, String> {
    match list::sport(name) {
        Ok(sport @ (Sport::Run | Sport::Walk | Sport::Ride)) => Ok(sport),
        _ => Err("it is run, walk or ride".to_owned()),
    }
}

/// The range to use, and how the answer names it. The athlete's own when
/// none was asked for.
fn chosen(
    raw: &RawStore,
    asked: Option<Band>,
    sport: Sport,
    day: Date,
) -> Result<Option<(Band, Value)>, AppError> {
    if let Some(band) = asked {
        return Ok(Some((band, json!("asked for"))));
    }
    let all = threshold::all(raw)?;
    let easy = limits::in_force(&all, Limit::EasyHr, Some(sport), day);
    Ok(easy.and_then(|easy| {
        let band = Band {
            low: easy.low?,
            high: easy.value,
        };
        Some((band, threshold::told(easy)))
    }))
}

/// Everything read of one session.
struct Read {
    samples: Vec<Sample>,
    /// The Peloton classes in it.
    classes: Vec<Class>,
    laps: Vec<Lap>,
    /// Recordings whose samples could not be read, and why.
    unreadable: Vec<String>,
}

const fn on_foot(sport: Sport) -> bool {
    matches!(
        sport,
        Sport::Run | Sport::Walk | Sport::Hike | Sport::Snowshoe
    )
}

fn item(raw: &RawStore, source: Source, kind: &str, id: &str) -> Result<Option<Content>, AppError> {
    Ok(raw.latest(source, kind, id)?.map(|fetched| fetched.content))
}

fn look(raw: &RawStore, row: &ActivityRow, sport: Sport) -> Result<Read, AppError> {
    let mut read = Read {
        samples: Vec::new(),
        classes: Vec::new(),
        laps: Vec::new(),
        unreadable: Vec::new(),
    };
    let mut bike = Vec::new();
    for recording in std::iter::once(&row.id).chain(&row.also) {
        if let Some(id) = recording.strip_prefix("garmin:") {
            if let Some(Content::Fit(file)) = item(raw, Source::Garmin, "activity_fit", id)? {
                match samples::from_fit(&file, on_foot(sport)) {
                    Ok(found) => read.samples.extend(found),
                    // A manual entry has an empty file.
                    Err(_) if file.len() < 14 => {}
                    Err(why) => read.unreadable.push(format!("{recording}: {why}")),
                }
            }
            if let Some(Content::Json(splits)) = item(raw, Source::Garmin, "activity_splits", id)? {
                read.laps.extend(session::laps(&splits, on_foot(sport)));
            }
        } else if let Some(id) = recording.strip_prefix("peloton:") {
            let workout = item(raw, Source::Peloton, "workout", id)?;
            let graph = item(raw, Source::Peloton, "performance_graph", id)?;
            if let (Some(Content::Json(workout)), Some(Content::Json(graph))) = (workout, graph) {
                let found = samples::from_peloton(&workout, &graph);
                match session::class(&workout, &graph, &found) {
                    Some(class) => read.classes.push(class),
                    None if session::has_targets(&graph) => read.unreadable.push(format!(
                        "{recording}: its class has targets of another kind"
                    )),
                    None => {}
                }
                bike.extend(found);
            }
        }
    }
    if read.samples.is_empty() {
        read.samples = bike;
    } else {
        samples::add_bike(&mut read.samples, &bike);
    }
    Ok(read)
}

fn sport_of(row: &ActivityRow) -> Result<Sport, AppError> {
    list::sport(&row.sport).map_err(|_| AppError::internal("a record has an unknown sport"))
}

fn day_of(row: &ActivityRow) -> Result<Date, AppError> {
    let day = row.start_local.get(..10).and_then(|day| day.parse().ok());
    day.ok_or_else(|| AppError::internal("a record has an unknown date"))
}

/// One session in detail.
pub(crate) fn session(folder: &DataFolder, asked: &AskedSession) -> Result<Value, AppError> {
    let (reader, up_to_date) = list::open(folder)?;
    let raw = RawStore::open_existing(folder)?
        .ok_or_else(|| AppError::invalid("there is no original data yet"))?;
    let (row, others) = if let Some(id) = &asked.id {
        let row = reader.activity(id)?;
        let row = row.ok_or_else(|| AppError::invalid(format!("there is no session {id}")))?;
        (row, Vec::new())
    } else {
        let range = Range {
            since: asked.date,
            until: asked.date,
            limit: if asked.date.is_some() { 20 } else { 1 },
        };
        let mut rows = reader.activities(range, asked.sport.map(Sport::name))?.rows;
        if rows.is_empty() {
            return Err(AppError::invalid("there is no such session"));
        }
        let others = rows.split_off(1);
        let row = rows.pop();
        (row.ok_or_else(|| AppError::internal("no session"))?, others)
    };
    let sport = sport_of(&row)?;
    let read = look(&raw, &row, sport)?;
    let mut value = json!({
        "up_to_date": up_to_date,
        "session": list::activity(&row),
        "garmin_moving_min": row.moving_s.map(minutes),
    });
    if !others.is_empty() {
        value["others_that_day"] = others
            .iter()
            .map(|o| json!({ "id": o.id, "start_local": o.start_local, "sport": o.sport, "title": o.title }))
            .collect();
    }
    if !read.unreadable.is_empty() {
        value["unreadable"] = json!(read.unreadable);
    }
    // Whether the inside is known at all.
    let measured = session::time(&read.samples, |_| true);
    value["measured_min"] = minutes(measured);
    if measured > 0.0 {
        let band = chosen(&raw, asked.hr, sport, day_of(&row)?)?;
        value["heart_rate"] = heart_rate(&read.samples, measured, band);
        inside(&mut value, &read.samples, sport);
    }
    if !read.laps.is_empty() {
        rows(&mut value, "laps", &read.laps, |lap| lap_line(lap, sport));
    }
    if !read.classes.is_empty() {
        value["class"] = read.classes.iter().map(class).collect();
    }
    Ok(value)
}

/// Adds a list with one short line each, and how many were left out.
fn rows<T>(value: &mut Value, name: &str, all: &[T], line: impl Fn(&T) -> String) {
    value[name] = all.iter().take(ROWS).map(line).collect();
    if all.len() > ROWS {
        value[format!("{name}_left_out")] = json!(all.len() - ROWS);
    }
}

fn heart_rate(samples: &[Sample], measured: f64, band: Option<(Band, Value)>) -> Value {
    let known = session::time(samples, |s| s.hr.is_some());
    let mut value = json!({ "known_pct": list::rounded(known / measured * 100.0, 0) });
    let Some((band, from)) = band.filter(|_| known > 0.0) else {
        return value;
    };
    let found = session::in_band(samples, band);
    value["range"] = json!({
        "low": list::rounded(band.low, 0),
        "high": list::rounded(band.high, 0),
        "from": from,
    });
    value["below_min"] = minutes_1(found.below);
    value["inside_min"] = minutes_1(found.inside);
    value["above_min"] = minutes_1(found.above);
    value["longest_above_min"] = minutes_1(found.longest_above);
    value
}

/// Thirds, running and walking, and form.
fn inside(value: &mut Value, samples: &[Sample], sport: Sport) {
    let by_power = sport == Sport::Ride;
    if let Some(thirds) = session::thirds(samples) {
        value["thirds"] = thirds.iter().map(|third| part(third, sport)).collect();
        if matches!(sport, Sport::Run | Sport::Ride) {
            let [first, _, last] = &thirds;
            let change = session::per_beat_change(first, last, by_power);
            value["per_heartbeat_change_pct"] = json!(change.map(|pct| list::rounded(pct, 1)));
        }
    }
    if sport != Sport::Run {
        return;
    }
    let bouts = session::bouts(samples);
    if bouts.is_empty() {
        value["running"] = Value::Null;
        return;
    }
    let times = |running: bool| {
        let of_kind = bouts.iter().filter(|bout| bout.running == running);
        of_kind.map(|bout| bout.part.seconds).collect::<Vec<_>>()
    };
    let (run, walked) = (times(true), times(false));
    let ran: Vec<Sample> = samples
        .iter()
        .filter(|s| session::is_running(s) == Some(true))
        .copied()
        .collect();
    let start = samples.first().map_or(0, |sample| sample.at);
    let form = session::part(&ran, start);
    let mut running = json!({
        "run_min": minutes_1(run.iter().fold(0.0, |sum, one| sum + one)),
        "walk_min": minutes_1(walked.iter().fold(0.0, |sum, one| sum + one)),
        "run_bouts": run.len(),
        "longest_run_min": minutes_1(run.iter().copied().fold(0.0, f64::max)),
        "while_running": {
            "pace_min_km": form.speed.and_then(pace),
            "avg_hr": whole(form.hr),
            "cadence": whole(form.cadence),
            "power_w": whole(form.power),
            "left_pct": one(form.left_pct),
            "ground_contact_ms": whole(form.contact_ms),
            "bounce_mm": whole(form.bounce_mm),
            "step_cm": whole(form.step_mm.map(|mm| mm / 10.0)),
        },
    });
    if bouts.len() > 1 {
        rows(&mut running, "bouts", &bouts, bout_line);
    }
    value["running"] = running;
}

fn part(part: &Part, sport: Sport) -> Value {
    let mut value = json!({
        "min": minutes(part.seconds),
        "avg_hr": whole(part.hr),
        "max_hr": whole(part.max_hr),
    });
    let extra = [
        ("cadence", whole(part.cadence)),
        ("power_w", whole(part.power)),
        ("climb_m", whole(part.climb)),
        ("resistance_pct", whole(part.resistance)),
        (
            "pace_min_km",
            json!(part.speed.filter(|_| on_foot(sport)).and_then(pace)),
        ),
        (
            "km_h",
            one(part.speed.filter(|_| !on_foot(sport)).map(|s| s * 3.6)),
        ),
    ];
    for (name, known) in extra {
        if !known.is_null() {
            value[name] = known;
        }
    }
    value
}

/// Such as `5:00 run 4:30, 8:12/km, hr 131 max 136, cadence 152`.
fn bout_line(bout: &Bout) -> String {
    let kind = if bout.running { "run" } else { "walk" };
    let part = &bout.part;
    format!(
        "{} {kind} {}{}",
        clock(part.from),
        clock(part.seconds),
        measures(part, true)
    )
}

fn lap_line(lap: &Lap, sport: Sport) -> String {
    let step = lap.step.as_ref().map(|step| format!("{step} "));
    let distance = lap.distance.map(|m| format!(", {:.2} km", m / 1000.0));
    format!(
        "{} {}{}{}{}",
        clock(lap.part.from),
        step.unwrap_or_default(),
        clock(lap.part.seconds),
        distance.unwrap_or_default(),
        measures(&lap.part, on_foot(sport)),
    )
}

fn measures(part: &Part, foot: bool) -> String {
    let speed = part.speed.and_then(|speed| {
        if foot {
            pace(speed).map(|pace| format!("{pace}/km"))
        } else {
            Some(format!("{:.1} km/h", speed * 3.6))
        }
    });
    let found = [
        speed,
        part.hr.map(|hr| format!("hr {hr:.0}")),
        part.max_hr.map(|hr| format!("max {hr:.0}")),
        part.power.map(|watts| format!("{watts:.0} W")),
        part.cadence.map(|cadence| format!("cadence {cadence:.0}")),
        part.climb
            .filter(|m| *m >= 1.0)
            .map(|m| format!("climb {m:.0} m")),
    ];
    found
        .into_iter()
        .flatten()
        .fold(String::new(), |line, part| line + ", " + &part)
}

fn class(class: &Class) -> Value {
    let shares = class.in_range.iter();
    let shares: BTreeMap<&str, Value> = shares
        .map(|(measure, pct)| (measure.as_str(), list::rounded(*pct, 0)))
        .collect();
    let mut value = json!({ "in_range_pct": shares });
    rows(&mut value, "blocks", &class.blocks, |block| {
        let targets = block.targets.iter().map(|target| {
            let done = target
                .done
                .map_or_else(|| "unknown".to_owned(), |n| format!("{n:.0}"));
            let Band { low, high } = target.range;
            format!(" {} {low:.0}-{high:.0}: {done}", target.measure)
        });
        let targets: Vec<String> = targets.collect();
        format!(
            "{} to {}{}",
            clock(block.from),
            clock(block.to),
            targets.join(",")
        )
    });
    value
}

/// Pace or power at the same heart rate, newest first.
pub(crate) fn efforts(
    folder: &DataFolder,
    asked: &AskedEffort,
    today: Date,
) -> Result<Value, AppError> {
    let (reader, up_to_date) = list::open(folder)?;
    let raw = RawStore::open_existing(folder)?
        .ok_or_else(|| AppError::invalid("there is no original data yet"))?;
    let day = asked.date.unwrap_or(today);
    let Some((band, from)) = chosen(&raw, asked.hr, asked.sport, day)? else {
        return Err(AppError::invalid(
            "which heart rates? Give --hr LOW-HIGH, or set the athlete's easy_hr",
        ));
    };
    let shown = asked.limit.unwrap_or(EFFORTS);
    let range = |since, limit| Range {
        since,
        until: Some(day),
        limit,
    };
    // Both periods need all of their sessions, however few are shown.
    let start = effort::periods(&[], day)[1].from;
    let within = reader.activities(range(Some(start), 1000), Some(asked.sport.name()))?;
    let newest = reader.activities(range(None, shown), Some(asked.sport.name()))?;
    let longer = if within.rows.len() > newest.rows.len() {
        within.rows
    } else {
        newest.rows
    };
    let mut found = Vec::new();
    for row in &longer {
        let read = look(&raw, row, asked.sport)?;
        let output = if asked.sport == Sport::Ride {
            Output::Power
        } else {
            Output::Speed {
                indoor: row.indoor == Some(true),
            }
        };
        found.push((
            day_of(row)?,
            row,
            effort::effort(&read.samples, band, output),
        ));
    }
    let comparable: Vec<(Date, f64)> = found
        .iter()
        .filter(|(.., effort)| effort.comparable)
        .filter_map(|(date, _, effort)| Some((*date, effort.output?)))
        .collect();
    let [recent, before] = effort::periods(&comparable, day);
    let lines = found.iter().take(shown as usize);
    Ok(json!({
        "up_to_date": up_to_date,
        "sport": asked.sport.name(),
        "range": {
            "low": list::rounded(band.low, 0),
            "high": list::rounded(band.high, 0),
            "from": from,
        },
        "last_28_days": period(&recent, asked.sport),
        "28_days_before": period(&before, asked.sport),
        "found": newest.found,
        "shown": lines.len(),
        "sessions": lines
            .map(|(date, row, effort)| one_effort(*date, row, effort, asked.sport))
            .collect::<Vec<_>>(),
    }))
}

fn output(value: Option<f64>, sport: Sport) -> (&'static str, Value) {
    if sport == Sport::Ride {
        ("power_w", whole(value))
    } else {
        ("pace_min_km", json!(value.and_then(pace)))
    }
}

fn period(period: &Period, sport: Sport) -> Value {
    let (name, median) = output(period.median, sport);
    let mut value = json!({
        "from": period.from,
        "to": period.to,
        "comparable_sessions": period.sessions,
    });
    value[format!("median_{name}")] = median;
    value
}

fn one_effort(date: Date, row: &ActivityRow, effort: &Effort, sport: Sport) -> Value {
    let (name, known) = output(effort.output, sport);
    let mut value = json!({
        "date": date,
        "id": row.id,
        "min_in_range": minutes_1(effort.seconds),
        "avg_stretch_min": minutes_1(effort.stretch),
        "comparable": effort.comparable,
        "indoor": row.indoor,
    });
    value[name] = known;
    if sport == Sport::Run {
        value["run_pct"] = whole(effort.run_pct);
    }
    value
}

/// Weight and steps as 7-day averages, newest first.
pub(crate) fn body(
    folder: &DataFolder,
    asked: &AskedBody,
    today: Date,
    zone: &TimeZone,
) -> Result<Value, AppError> {
    let (reader, up_to_date) = list::open(folder)?;
    let day = asked.date.unwrap_or(today);
    let unreadable = || AppError::internal("a record has an unknown date");
    let mut weights: BTreeMap<Date, f64> = BTreeMap::new();
    for (date, weight) in reader.weights(day)? {
        weights.insert(date.parse().map_err(|_| unreadable())?, weight);
    }
    // A day that was read before it ended has only part of its steps.
    let read = match RawStore::open_existing(folder)? {
        Some(raw) => raw.last_fetches(Source::Garmin, "daily_summary")?,
        None => BTreeMap::new(),
    };
    let mut steps: BTreeMap<Date, f64> = BTreeMap::new();
    for (date, count) in reader.steps(day)? {
        let ended = |date: Date| {
            let at = read.get(&date.to_string());
            at.is_some_and(|at| at.to_zoned_datetime(zone.clone()).date() > date)
        };
        let date: Date = date.parse().map_err(|_| unreadable())?;
        if ended(date) {
            steps.insert(date, f64::from(i32::try_from(count).unwrap_or(i32::MAX)));
        }
    }
    let weeks = asked.weeks.unwrap_or(BLOCKS);
    let weight = body::averages(&weights, day, weeks);
    let steps = body::averages(&steps, day, weeks);
    let known = read.values().max();
    Ok(json!({
        "up_to_date": up_to_date,
        "date": day,
        "known_through": known.map(|at| at.to_zoned_datetime(zone.clone()).date().min(day)),
        "latest_weight": weights.last_key_value().map(|(date, kg)| {
            json!({ "date": date, "kg": list::rounded(*kg, 1) })
        }),
        "seven_days": weight.iter().zip(&steps).map(|(weight, steps)| json!({
            "from": weight.from,
            "to": weight.to,
            "weight_kg": weight.mean.map(|kg| list::rounded(kg, 1)),
            "weigh_in_days": weight.days,
            "steps": steps.mean.map(|n| list::rounded(n, 0)),
            "step_days": steps.days,
        })).collect::<Vec<_>>(),
    }))
}

fn minutes(seconds: f64) -> Value {
    list::rounded(seconds / 60.0, 0)
}

fn minutes_1(seconds: f64) -> Value {
    list::rounded(seconds / 60.0, 1)
}

fn whole(value: Option<f64>) -> Value {
    value.map_or(Value::Null, |n| list::rounded(n, 0))
}

fn one(value: Option<f64>) -> Value {
    value.map_or(Value::Null, |n| list::rounded(n, 1))
}

/// Minutes and seconds, such as `8:05`.
fn clock(seconds: f64) -> String {
    let whole = format!("{seconds:.0}").parse::<u64>().unwrap_or(0);
    format!("{}:{:02}", whole / 60, whole % 60)
}

/// Minutes for a kilometre. None when standing still.
fn pace(speed: f64) -> Option<String> {
    (speed > 0.2).then(|| clock(1000.0 / speed))
}
