//! The laptop pages (ADR-0005): strength and physio sessions, the catalog
//! with each exercise's history, and the plans. They only read, from the
//! same records and entered data as the commands, and show what was done
//! without judging it.

use std::collections::BTreeMap;

use askama::Template;
use fitcoach_api::{Exercise, Kind, Load, Mode, PlannedExercise, Unit};
use fitcoach_store::{DataFolder, Range, RawStore, StrengthRow};
use jiff::ZonedDateTime;
use jiff::civil::Date;

use crate::enter;
use crate::fail::AppError;
use crate::list;
use crate::phone;
use crate::progress;
use crate::strength;
use crate::watch::Watch;

/// Sessions shown unless more are asked for.
pub(crate) const SHOWN: u32 = 20;
/// The most sessions one page shows.
const MOST: u32 = 500;
/// Sessions looked through for an exercise's history.
const LOOKED_AT: u32 = 1000;
/// Earlier plans shown.
const EARLIER_PLANS: usize = 20;

/// The style sheet, served as a file so pages need no inline code.
pub(crate) const STYLE: &str = include_str!("../templates/style.css");

/// Sets that look the same, shown once with how many there were.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Chip {
    text: String,
    times: usize,
}

/// A session, ready to show.
struct SessionView {
    weekday: String,
    date: String,
    time: Option<String>,
    kind: &'static str,
    planned: Option<String>,
    source: &'static str,
    joined: String,
    exercises: Vec<GroupView>,
    notes: Option<String>,
    media: u64,
    issues: Vec<String>,
}

/// One exercise's sets in a session.
struct GroupView {
    /// The catalog id, when the exercise is in the catalog.
    id: Option<String>,
    name: String,
    sets: Vec<Chip>,
}

#[derive(Template)]
#[template(path = "sessions.html")]
struct SessionsPage {
    up_to_date: bool,
    /// Said when watch data has stopped coming in.
    watch: Option<String>,
    unit: &'static str,
    found: u64,
    sessions: Vec<SessionView>,
    /// How many to ask for to see more, when there are more.
    more: Option<u32>,
}

/// Strength and physio sessions, newest first.
pub(crate) fn sessions(
    folder: &DataFolder,
    shown: Option<u32>,
    now: &ZonedDateTime,
) -> Result<String, AppError> {
    let limit = shown.unwrap_or(SHOWN).clamp(1, MOST);
    let (reader, up_to_date) = list::open(folder)?;
    let unit = unit(folder)?;
    let listed = reader.strength(Range {
        since: None,
        until: None,
        limit,
    })?;
    let shown = u64::try_from(listed.rows.len()).unwrap_or(u64::MAX);
    let more = (listed.found > shown && limit < MOST).then(|| (limit * 2).min(MOST));
    let raw = RawStore::open_existing(folder)?;
    let watch = Watch::look(raw.as_ref(), Some(&reader), now)?;
    render(&SessionsPage {
        up_to_date,
        watch: watch.notice(),
        unit: unit.name(),
        found: listed.found,
        sessions: listed.rows.iter().map(|row| session(row, unit)).collect(),
        more,
    })
}

fn session(row: &StrengthRow, unit: Unit) -> SessionView {
    SessionView {
        weekday: weekday(&row.local_date),
        date: short_day(&row.local_date),
        time: row
            .start_local
            .as_deref()
            .and_then(|t| t.split_once('T'))
            .map(|(_, time)| time.to_owned()),
        kind: if row.kind == "physio" {
            "Physio"
        } else {
            "Strength"
        },
        planned: row.planned_name.clone(),
        source: match row.source.as_str() {
            "log" => "logged",
            "watch" => "watch only",
            _ => "recorded",
        },
        joined: row.joined.clone(),
        exercises: strength::groups(&row.sets, unit)
            .into_iter()
            .map(|g| GroupView {
                id: g.name.and(g.key).map(str::to_owned),
                name: g.name.or(g.key).unwrap_or("not named").to_owned(),
                sets: compact(&g.lines),
            })
            .collect(),
        notes: row.notes.clone(),
        media: row.media,
        issues: row.issues.clone(),
    }
}

