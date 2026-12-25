//! `fitcoach`: the program that connects everything.
//!
//! Results go to stdout as JSON. Every failure is one JSON object on stderr
//! with a fixed exit code, and nothing ever prompts.

mod detail;
mod document;
mod enter;
mod facts;
mod fail;
mod forget;
mod import;
mod library;
mod list;
mod media;
mod models;
mod pages;
mod paths;
mod phone;
mod progress;
mod rebuild;
mod results;
mod serve;
mod strength;
mod sync;
mod threshold;
mod watch;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use fitcoach_api::{By, FORMAT, SETTINGS_ITEM, Unit, kind};
use fitcoach_core::Sport;
use fitcoach_store::{DataFolder, MediaStore, RawStore, RecordReader, Source, Verified};
use jiff::Timestamp;
use jiff::civil::Date;
use serde_json::{Value, json};

use crate::fail::AppError;
use crate::sync::Went;

/// A personal endurance and strength coach you run for yourself.
#[derive(Debug, Parser)]
#[command(
    name = "fitcoach",
    version,
    after_help = "Your data is kept in one folder outside this program. Set \
        FITCOACH_HOME to choose another.\n\nExit codes: 0 ok, 1 internal, 2 invalid input, 3 finished, \
        but the result lists problems, 4 a person has to log in, 5 a sync stopped early: try \
        again later."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Show where your data is kept and how much there is. Changes nothing.
    Status,
    /// Bring in the raw Garmin and Peloton files kept by fitcoach-v2. Its
    /// files are only read, and importing again changes nothing.
    ImportV2 {
        /// The folder that contains `garmin` and `peloton`.
        folder: PathBuf,
    },
    /// Bring in what is new from Garmin and Peloton. The first time, that is
    /// all history, which takes hours for Garmin: it can be stopped at any
    /// moment, and the next sync carries on. Only reads, with the logins
    /// kept by the `connectstack` and `spinstack` commands.
    Sync {
        /// Only this source. Otherwise both.
        #[arg(value_parser = source, value_name = "garmin|peloton")]
        source: Option<Source>,
        /// Nothing before this day. Otherwise back to the first day with
        /// data, which is found by itself.
        #[arg(long, value_name = "YYYY-MM-DD")]
        since: Option<Date>,
        /// At most this many reads from each source.
        #[arg(long)]
        limit: Option<u64>,
        /// Say on stderr which month is being fetched.
        #[arg(long)]
        progress: bool,
    },
    /// List activities, newest first. An empty value is unknown.
    Activities {
        #[command(flatten)]
        range: list::Asked,
        /// Only this sport.
        #[arg(long, value_parser = list::sport)]
        sport: Option<Sport>,
    },
    /// List days, newest first: sleep, HRV, resting heart rate, weight. An
    /// empty value is unknown.
    Days {
        #[command(flatten)]
        range: list::Asked,
    },
    /// Training by week, Monday to Sunday, newest first: sessions and minutes
    /// by sport. Says up to which day anything is known, and on how many
    /// days a watch recorded anything.
    Weeks {
        #[command(flatten)]
        asked: facts::Asked,
    },
    /// Breaks in training, newest first: how long, what was done in them,
    /// and the weeks before and after. No cause is given. Walks, mobility
    /// and physio do not end one.
    Gaps {
        #[command(flatten)]
        asked: facts::Asked,
        /// Breaks from this sport alone, whatever else was done.
        #[arg(long, value_parser = list::sport)]
        sport: Option<Sport>,
        /// Only from this many full days on. Otherwise 7.
        #[arg(long, value_parser = clap::value_parser!(u32).range(1..=365))]
        min_days: Option<u32>,
    },
    /// Sleep, HRV and resting heart rate: the median of the last 7 nights,
    /// next to the 60 before them and the range most of those were in. Only
    /// numbers, no judgement. With too few nights a value is unknown.
    Recovery {
        /// As of this day. Otherwise today.
        #[arg(long, value_name = "YYYY-MM-DD")]
        date: Option<Date>,
    },
    /// One session in detail: time in and above a heart-rate range, its
    /// thirds, running and walking, laps, form, and a Peloton ride against
    /// its class. Only numbers, no judgement. What was not measured is
    /// unknown.
    Session {
        #[command(flatten)]
        asked: detail::AskedSession,
    },
    /// Pace or power at the same heart rate, session by session, and the
    /// last 28 days next to the 28 before. Only sessions marked comparable
    /// count there.
    Effort {
        #[command(flatten)]
        asked: detail::AskedEffort,
    },
    /// Weight and steps as 7-day averages, newest first, with how many days
    /// each rests on. With fewer than 3 an average is unknown.
    Body {
        #[command(flatten)]
        asked: detail::AskedBody,
    },
    /// The athlete's own limits, such as the heart rates for easy sessions,
    /// each with the day it holds from and where it comes from.
    Threshold {
        #[command(subcommand)]
        action: threshold::Action,
    },
    /// List strength and physio sessions, newest first, each set in one
    /// short line in the athlete's weight unit.
    Strength {
        #[command(flatten)]
        range: list::Asked,
    },
    /// Each weighted exercise: its last session, and a suggested next
    /// weight with the reason. A default for whoever writes the plan; never
    /// applied by itself.
    Progress {
        /// As of this day. Otherwise today.
        #[arg(long, value_name = "YYYY-MM-DD")]
        date: Option<Date>,
    },
    /// Make the list of activities and days again from the original data. A
    /// sync already does this at its end.
    Rebuild,
    /// Check that the original data is complete and undamaged.
    Verify,
    /// Bring the original data's file up to this version of fitcoach. A
    /// checked backup is written first, and nothing changes if any count
    /// differs.
    Upgrade {
        /// Where the backup goes: an existing folder. Otherwise `backups` in
        /// the data folder.
        #[arg(long)]
        backup_to: Option<PathBuf>,
    },
    /// The exercise catalog: one entry per exercise, strength and physio.
    Exercise {
        #[command(subcommand)]
        action: ExerciseAction,
    },
    /// Plan a session from a JSON file (`-` for stdin). Without an id, one
    /// is made from the content. Sending a plan again with its id corrects
    /// it.
    PlanSession {
        /// The plan's id.
        id: Option<String>,
        #[command(flatten)]
        input: Input,
    },
    /// Log a strength or physio session from a JSON file (`-` for stdin).
    /// Without an id, one is made from the content. Sending a log again with
    /// its id corrects it; the old version is kept.
    Log {
        /// The log's id.
        id: Option<String>,
        #[command(flatten)]
        input: Input,
    },
    /// Take back a log or a planned session entered by mistake. It is kept,
    /// marked as withdrawn, and no longer counts.
    Withdraw {
        /// `log` or `plan`.
        #[arg(value_parser = ["log", "plan"])]
        what: String,
        /// Its id.
        id: String,
        #[command(flatten)]
        who: Who,
    },
    /// Images and videos, for exercises and logged workouts. Each file is
    /// kept once, named by its checksum; attach it by that checksum.
    Media {
        #[command(subcommand)]
        action: MediaAction,
    },
    /// Reports, results, papers and books. Each original is kept unchanged,
    /// and its text is taken on this computer, to be searched.
    Document {
        #[command(subcommand)]
        action: document::Action,
    },
    /// Laboratory results and body scans. What was read from a document only
    /// counts once the athlete accepted it.
    Result {
        #[command(subcommand)]
        action: results::Action,
    },
    /// Find passages in documents by their words, and by their meaning once
    /// `models get` was run. Published knowledge only, unless another shelf
    /// is asked for. These are the closest passages, not always an answer.
    /// The text is for finding a place: check a number on the original page.
    Search {
        /// A question, or words to look for.
        #[arg(required = true)]
        words: Vec<String>,
        #[command(flatten)]
        asked: library::Asked,
    },
    /// The two small models that search by meaning. They run on this
    /// computer.
    Models {
        #[command(subcommand)]
        action: models::Action,
    },
    /// Change the athlete's settings.
    Settings {
        /// The unit weights are shown in.
        #[arg(long, value_parser = unit, value_name = "lb|kg")]
        weight_unit: Unit,
        #[command(flatten)]
        who: Who,
    },
    /// Delete original data on purpose: a source, a kind or one item, with
    /// what was built from it. Without --yes it only shows what would go.
    /// A note of what was deleted is kept, never the content, and it is not
    /// taken in again.
    Forget {
        /// garmin, peloton or entered.
        #[arg(value_parser = any_source, value_name = "garmin|peloton|entered")]
        source: Source,
        /// Only this kind, such as `strength_log` or `media`.
        #[arg(long)]
        kind: Option<String>,
        /// Only this item; needs --kind.
        #[arg(long)]
        item: Option<String>,
        /// Why, for the note.
        #[arg(long)]
        reason: String,
        /// Delete it for good.
        #[arg(long)]
        yes: bool,
    },
    /// Answer the phone and the browser on this computer only, until
    /// stopped. `tailscale serve` brings your own devices to it, and only
    /// requests from --owner are let in.
    Serve {
        /// Your Tailscale login, such as you@example.com.
        #[arg(long)]
        owner: String,
        /// The port on this computer.
        #[arg(long, default_value_t = serve::PORT)]
        port: u16,
    },
    /// Write a complete, checked copy of the original data.
    Backup {
        /// An existing folder, best on another disk. Otherwise `backups` in
        /// the data folder.
        #[arg(long)]
        to: Option<PathBuf>,
    },
}

