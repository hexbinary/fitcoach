//! Brings in what is new from Garmin and Peloton (ADR-0002).

use std::fs::{File, TryLockError};
use std::io::Write as _;

use fitcoach_sources::{Options, Outcome, Report, SessionError};
use fitcoach_store::{DataFolder, RawStore, Source};
use jiff::civil::Date;
use jiff::{Timestamp, ZonedDateTime};
use serde_json::{Value, json};

use crate::fail::AppError;
use crate::rebuild;

/// What the person asked for.
pub(crate) struct Asked {
    pub(crate) source: Option<Source>,
    pub(crate) since: Option<Date>,
    pub(crate) limit: Option<u64>,
    pub(crate) progress: bool,
}

/// How well it went, worst last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Went {
    Well,
    WithProblems,
    StoppedEarly,
    NeedsLogin,
}

/// Syncs the sources asked for, one after the other, then rebuilds the
/// records. Trouble with one does not stop the next.
pub(crate) fn sync(folder: &DataFolder, asked: &Asked) -> Result<(Value, Went), AppError> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|err| AppError::internal(format!("starting: {err}")))?;
    let mut results = serde_json::Map::new();
    let mut worst = Went::Well;
    // Peloton first: it takes minutes where Garmin's first sync takes hours.
    for source in [Source::Peloton, Source::Garmin] {
        if asked.source.is_some_and(|only| only != source) {
            continue;
        }
        let (value, went) = runtime.block_on(one(folder, source, asked))?;
        results.insert(source.name().to_owned(), value);
        worst = worst.max(went);
    }
    // What did arrive is worth having, however the sync ended. A failure here
    // must not hide how it did.
    let rebuilt = RawStore::open(folder)
        .map_err(AppError::from)
        .and_then(|raw| rebuild::rebuild(folder, &raw));
    let (records, good) = rebuilt.unwrap_or_else(|err| (err.object(), false));
    results.insert("records".to_owned(), records);
    if !good {
        worst = worst.max(Went::WithProblems);
    }
    Ok((results.into(), worst))
}

async fn one(
    folder: &DataFolder,
    source: Source,
    asked: &Asked,
) -> Result<(Value, Went), AppError> {
    let started = Timestamp::now();
    let mut raw = RawStore::open(folder)?;
    // Held until the end. The system frees it if the program dies.
    let _lock = lock(folder, source)?;
    let options = Options {
        today: ZonedDateTime::now().date(),
        since: asked.since,
        limit: asked.limit,
    };
    let mut note = |month: &str| {
        if asked.progress {
            let line = json!({ "syncing": source.name(), "month": month, "at": Timestamp::now() });
            // Progress nobody can read is no reason to stop.
            let _ = writeln!(std::io::stderr().lock(), "{line}");
        }
    };
    let clock = &Timestamp::now;
    let report = match source {
        Source::Garmin => match fitcoach_sources::garmin_session() {
            Ok(garmin) => Ok(fitcoach_sources::sync_garmin(
                &garmin, &mut raw, options, clock, &mut note,
            )
            .await?),
            Err(err) => Err(err),
        },
        Source::Peloton => match fitcoach_sources::peloton_session() {
            Ok(peloton) => {
                Ok(fitcoach_sources::sync_peloton(&peloton, &mut raw, options, clock).await?)
            }
            Err(err) => Err(err),
        },
        Source::Entered => return Err(AppError::invalid("entered data is not synced")),
    };
    let (mut value, went) = match report {
        Ok(report) => told(source, &report),
        Err(err) => no_session(&err),
    };
    value["started"] = started.to_string().into();
    value["ended"] = Timestamp::now().to_string().into();
    remember(folder, source, &value)?;
    Ok((value, went))
}

fn told(source: Source, report: &Report) -> (Value, Went) {
    let problems: Vec<Value> = report
        .problems
        .iter()
        .map(|p| json!({ "kind": p.kind, "item": p.item, "why": p.why }))
        .collect();
    let mut value = json!({
        "outcome": report.outcome.name(),
        "reads": report.reads,
        "new_contents": report.new,
        "history_from": report.history_from.map(|day| day.to_string()),
        "failed": report.failed,
        "problems": problems,
    });
    let went = match report.outcome {
        Outcome::LoginRequired => {
            let command = match source {
                Source::Garmin => "connectstack",
                Source::Peloton => "spinstack",
                Source::Entered => "fitcoach",
            };
            value["message"] = format!("a person runs `{command} auth login`").into();
            Went::NeedsLogin
        }
        Outcome::RateLimited | Outcome::Failing => Went::StoppedEarly,
        Outcome::Complete | Outcome::Limit if report.failed > 0 => Went::WithProblems,
        Outcome::Complete | Outcome::Limit => Went::Well,
    };
    (value, went)
}

fn no_session(err: &SessionError) -> (Value, Went) {
    let value = json!({
        "outcome": Outcome::LoginRequired.name(),
        "message": err.to_string(),
    });
    (value, Went::NeedsLogin)
}

/// Two syncs of one source at once would ask for everything twice.
fn lock(folder: &DataFolder, source: Source) -> Result<File, AppError> {
    let path = folder.path().join(format!("sync-{}.lock", source.name()));
    let file = File::create(&path)
        .map_err(|err| AppError::internal(format!("{}: {err}", path.display())))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(AppError::invalid(format!(
            "a {} sync is already running",
            source.name()
        ))),
        Err(TryLockError::Error(err)) => {
            Err(AppError::internal(format!("{}: {err}", path.display())))
        }
    }
}

fn result_file(folder: &DataFolder, source: Source) -> std::path::PathBuf {
    folder.path().join(format!("sync-{}.json", source.name()))
}

/// Keeps the result for `status`.
fn remember(folder: &DataFolder, source: Source, result: &Value) -> Result<(), AppError> {
    let path = result_file(folder, source);
    let partial = path.with_extension("partial");
    std::fs::write(&partial, result.to_string())
        .and_then(|()| std::fs::rename(&partial, &path))
        .map_err(|err| AppError::internal(format!("{}: {err}", path.display())))
}

/// How the last sync of each source ended; `null` if there was none.
pub(crate) fn last(folder: &DataFolder) -> Value {
    let results = Source::SYNCED.into_iter().map(|source| {
        let result = match std::fs::read(result_file(folder, source)) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| json!({ "outcome": "unknown", "message": "unreadable" })),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Value::Null,
            Err(err) => json!({ "outcome": "unknown", "message": err.to_string() }),
        };
        (source.name().to_owned(), result)
    });
    Value::Object(results.collect())
}