/// A catalog entry in the list.
struct EntryView {
    id: String,
    name: String,
    about: String,
    clinician: bool,
    /// The last session it was done in, and its sets.
    last: Option<(String, Vec<Chip>)>,
    sessions: usize,
}

#[derive(Template)]
#[template(path = "exercises.html")]
struct ExercisesPage {
    up_to_date: bool,
    strength: Vec<EntryView>,
    physio: Vec<EntryView>,
    retired: Vec<EntryView>,
}

/// The catalog, by name, each with when it was last done.
pub(crate) fn exercises(folder: &DataFolder) -> Result<String, AppError> {
    let raw = raw(folder)?;
    let unit = enter::weight_unit(&raw)?;
    let (history, up_to_date) = history(folder, unit)?;
    let mut strength = Vec::new();
    let mut physio = Vec::new();
    let mut retired = Vec::new();
    for (id, exercise) in sorted(phone::catalog(&raw)?) {
        let done = history.get(&id);
        let view = EntryView {
            about: about(&exercise),
            clinician: exercise.clinician.is_some(),
            last: done
                .and_then(|d| d.first())
                .map(|d| (d.date.clone(), d.sets.clone())),
            sessions: done.map_or(0, Vec::len),
            name: exercise.name,
            id,
        };
        if exercise.retired {
            retired.push(view);
        } else if view.clinician {
            physio.push(view);
        } else {
            strength.push(view);
        }
    }
    render(&ExercisesPage {
        up_to_date,
        strength,
        physio,
        retired,
    })
}

/// One session of one exercise.
#[derive(Clone)]
struct DoneView {
    date: String,
    planned: Option<String>,
    sets: Vec<Chip>,
}

/// An image or a video.
struct FileView {
    name: String,
    video: bool,
}

#[derive(Template)]
#[template(path = "exercise.html")]
struct ExercisePage {
    up_to_date: bool,
    name: String,
    about: String,
    retired: bool,
    garmin: Option<String>,
    setup: Option<String>,
    cues: Vec<String>,
    /// Their words, who, and when.
    clinician: Option<(String, String, String)>,
    files: Vec<FileView>,
    /// The suggested next weight, and where the rule comes from.
    next: Option<(String, &'static str)>,
    chart: Option<Chart>,
    done: Vec<DoneView>,
    looked_at: u32,
}

/// One exercise: how to do it, and every session it was done in.
pub(crate) fn exercise(folder: &DataFolder, id: &str, today: Date) -> Result<String, AppError> {
    let raw = raw(folder)?;
    let unit = enter::weight_unit(&raw)?;
    let Some((_, exercise)) = phone::catalog(&raw)?.into_iter().find(|(i, _)| i == id) else {
        return Err(AppError::invalid(format!(
            "there is no exercise {id} in the catalog"
        )));
    };
    let (mut history, up_to_date) = history(folder, unit)?;
    let (mut next, mut chart) = (None, None);
    if let Ok((reader, _)) = list::open(folder) {
        let rows = reader.strength(sessions_looked_at())?.rows;
        next = progress::all(&raw, &rows, unit, today)?
            .remove(id)
            .and_then(|p| p.next)
            .map(|n| (progress::sentence(&n, unit), fitcoach_core::next::SOURCE));
        chart = Chart::of(&progress::tops(&rows, id, unit), unit);
    }
    let files = phone::files(&raw, &exercise)?
        .into_iter()
        .map(|name| FileView {
            video: matches!(
                name.rsplit_once('.').map(|(_, ext)| ext),
                Some("mov" | "mp4" | "m4v" | "webm")
            ),
            name,
        })
        .collect();
    render(&ExercisePage {
        up_to_date,
        about: about(&exercise),
        retired: exercise.retired,
        garmin: exercise.ids.get("garmin").cloned(),
        setup: exercise.setup.clone(),
        cues: exercise.cues.clone(),
        clinician: exercise
            .clinician
            .as_ref()
            .map(|c| (c.text.clone(), c.who.clone(), long_day(c.date))),
        files,
        next,
        chart,
        done: history.remove(id).unwrap_or_default(),
        looked_at: LOOKED_AT,
        name: exercise.name,
    })
}

const fn sessions_looked_at() -> Range {
    Range {
        since: None,
        until: None,
        limit: LOOKED_AT,
    }
}

/// The heaviest working weight of each session, as a line over time.
struct Chart {
    unit: &'static str,
    line: String,
    dots: Vec<Dot>,
    /// Heights and labels of the lightest and heaviest.
    ticks: Vec<(String, String)>,
    first: String,
    last: String,
}

struct Dot {
    x: String,
    y: String,
    label: String,
}

impl Chart {
    /// Where the line is drawn, in the picture's own units.
    const LEFT: f64 = 48.0;
    const RIGHT: f64 = 585.0;
    const TOP: f64 = 16.0;
    const BOTTOM: f64 = 124.0;