/// What to do with the catalog.
#[derive(Debug, Subcommand)]
enum ExerciseAction {
    /// Add an exercise from a JSON file (`-` for stdin). Its id never
    /// changes; everything else can.
    Add {
        /// A short id such as `db-bench-press`.
        id: String,
        #[command(flatten)]
        input: Input,
    },
    /// Replace an exercise's current version with a JSON file.
    Change {
        /// Its id.
        id: String,
        #[command(flatten)]
        input: Input,
    },
    /// List the catalog.
    List {
        /// Also the retired ones.
        #[arg(long)]
        retired: bool,
    },
    /// Stop offering an exercise. Old logs still name it.
    Retire {
        /// Its id.
        id: String,
        #[command(flatten)]
        who: Who,
    },
}

/// What to do with media.
#[derive(Debug, Subcommand)]
enum MediaAction {
    /// Add an image or a video. Adding it again changes nothing.
    Add {
        /// The file.
        path: PathBuf,
        /// It came from elsewhere: --licence, --author and --source are
        /// needed.
        #[arg(long)]
        elsewhere: bool,
        /// Its licence, such as CC-BY-4.0.
        #[arg(long)]
        licence: Option<String>,
        /// Who made it.
        #[arg(long)]
        author: Option<String>,
        /// Where it came from.
        #[arg(long)]
        source: Option<String>,
        /// When it was taken.
        #[arg(long, value_name = "TIME")]
        taken_at: Option<Timestamp>,
    },
}

