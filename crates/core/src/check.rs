//! Whether entered data makes sense before it is kept (ADR-0004).
//!
//! Each check returns every problem it finds, each naming the field, so a
//! person or Claude can fix them all at once.

use std::collections::{BTreeMap, BTreeSet};

use fitcoach_api::{
    By, Document, Exercise, FORMAT, Limit, Load, LoggedSet, Media, MediaRef, MediaType, Mode,
    Origin, PlannedSession, Settings, Shelf, Standing, StrengthLog, TestResult, TextIs, Threshold,
    Unit,
};
use jiff::civil::Date;
use jiff::{SignedDuration, Timestamp};

use crate::Sport;

/// The heaviest weight accepted, in kilograms: Health Connect's limit too.
const MOST_KG: f64 = 2_500.0;
const MOST_REPS: u32 = 1_000;
const MOST_SETS: u32 = 50;
/// An hour: longer holds and rests are typing mistakes.
const MOST_SECONDS: u32 = 3_600;
const MOST_RIR: u8 = 5;
/// Local time is at most 14 hours from UTC.
const MOST_OFFSET_S: i32 = 14 * 3_600;
const NAME_CHARS: usize = 200;
const TEXT_CHARS: usize = 4_000;
const ID_CHARS: usize = 64;
/// Two gigabytes; ADR-0007 has videos converted well below this.
const MOST_BYTES: u64 = 2 << 30;
/// A book cut into one file per section stays well below this.
const MOST_FILES: usize = 1_000;
/// A device clock can be a little ahead of the computer's.
const CLOCK_SLACK: SignedDuration = SignedDuration::from_mins(10);

/// What the checks need to know besides the value itself.
#[derive(Debug, Clone, Copy)]
pub struct Known<'a> {
    /// The catalog as it is now, by id.
    pub exercises: &'a BTreeMap<String, Exercise>,
    /// Planned sessions there are.
    pub planned: &'a BTreeSet<String>,
    /// Media there is, by checksum.
    pub media: &'a BTreeSet<String>,
    /// When this version was saved: nothing in it can be later.
    pub saved_at: Timestamp,
}

/// Problems found, each as `field: what is wrong`.
pub type Problems = Vec<String>;

/// An id made by a device or chosen by a person: 1 to 64 letters, digits,
/// `.`, `_` or `-`, not starting with `.`.
#[must_use]
pub fn id(id: &str) -> Problems {
    let fine = !id.is_empty()
        && id.len() <= ID_CHARS
        && !id.starts_with('.')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if fine {
        Vec::new()
    } else {
        vec![format!(
            "id: 1 to {ID_CHARS} letters, digits, '.', '_' or '-', not starting with '.'"
        )]
    }
}