    /// Nothing for a single day: that is not a line.
    fn of(tops: &[(Date, f64)], unit: Unit) -> Option<Self> {
        let (first, last) = (tops.first()?.0, tops.last()?.0);
        let days = |date: Date| f64::from((date - first).get_days());
        let span = days(last);
        if span <= 0.0 {
            return None;
        }
        let low = tops.iter().map(|t| t.1).fold(f64::INFINITY, f64::min);
        let high = tops.iter().map(|t| t.1).fold(f64::NEG_INFINITY, f64::max);
        let height = |weight: f64| {
            if high > low {
                Self::BOTTOM - (weight - low) / (high - low) * (Self::BOTTOM - Self::TOP)
            } else {
                f64::midpoint(Self::TOP, Self::BOTTOM)
            }
        };
        let dots: Vec<Dot> = tops
            .iter()
            .map(|(date, weight)| Dot {
                x: format!(
                    "{:.1}",
                    Self::LEFT + days(*date) / span * (Self::RIGHT - Self::LEFT)
                ),
                y: format!("{:.1}", height(*weight)),
                label: format!(
                    "{}: {} {}",
                    long_day(*date),
                    strength::number(*weight),
                    unit.name()
                ),
            })
            .collect();
        let mut ticks = vec![(format!("{:.1}", height(high)), strength::number(high))];
        if high > low {
            ticks.push((format!("{:.1}", height(low)), strength::number(low)));
        }
        Some(Self {
            unit: unit.name(),
            line: dots
                .iter()
                .map(|d| format!("{},{}", d.x, d.y))
                .collect::<Vec<_>>()
                .join(" "),
            dots,
            ticks,
            first: long_day(first),
            last: long_day(last),
        })
    }
}

/// A planned session, ready to show.
struct PlanView {
    date: String,
    name: String,
    kind: &'static str,
    notes: Option<String>,
    rest_s: Option<u32>,
    exercises: Vec<TargetView>,
    /// The days it was logged on.
    logged: Vec<String>,
}

/// One exercise of a plan.
struct TargetView {
    /// The catalog id, when it is in the catalog.
    id: Option<String>,
    name: String,
    target: String,
    note: Option<String>,
}

#[derive(Template)]
#[template(path = "plans.html")]
struct PlansPage {
    upcoming: Vec<PlanView>,
    earlier: Vec<PlanView>,
}

/// Plans from `today` on, then the most recent earlier ones.
pub(crate) fn plans(folder: &DataFolder, today: Date) -> Result<String, AppError> {
    let raw = raw(folder)?;
    let catalog: BTreeMap<String, Exercise> = phone::catalog(&raw)?.into_iter().collect();
    // Which plans were logged, when there are records to say.
    let mut logged: BTreeMap<String, Vec<String>> = BTreeMap::new();
    if let Ok((reader, _)) = list::open(folder) {
        for row in reader
            .strength(Range {
                since: None,
                until: None,
                limit: LOOKED_AT,
            })?
            .rows
        {
            if let Some(id) = row.planned_id {
                logged.entry(id).or_default().push(day(&row.local_date));
            }
        }
    }
    let mut all: Vec<_> = phone::plans(&raw)?
        .into_iter()
        .filter(|(_, plan)| !plan.withdrawn)
        .collect();
    all.sort_by(|a, b| (a.1.date, &a.1.name).cmp(&(b.1.date, &b.1.name)));
    let mut view = |(id, plan): (String, fitcoach_api::PlannedSession)| PlanView {
        date: long_day(plan.date),
        kind: match plan.kind {
            Kind::Strength => "Strength",
            Kind::Physio => "Physio",
        },
        notes: plan.notes,
        rest_s: plan.rest_s,
        exercises: plan
            .exercises
            .iter()
            .map(|planned| target(planned, catalog.get(&planned.exercise)))
            .collect(),
        logged: logged.remove(&id).unwrap_or_default(),
        name: plan.name,
    };
    let (earlier, upcoming): (Vec<_>, Vec<_>) =
        all.into_iter().partition(|(_, plan)| plan.date < today);
    render(&PlansPage {
        upcoming: upcoming.into_iter().map(&mut view).collect(),
        earlier: earlier
            .into_iter()
            .rev()
            .take(EARLIER_PLANS)
            .map(view)
            .collect(),
    })
}

fn target(planned: &PlannedExercise, exercise: Option<&Exercise>) -> TargetView {
    let amount = match (planned.reps, planned.hold_s) {
        (Some(reps), Some(hold)) => format!("{} × {reps} {hold} s", planned.sets),
        (Some(reps), None) => format!("{} × {reps}", planned.sets),
        (None, Some(hold)) => format!("{} × {hold} s", planned.sets),
        (None, None) => format!("{} sets", planned.sets),
    };
    let weight = planned.weight.map(|weight| {
        let unit = planned.unit.map_or("", Unit::name);
        format!(" at {weight} {unit}")
    });
    let side = if exercise.is_some_and(|e| e.unilateral) {
        ", each side"
    } else {
        ""
    };
    let rest = planned
        .rest_s
        .map(|rest| format!(", rest {rest} s"))
        .unwrap_or_default();
    let target = format!("{amount}{}{side}{rest}", weight.unwrap_or_default());
    TargetView {
        id: exercise.map(|_| planned.exercise.clone()),
        name: exercise.map_or_else(|| planned.exercise.clone(), |e| e.name.clone()),
        target,
        note: planned.note.clone(),
    }
}

#[derive(Template)]
#[template(path = "problem.html")]
struct ProblemPage<'a> {
    message: &'a str,
}