/// A JSON value to enter.
#[derive(Debug, clap::Args)]
struct Input {
    /// The JSON file, or `-` for stdin.
    #[arg(long)]
    file: PathBuf,
    /// When this version was saved where it was made. Otherwise now.
    #[arg(long, value_name = "TIME")]
    saved_at: Option<Timestamp>,
}

/// Who is making a change that has no JSON of its own.
#[derive(Debug, clap::Args)]
struct Who {
    /// `athlete` or `claude`.
    #[arg(long, value_parser = by)]
    by: By,
}

/// Finished, but the result lists problems.
const PROBLEMS: u8 = 3;

/// A person has to log in.
const LOGIN_REQUIRED: u8 = 4;
/// A sync stopped before the end. The next one carries on.
const STOPPED_EARLY: u8 = 5;

/// A command's result, and its exit code.
type Outcome = (Value, u8);

fn by(name: &str) -> Result<By, String> {
    match name {
        "athlete" => Ok(By::Athlete),
        "claude" => Ok(By::Claude),
        _ => Err("it is athlete or claude".to_owned()),
    }
}

fn unit(name: &str) -> Result<Unit, String> {
    match name {
        "lb" => Ok(Unit::Lb),
        "kg" => Ok(Unit::Kg),
        _ => Err("it is lb or kg".to_owned()),
    }
}

fn any_source(name: &str) -> Result<Source, String> {
    let found = Source::ALL.into_iter().find(|s| s.name() == name);
    found.ok_or_else(|| "it is garmin, peloton or entered".to_owned())
}

fn source(name: &str) -> Result<Source, String> {
    let found = Source::SYNCED.into_iter().find(|s| s.name() == name);
    found.ok_or_else(|| "it is garmin or peloton".to_owned())
}

