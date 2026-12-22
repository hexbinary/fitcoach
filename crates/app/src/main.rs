//! `fitcoach`: the program that connects everything.
//!
//! Results go to stdout as JSON. Every failure is one JSON object on stderr
//! with a fixed exit code, and nothing ever prompts.

mod fail;
mod import;
mod list;
mod paths;
mod rebuild;
mod sync;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use fitcoach_core::Sport;
use fitcoach_store::{DataFolder, RawStore, Source, Verified};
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
    /// Write a complete, checked copy of the original data.
    Backup {
        /// An existing folder, best on another disk. Otherwise `backups` in
        /// the data folder.
        #[arg(long)]
        to: Option<PathBuf>,
    },
}

/// Finished, but the result lists problems.
const PROBLEMS: u8 = 3;

/// A person has to log in.
const LOGIN_REQUIRED: u8 = 4;
/// A sync stopped before the end. The next one carries on.
const STOPPED_EARLY: u8 = 5;

/// A command's result, and its exit code.
type Outcome = (Value, u8);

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
        Command::Rebuild => {
            let (value, good) = rebuild::rebuild(&folder, &existing(&folder)?)?;
            Ok((value, exit(good)))
        }
        Command::Verify => Ok(checked(&existing(&folder)?.verify()?, None)),
        Command::Backup { to } => backup(&folder, to),
        Command::Upgrade { backup_to } => upgrade(&folder, backup_to),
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
    Ok((
        json!({
            "version": env!("CARGO_PKG_VERSION"),
            "data_folder": folder.path().display().to_string(),
            "data_folder_exists": folder.exists(),
            "raw": raw,
            "records": rebuild::last(folder, store.as_ref())?,
            "last_sync": sync::last(folder),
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
    Ok(checked(&raw.backup(&path)?, Some(&path)))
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