/// The page in a light or dark theme the person chose; without one it
/// follows the computer's setting.
pub(crate) fn themed(html: String, theme: Option<&str>) -> String {
    match theme {
        Some(theme) => html.replacen(
            "<html lang=\"en\">",
            &format!("<html lang=\"en\" data-theme=\"{theme}\">"),
            1,
        ),
        None => html,
    }
}

/// A page that says what went wrong.
pub(crate) fn problem(message: &str) -> String {
    ProblemPage { message }
        .render()
        .unwrap_or_else(|_| "Something went wrong.".to_owned())
}

/// Every exercise's sessions, newest first, from the records.
fn history(
    folder: &DataFolder,
    unit: Unit,
) -> Result<(BTreeMap<String, Vec<DoneView>>, bool), AppError> {
    // No records yet: no history, and saying so.
    let Ok((reader, up_to_date)) = list::open(folder) else {
        return Ok((BTreeMap::new(), false));
    };
    let rows = reader.strength(sessions_looked_at())?;
    let mut found: BTreeMap<String, Vec<DoneView>> = BTreeMap::new();
    for row in &rows.rows {
        let mut by_exercise: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for set in &row.sets {
            if let Some(id) = set.exercise_id.as_deref() {
                by_exercise
                    .entry(id)
                    .or_default()
                    .push(strength::line(set, unit));
            }
        }
        for (id, sets) in by_exercise {
            found.entry(id.to_owned()).or_default().push(DoneView {
                date: day(&row.local_date),
                planned: row.planned_name.clone(),
                sets: compact(&sets),
            });
        }
    }
    Ok((found, up_to_date))
}

fn raw(folder: &DataFolder) -> Result<RawStore, AppError> {
    RawStore::open_existing(folder)?
        .ok_or_else(|| AppError::invalid("nothing has been entered or synced yet"))
}