const fn exit(good: bool) -> u8 {
    if good { 0 } else { PROBLEMS }
}

fn main() -> ExitCode {
    let result = match Cli::try_parse() {
        Ok(cli) => run(cli.command),
        Err(err) => return fail::from_clap(&err),
    };
    match result.and_then(|(value, code)| print(&value).map(|()| code)) {
        Ok(code) => ExitCode::from(code),
        Err(err) => err.report(),
    }
}

fn run(command: Command) -> Result<Outcome, AppError> {
    let folder = paths::data_folder()?;
    match command {
        Command::Status => status(&folder),
        Command::ImportV2 { folder: from } => {
            if !from.is_dir() {
                return Err(AppError::invalid(format!(
                    "{} is not a folder",
                    from.display()
                )));
            }
            let (value, good) = import::v2(&mut RawStore::open(&folder)?, &from)?;
            Ok((value, exit(good)))
        }
        Command::Sync {
            source,
            since,
            limit,
            progress,
        } => {
            let asked = sync::Asked {
                source,
                since,
                limit,
                progress,
            };
            let (value, went) = sync::sync(&folder, &asked)?;
            let code = match went {
                Went::Well => 0,
                Went::WithProblems => PROBLEMS,
                Went::NeedsLogin => LOGIN_REQUIRED,
                Went::StoppedEarly => STOPPED_EARLY,
            };
            Ok((value, code))
        }
        Command::Activities { range, sport } => Ok((list::activities(&folder, &range, sport)?, 0)),
        Command::Days { range } => Ok((list::days(&folder, &range)?, 0)),
        Command::Weeks { asked } => {
            let now = jiff::ZonedDateTime::now();
            let value = facts::weeks(&folder, &asked, now.date(), now.time_zone())?;
            Ok((value, 0))
        }
        Command::Gaps {
            asked,
            sport,
            min_days,
        } => {
            let now = jiff::ZonedDateTime::now();
            let (today, zone) = (now.date(), now.time_zone());
            let value = facts::gaps(&folder, &asked, sport, min_days, today, zone)?;
            Ok((value, 0))
        }
        Command::Recovery { date } => {
            let now = jiff::ZonedDateTime::now();
            let day = date.unwrap_or_else(|| now.date());
            Ok((facts::nights(&folder, day, now.time_zone())?, 0))
        }
        command @ (Command::Session { .. }
        | Command::Effort { .. }
        | Command::Body { .. }
        | Command::Threshold { .. }) => detail(&folder, command),
        Command::Strength { range } => Ok((strength::sessions(&folder, &range)?, 0)),
        Command::Progress { date } => {
            let today = date.unwrap_or_else(|| jiff::ZonedDateTime::now().date());
            Ok((progress::list(&folder, today)?, 0))
        }
        Command::Rebuild => {
            let (mut value, good) = rebuild::rebuild(&folder, &existing(&folder)?)?;
            if let Some(read) = library::make_vectors(&folder)? {
                value["passages_read"] = read.into();
            }
            Ok((value, exit(good)))
        }
        Command::Verify => {
            let raw = existing(&folder)?;
            let mut verified = raw.verify()?;
            let files = MediaStore::of(&folder)
                .verify()
                .map_err(|err| AppError::internal(err.to_string()))?;
            verified.contents += files.contents;
            verified.problems.extend(files.problems);
            verified.problems.extend(library::missing(&folder, &raw)?);
            Ok(checked(&verified, None))
        }
        Command::Backup { to } => backup(&folder, to),
        Command::Serve { owner, port } => {
            serve::run(serve::Shared::new(folder, owner), port)?;
            Ok((json!({ "stopped": true }), 0))
        }
        Command::Upgrade { backup_to } => upgrade(&folder, backup_to),
        Command::Document { action } => document::run(&folder, action),
        Command::Result { action } => results::run(&folder, action),
        Command::Models { action } => models::run(&folder, action),
        Command::Search { words, asked } => {
            Ok((library::search(&folder, &words.join(" "), &asked)?, 0))
        }
        other => entry(&folder, other),
    }
}