/// A media item: a SHA-256 in lowercase hex.
#[must_use]
pub fn checksum(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Checks a catalog entry.
#[must_use]
pub fn exercise(exercise: &Exercise, known: &Known<'_>) -> Problems {
    let mut p = Vec::new();
    format(exercise.format, &mut p);
    name("name", &exercise.name, &mut p);
    if exercise.start_side.is_some() && !exercise.unilateral {
        p.push("start_side: only for a unilateral exercise".to_owned());
    }
    for (database, value) in &exercise.ids {
        let key_fine = !database.is_empty()
            && database
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        if !key_fine {
            p.push(format!("ids.{database}: a lowercase database name"));
        }
        if database == "garmin" && !garmin_id(value) {
            p.push("ids.garmin: CATEGORY or CATEGORY/NAME, as Garmin writes them".to_owned());
        }
        text(&format!("ids.{database}"), value, NAME_CHARS, &mut p);
    }
    if let Some(setup) = &exercise.setup {
        text("setup", setup, TEXT_CHARS, &mut p);
    }
    for (i, cue) in exercise.cues.iter().enumerate() {
        text(&format!("cues[{i}]"), cue, TEXT_CHARS, &mut p);
    }
    if let Some(clinician) = &exercise.clinician {
        text("clinician.text", &clinician.text, TEXT_CHARS, &mut p);
        name("clinician.who", &clinician.who, &mut p);
    }
    media_refs("media", &exercise.media, known, &mut p);
    p
}

/// Checks a planned session.
#[must_use]
pub fn planned(session: &PlannedSession, known: &Known<'_>) -> Problems {
    let mut p = Vec::new();
    format(session.format, &mut p);
    name("name", &session.name, &mut p);
    if let Some(notes) = &session.notes {
        text("notes", notes, TEXT_CHARS, &mut p);
    }
    seconds("rest_s", session.rest_s, &mut p);
    if session.exercises.is_empty() {
        p.push("exercises: at least one".to_owned());
    }
    for (i, planned) in session.exercises.iter().enumerate() {
        let at = format!("exercises[{i}]");
        let Some(exercise) = known.exercises.get(&planned.exercise) else {
            p.push(format!(
                "{at}.exercise: {} is not in the catalog",
                planned.exercise
            ));
            continue;
        };
        if exercise.retired {
            p.push(format!("{at}.exercise: {} is retired", planned.exercise));
        }
        if !(1..=MOST_SETS).contains(&planned.sets) {
            p.push(format!("{at}.sets: 1 to {MOST_SETS}"));
        }
        if planned
            .reps
            .is_some_and(|reps| reps == 0 || reps > MOST_REPS)
        {
            p.push(format!("{at}.reps: 1 to {MOST_REPS}"));
        }
        weight(&at, planned.weight, planned.unit, exercise.load, &mut p);
        match exercise.mode {
            Mode::Hold => {
                if planned.hold_s.is_none() {
                    p.push(format!("{at}.hold_s: needed for a hold"));
                }
            }
            Mode::Reps | Mode::ToFatigue => {
                if planned.hold_s.is_some() {
                    p.push(format!("{at}.hold_s: only for a hold"));
                }
            }
        }
        seconds(&format!("{at}.hold_s"), planned.hold_s, &mut p);
        seconds(&format!("{at}.rest_s"), planned.rest_s, &mut p);
        if let Some(note) = &planned.note {
            text(&format!("{at}.note"), note, TEXT_CHARS, &mut p);
        }
    }
    p
}

/// Checks a strength or physio log against the catalog.
#[must_use]
pub fn log(log: &StrengthLog, known: &Known<'_>) -> Problems {
    let mut p = Vec::new();
    format(log.format, &mut p);
    if log.utc_offset_s.abs() > MOST_OFFSET_S || log.utc_offset_s % 60 != 0 {
        p.push("utc_offset_s: whole minutes, at most 14 hours from UTC".to_owned());
    }
    if let Some(planned) = &log.planned
        && !known.planned.contains(planned)
    {
        p.push(format!("planned: {planned} is not a planned session"));
    }
    if let Some(recording) = &log.recording {
        let fine = ["garmin:", "peloton:"].iter().any(|prefix| {
            recording
                .strip_prefix(prefix)
                .is_some_and(|id| !id.is_empty())
        });
        if !fine {
            p.push("recording: garmin:<id> or peloton:<id>".to_owned());
        }
    }
    if let Some(notes) = &log.notes {
        text("notes", notes, TEXT_CHARS, &mut p);
    }
    media_refs("media", &log.media, known, &mut p);
    if log.exercises.is_empty() {
        p.push("exercises: at least one".to_owned());
    }
    for (i, logged) in log.exercises.iter().enumerate() {
        let at = format!("exercises[{i}]");
        if let Some(setup) = &logged.setup {
            text(&format!("{at}.setup"), setup, TEXT_CHARS, &mut p);
        }
        media_refs(&format!("{at}.media"), &logged.media, known, &mut p);
        let Some(exercise) = known.exercises.get(&logged.exercise) else {
            p.push(format!(
                "{at}.exercise: {} is not in the catalog",
                logged.exercise
            ));
            continue;
        };
        if logged.sets.is_empty() {
            p.push(format!("{at}.sets: at least one"));
        }
        for (j, set) in logged.sets.iter().enumerate() {
            one_set(&format!("{at}.sets[{j}]"), set, exercise, known, &mut p);
        }
    }
    p
}

fn one_set(at: &str, set: &LoggedSet, exercise: &Exercise, known: &Known<'_>, p: &mut Problems) {
    if set.at
        > known
            .saved_at
            .saturating_add(CLOCK_SLACK)
            .unwrap_or(known.saved_at)
    {
        p.push(format!("{at}.at: after the log was saved"));
    }
    match (exercise.unilateral, set.side) {
        (true, None) => p.push(format!("{at}.side: needed for a unilateral exercise")),
        (false, Some(_)) => p.push(format!("{at}.side: only for a unilateral exercise")),
        _ => {}
    }
    if set.reps.is_some_and(|reps| reps > MOST_REPS) {
        p.push(format!("{at}.reps: at most {MOST_REPS}"));
    }
    weight(at, set.weight, set.unit, exercise.load, p);
    seconds(&format!("{at}.hold_s"), set.hold_s, p);
    let (needs, allows_rir, allows_hold, allows_fatigue) = match exercise.mode {
        Mode::Reps => (set.reps.is_some(), true, false, false),
        Mode::Hold => (set.hold_s.is_some(), false, true, false),
        Mode::ToFatigue => (
            set.reps.is_some() || set.fatigue.is_some(),
            false,
            false,
            true,
        ),
    };
    if !needs {
        let what = match exercise.mode {
            Mode::Reps => "reps",
            Mode::Hold => "hold_s",
            Mode::ToFatigue => "reps or fatigue",
        };
        p.push(format!("{at}: {what} needed for this exercise"));
    }
    if set.rir.is_some() && !allows_rir {
        p.push(format!("{at}.rir: only for a reps exercise"));
    }
    if set.rir.is_some_and(|rir| rir > MOST_RIR) {
        p.push(format!("{at}.rir: 0 to {MOST_RIR}"));
    }
    if set.hold_s.is_some() && !allows_hold {
        p.push(format!("{at}.hold_s: only for a hold"));
    }
    if set.fatigue.is_some() && !allows_fatigue {
        p.push(format!("{at}.fatigue: only for an exercise to fatigue"));
    }
    media_refs(&format!("{at}.media"), &set.media, known, p);
}

/// Checks what a stored file is.
#[must_use]
pub fn media(media: &Media) -> Problems {
    let mut p = Vec::new();
    format(media.format, &mut p);
    let allowed: &[&str] = match media.media_type {
        MediaType::Image => &["jpg", "jpeg", "heic", "png", "webp", "gif"],
        MediaType::Video => &["mp4", "mov", "m4v", "webm"],
    };
    if !allowed.contains(&media.ext.as_str()) {
        p.push(format!("ext: one of {}", allowed.join(", ")));
    }
    if media.size == 0 || media.size > MOST_BYTES {
        p.push("size: more than nothing, at most 2 GB".to_owned());
    }
    if media.duration_s.is_some() && media.media_type == MediaType::Image {
        p.push("duration_s: only for a video".to_owned());
    }
    if media.duration_s.is_some_and(|s| !s.is_finite() || s <= 0.0) {
        p.push("duration_s: more than zero".to_owned());
    }
    let credits = [
        ("licence", &media.licence),
        ("author", &media.author),
        ("source", &media.source),
    ];
    for (field, value) in credits {
        match (media.origin, value) {
            (Origin::Elsewhere, None) => {
                p.push(format!("{field}: needed for media from elsewhere"));
            }
            (_, Some(value)) => text(field, value, NAME_CHARS, &mut p),
            (Origin::Own, None) => {}
        }
    }
    p
}

/// Checks a document (ADR-0010 §2). `replaced` holds every document there
/// is, and which ones it takes over from; `exts` the extensions that can be
/// added.
#[must_use]
pub fn document(
    document: &Document,
    id: &str,
    replaced: &BTreeMap<String, Vec<String>>,
    exts: &[&str],
) -> Problems {
    let mut p = Vec::new();
    format(document.format, &mut p);
    name("title", &document.title, &mut p);
    if !partial_date(&document.date) {
        p.push("date: YYYY-MM-DD, YYYY-MM, YYYY or unknown".to_owned());
    }
    if !document.document_type.fits(document.shelf) {
        p.push(format!(
            "type: {} is not for the {} shelf",
            document.document_type.name(),
            document.shelf.name()
        ));
    }
    if document.files.is_empty() || document.files.len() > MOST_FILES {
        p.push(format!("files: 1 to {MOST_FILES}"));
    }
    for (i, file) in document.files.iter().enumerate() {
        if !checksum(&file.file) {
            p.push(format!("files[{i}].file: a SHA-256 in lowercase hex"));
        }
        if !exts.contains(&file.ext.as_str()) {
            p.push(format!("files[{i}].ext: one of {}", exts.join(", ")));
        }
        if file.size == 0 || file.size > MOST_BYTES {
            p.push(format!("files[{i}].size: more than nothing, at most 2 GB"));
        }
        text(&format!("files[{i}].name"), &file.name, NAME_CHARS, &mut p);
    }
    published(document, &mut p);
    for (i, earlier) in document.replaces.iter().enumerate() {
        if !replaced.contains_key(earlier) && earlier != id {
            p.push(format!("replaces[{i}]: there is no such document"));
        }
    }
    // Followed back, so two documents can never hide each other.
    let mut left: Vec<&String> = document.replaces.iter().collect();
    let mut seen = BTreeSet::new();
    while let Some(next) = left.pop() {
        if next == id {
            p.push("replaces: it would take over from itself".to_owned());
            break;
        }
        if seen.insert(next) {
            left.extend(replaced.get(next).into_iter().flatten());
        }
    }
    p
}

/// What a published document needs, and a personal one cannot have.
fn published(document: &Document, p: &mut Problems) {
    let on_it = document.shelf == Shelf::Published;
    for (field, value) in [
        ("source", &document.source),
        ("citation", &document.citation),
        ("summary_by", &document.summary_by),
    ] {
        if let Some(value) = value {
            name(field, value, p);
            if !on_it {
                p.push(format!("{field}: only for the published shelf"));
            }
        }
    }
    match (on_it, document.text_is) {
        (true, None) => p.push("text_is: original or summary".to_owned()),
        (false, Some(_)) => p.push("text_is: only for the published shelf".to_owned()),
        _ => {}
    }
    if on_it && document.source.is_none() {
        p.push("source: needed for the published shelf".to_owned());
    }
    let summary = document.text_is == Some(TextIs::Summary);
    if summary && document.summary_by.is_none() {
        p.push("summary_by: needed for a summary".to_owned());
    }
    if on_it && !summary && document.summary_by.is_some() {
        p.push("summary_by: only for a summary".to_owned());
    }
}

/// A day, a month, a year or `unknown`.
fn partial_date(text: &str) -> bool {
    if text == "unknown" {
        return true;
    }
    let whole = match text.len() {
        4 => format!("{text}-01-01"),
        7 => format!("{text}-01"),
        10 => text.to_owned(),
        _ => return false,
    };
    whole.bytes().enumerate().all(|(i, b)| {
        if i == 4 || i == 7 {
            b == b'-'
        } else {
            b.is_ascii_digit()
        }
    }) && whole.parse::<Date>().is_ok()
}

/// Checks one result (ADR-0011 §1 and §2). Whether it is on its page is not
/// a problem but something to tell: [`crate::results::compare`].
#[must_use]
pub fn result(result: &TestResult) -> Problems {
    let mut p = Vec::new();
    format(result.format, &mut p);
    name("test", &result.test, &mut p);
    name("value", &result.value, &mut p);
    for (field, value) in [
        ("unit", &result.unit),
        ("range", &result.range),
        ("flag", &result.flag),
    ] {
        if let Some(value) = value {
            name(field, value, &mut p);
        }
    }
    if !partial_date(&result.date) {
        p.push("date: YYYY-MM-DD, YYYY-MM, YYYY or unknown".to_owned());
    }
    if result.document.is_some() != result.page.is_some() {
        p.push("page: a document and its page go together".to_owned());
    }
    if result.page == Some(0) {
        p.push("page: from 1".to_owned());
    }
    if result.by == By::Claude {
        if result.standing != Standing::Proposed {
            p.push("standing: only the athlete accepts or rejects".to_owned());
        }
        if result.document.is_none() {
            p.push("document: needed for what is read from one".to_owned());
        }
    }
    p
}

/// Checks settings.
#[must_use]
pub fn settings(settings: &Settings) -> Problems {
    let mut p = Vec::new();
    format(settings.format, &mut p);
    p
}

/// Checks a limit.
#[must_use]
pub fn threshold(threshold: &Threshold) -> Problems {
    let mut p = Vec::new();
    format(threshold.format, &mut p);
    name("source", &threshold.source, &mut p);
    let (least, most) = match threshold.limit {
        Limit::FtpW => (30.0, 600.0),
        _ => (60.0, 230.0),
    };
    let fine = |value: f64| (least..=most).contains(&value);
    if !fine(threshold.value) || threshold.low.is_some_and(|low| !fine(low)) {
        p.push(format!("value: from {least} to {most}"));
    }
    match (threshold.limit, threshold.low) {
        (Limit::EasyHr, None) => p.push("low: easy_hr is a range, such as 120-130".to_owned()),
        (Limit::EasyHr, Some(low)) if low >= threshold.value => {
            p.push("low: it is not below the high end".to_owned());
        }
        (Limit::EasyHr, _) | (_, None) => {}
        _ => p.push("low: only easy_hr is a range".to_owned()),
    }
    if let Some(sport) = &threshold.sport
        && !Sport::ALL.iter().any(|known| known.name() == sport)
    {
        p.push("sport: not one of the sports in the records".to_owned());
    }
    p
}

/// Who may enter what. Claude does not add media: a person chooses files.
#[must_use]
pub fn who(kind: &str, by: By) -> Problems {
    if kind == fitcoach_api::kind::MEDIA && by == By::Claude {
        vec!["by: media is added by the athlete".to_owned()]
    } else {
        Vec::new()
    }
}

fn format(format: u32, p: &mut Problems) {
    if format != FORMAT {
        p.push(format!("format: {FORMAT}"));
    }
}

fn name(field: &str, value: &str, p: &mut Problems) {
    if value.trim().is_empty() {
        p.push(format!("{field}: empty"));
    }
    text(field, value, NAME_CHARS, p);
}

fn text(field: &str, value: &str, most: usize, p: &mut Problems) {
    if value.chars().count() > most {
        p.push(format!("{field}: at most {most} characters"));
    }
}

fn seconds(field: &str, value: Option<u32>, p: &mut Problems) {
    if value.is_some_and(|s| s == 0 || s > MOST_SECONDS) {
        p.push(format!("{field}: 1 to {MOST_SECONDS} seconds"));
    }
}

fn weight(at: &str, weight: Option<f64>, unit: Option<Unit>, load: Load, p: &mut Problems) {
    match (weight, unit) {
        (Some(_), None) => p.push(format!("{at}.unit: needed with a weight")),
        (None, Some(_)) => p.push(format!("{at}.weight: a unit without a weight")),
        (Some(weight), Some(unit)) => {
            if load == Load::None {
                p.push(format!("{at}.weight: this exercise has no weight"));
            }
            if !weight.is_finite() || weight < 0.0 || weight * unit.kg() > MOST_KG {
                p.push(format!("{at}.weight: 0 to {MOST_KG} kg"));
            }
        }
        (None, None) => {}
    }
}

fn media_refs(at: &str, refs: &[MediaRef], known: &Known<'_>, p: &mut Problems) {
    for (i, r) in refs.iter().enumerate() {
        if !checksum(&r.media) {
            p.push(format!("{at}[{i}].media: a SHA-256 in lowercase hex"));
        } else if !known.media.contains(&r.media) {
            p.push(format!("{at}[{i}].media: no such file was added"));
        }
    }
}

fn garmin_id(value: &str) -> bool {
    let part = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
    };
    match value.split_once('/') {
        Some((category, name)) => part(category) && part(name),
        None => part(value),
    }
}