fn unit(folder: &DataFolder) -> Result<Unit, AppError> {
    Ok(match RawStore::open_existing(folder)? {
        Some(raw) => enter::weight_unit(&raw)?,
        None => Unit::Kg,
    })
}

fn sorted(mut catalog: Vec<(String, Exercise)>) -> Vec<(String, Exercise)> {
    catalog.sort_by_key(|(_, e)| e.name.to_lowercase());
    catalog
}

/// How it is measured and loaded, in a few words.
fn about(exercise: &Exercise) -> String {
    let mut parts = vec![match exercise.mode {
        Mode::Reps => "reps",
        Mode::Hold => "hold",
        Mode::ToFatigue => "to fatigue",
    }];
    match exercise.load {
        Load::PerHand => parts.push("weight per hand"),
        Load::Total => parts.push("total weight"),
        Load::BodyweightPlus => parts.push("bodyweight plus"),
        Load::None => {}
    }
    if exercise.unilateral {
        parts.push("one side at a time");
    }
    parts.join(" · ")
}

/// Each set's line, with a left and right side of the same set made one,
/// and sets in a row that read the same shown once with their count.
fn compact(lines: &[String]) -> Vec<Chip> {
    let side = |line: &str| {
        line.strip_prefix("R ")
            .map(|rest| ('R', rest.to_owned()))
            .or_else(|| line.strip_prefix("L ").map(|rest| ('L', rest.to_owned())))
    };
    let mut paired: Vec<String> = Vec::new();
    let mut at = 0;
    while let Some(line) = lines.get(at) {
        match (side(line), lines.get(at + 1).and_then(|next| side(next))) {
            (Some((a, rest)), Some((b, other))) if a != b && rest == other => {
                paired.push(format!("{rest} each side"));
                at += 2;
            }
            _ => {
                paired.push(line.clone());
                at += 1;
            }
        }
    }
    let mut chips: Vec<Chip> = Vec::new();
    for text in paired {
        match chips.last_mut() {
            Some(last) if last.text == text => last.times += 1,
            _ => chips.push(Chip { text, times: 1 }),
        }
    }
    chips
}

/// `2030-03-04` as `Mon`.
fn weekday(text: &str) -> String {
    text.parse::<Date>()
        .map_or_else(|_| String::new(), |d| d.strftime("%a").to_string())
}

/// `2030-03-04` as `4 Mar 2030`.
fn short_day(text: &str) -> String {
    text.parse::<Date>()
        .map_or_else(|_| text.to_owned(), |d| d.strftime("%-d %b %Y").to_string())
}

/// `2030-03-04` as `Mon 4 Mar 2030`; anything else as it is.
fn day(text: &str) -> String {
    text.parse::<Date>()
        .map_or_else(|_| text.to_owned(), long_day)
}

fn long_day(date: Date) -> String {
    date.strftime("%a %-d %b %Y").to_string()
}

fn render(page: &impl Template) -> Result<String, AppError> {
    page.render()
        .map_err(|err| AppError::internal(format!("drawing the page: {err}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chips(lines: &[&str]) -> Vec<(String, usize)> {
        let lines: Vec<String> = lines.iter().map(|l| (*l).to_owned()).collect();
        compact(&lines)
            .into_iter()
            .map(|c| (c.text, c.times))
            .collect()
    }

    #[test]
    fn sets_that_read_the_same_are_shown_once_with_their_count() {
        assert_eq!(
            chips(&["40 lb × 10 @2", "40 lb × 10 @2", "40 lb × 9 @1"]),
            [
                ("40 lb × 10 @2".to_owned(), 2),
                ("40 lb × 9 @1".to_owned(), 1)
            ]
        );
        assert_eq!(
            chips(&["R 20 s", "L 20 s", "R 20 s", "L 20 s"]),
            [("20 s each side".to_owned(), 2)]
        );
        // Sides that differ stay apart.
        assert_eq!(
            chips(&["R 35 lb × 10", "L 35 lb × 8", "R 20 s"]),
            [
                ("R 35 lb × 10".to_owned(), 1),
                ("L 35 lb × 8".to_owned(), 1),
                ("R 20 s".to_owned(), 1)
            ]
        );
    }
}