/// Sessions and trends, and the limits they are read with (ADR-0014).
fn detail(folder: &DataFolder, command: Command) -> Result<Outcome, AppError> {
    let now = jiff::ZonedDateTime::now();
    let value = match command {
        Command::Session { asked } => detail::session(folder, &asked)?,
        Command::Effort { asked } => detail::efforts(folder, &asked, now.date())?,
        Command::Body { asked } => detail::body(folder, &asked, now.date(), now.time_zone())?,
        Command::Threshold { action } => threshold::run(folder, action, now.date())?,
        _ => return Err(AppError::internal("not a command about sessions")),
    };
    Ok((value, 0))
}

/// The commands that enter or delete data.
fn entry(folder: &DataFolder, command: Command) -> Result<Outcome, AppError> {
    match command {
        Command::Forget {
            source,
            kind: item_kind,
            item,
            reason,
            yes,
        } => {
            let asked = forget::Asked {
                source,
                kind: item_kind.as_deref(),
                item: item.as_deref(),
                reason: &reason,
                yes,
            };
            Ok((forget::forget(folder, &asked)?, 0))
        }
        Command::Exercise { action } => exercise(folder, action),
        Command::PlanSession { id, input } => entered(
            folder,
            "plan-session",
            kind::PLANNED_SESSION,
            id,
            &input,
            enter::Exists::Either,
        ),
        Command::Log { id, input } => entered(
            folder,
            "log",
            kind::STRENGTH_LOG,
            id,
            &input,
            enter::Exists::Either,
        ),
        Command::Withdraw { what, id, who } => {
            let item_kind = if what == "log" {
                kind::STRENGTH_LOG
            } else {
                kind::PLANNED_SESSION
            };
            let by = by_value(who.by);
            let value = enter::amend(folder, "withdraw", item_kind, &id, Timestamp::now(), |v| {
                v["withdrawn"] = true.into();
                v["by"] = by;
            })?;
            Ok((value, 0))
        }
        Command::Media {
            action:
                MediaAction::Add {
                    path,
                    elsewhere,
                    licence,
                    author,
                    source,
                    taken_at,
                },
        } => {
            let credits = media::Credits {
                licence,
                author,
                source,
            };
            let added = media::Added {
                by: By::Athlete,
                taken_at,
                saved_at: Timestamp::now(),
            };
            Ok((media::add(folder, &path, elsewhere, credits, added)?, 0))
        }
        Command::Settings { weight_unit, who } => {
            let value = json!({
                "format": FORMAT,
                "by": by_value(who.by),
                "weight_unit": weight_unit.name(),
            });
            let entry = enter::Entry {
                command: "settings",
                kind: kind::SETTINGS,
                id: Some(SETTINGS_ITEM.to_owned()),
                value,
                saved_at: Timestamp::now(),
                exists: enter::Exists::Either,
                check: true,
            };
            Ok((enter::enter(folder, entry)?, 0))
        }
        _ => Err(AppError::internal("not a command that enters data")),
    }
}

fn exercise(folder: &DataFolder, action: ExerciseAction) -> Result<Outcome, AppError> {
    match action {
        ExerciseAction::Add { id, input } => entered(
            folder,
            "exercise add",
            kind::EXERCISE,
            Some(id),
            &input,
            enter::Exists::No,
        ),
        ExerciseAction::Change { id, input } => entered(
            folder,
            "exercise change",
            kind::EXERCISE,
            Some(id),
            &input,
            enter::Exists::Yes,
        ),
        ExerciseAction::List { retired } => Ok((strength::exercises(folder, retired)?, 0)),
        ExerciseAction::Retire { id, who } => {
            let by = by_value(who.by);
            let value = enter::amend(
                folder,
                "exercise retire",
                kind::EXERCISE,
                &id,
                Timestamp::now(),
                |v| {
                    v["retired"] = true.into();
                    v["by"] = by;
                },
            )?;
            Ok((value, 0))
        }
    }
}

fn entered(
    folder: &DataFolder,
    command: &str,
    item_kind: &'static str,
    id: Option<String>,
    input: &Input,
    exists: enter::Exists,
) -> Result<Outcome, AppError> {
    let entry = enter::Entry {
        command,
        kind: item_kind,
        id,
        value: enter::json_from(&input.file)?,
        saved_at: input.saved_at.unwrap_or_else(Timestamp::now),
        exists,
        check: true,
    };
    Ok((enter::enter(folder, entry)?, 0))
}

fn by_value(by: By) -> Value {
    match by {
        By::Athlete => "athlete".into(),
        By::Claude => "claude".into(),
    }
}

fn status(folder: &DataFolder) -> Result<Outcome, AppError> {
    let store = RawStore::open_existing(folder)?;
    let raw = match &store {
        None => Value::Null,
        Some(raw) => {
            let counts = raw.counts()?;
            let sources: serde_json::Map<_, _> = counts
                .sources
                .into_iter()
                .map(|s| {
                    let about = json!({ "fetches": s.fetches, "latest_fetch": s.latest });
                    (s.source, about)
                })
                .collect();
            json!({ "version": raw.version(), "contents": counts.contents, "sources": sources })
        }
    };
    let reader = RecordReader::open(folder)?;
    let now = jiff::ZonedDateTime::now();
    let watch = watch::Watch::look(store.as_ref(), reader.as_ref(), &now)?;
    Ok((
        json!({
            "version": env!("CARGO_PKG_VERSION"),
            "data_folder": folder.path().display().to_string(),
            "data_folder_exists": folder.exists(),
            "raw": raw,
            "records": rebuild::last(folder, store.as_ref())?,
            "last_sync": sync::last(folder),
            "watch": watch.object(),
        }),
        0,
    ))
}

fn upgrade(folder: &DataFolder, to: Option<PathBuf>) -> Result<Outcome, AppError> {
    existing(folder)?;
    let mut raw = RawStore::open(folder)?;
    let from = raw.version();
    if from == 2 {
        return Ok((json!({ "from": from, "to": from, "changed": false }), 0));
    }
    let (backed_up, code) = backup(folder, to)?;
    if code != 0 {
        return Ok((json!({ "changed": false, "backup": backed_up }), code));
    }
    let upgraded = raw.upgrade()?;
    let (verified, code) = checked(&raw.verify()?, None);
    Ok((
        json!({
            "from": upgraded.from,
            "to": upgraded.to,
            "changed": true,
            "fetches": upgraded.fetches,
            "backup": backed_up["file"],
            "verified": verified,
        }),
        code,
    ))
}

fn backup(folder: &DataFolder, to: Option<PathBuf>) -> Result<Outcome, AppError> {
    let raw = existing(folder)?;
    let target = if let Some(to) = to {
        // The same rules as the data folder: never in a repository.
        let target = DataFolder::at(
            std::path::absolute(to)
                .map_err(|err| AppError::invalid(format!("the backup folder: {err}")))?,
        )?;
        if !target.exists() {
            return Err(AppError::invalid(format!(
                "{} does not exist: is the disk connected?",
                target.path().display()
            )));
        }
        target
    } else {
        let target = DataFolder::at(folder.path().join("backups"))?;
        target.create()?;
        target
    };
    let name = format!("raw-{}.db", Timestamp::now().strftime("%Y%m%dT%H%M%SZ"));
    let path = target.path().join(name);
    let (mut value, code) = checked(&raw.backup(&path)?, Some(&path));
    if code == 0 {
        let copied = MediaStore::of(folder)
            .backup(target.path())
            .map_err(|err| AppError::internal(err.to_string()))?;
        value["media_files_copied"] = copied.into();
    }
    Ok((value, code))
}

fn existing(folder: &DataFolder) -> Result<RawStore, AppError> {
    RawStore::open_existing(folder)?
        .ok_or_else(|| AppError::invalid("there is no original data yet"))
}

fn checked(verified: &Verified, file: Option<&Path>) -> Outcome {
    let good = verified.problems.is_empty();
    let problems: Vec<&str> = verified.problems.iter().map(|p| p.0.as_str()).collect();
    let mut value = json!({
        "ok": good,
        "contents_checked": verified.contents,
        "problems": problems,
    });
    // A copy with problems is not kept, so there is no file to name.
    if let Some(file) = file.filter(|_| good) {
        value["file"] = file.display().to_string().into();
    }
    (value, exit(good))
}

fn print(value: &Value) -> Result<(), AppError> {
    writeln!(std::io::stdout().lock(), "{value}")
        .map_err(|err| AppError::internal(format!("writing the result: {err}")))
}
