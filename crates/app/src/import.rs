//! Brings in the raw files that fitcoach-v2 kept (ADR-0001).
//!
//! v2's layout is `<source>/<kind>/<item>/<fetched at>.<json|fit>.zst`. Its
//! files are only read. Sources we do not keep, Strava above all, are never
//! opened.

use std::fs::{self, DirEntry};
use std::io::{self, Read as _};
use std::path::Path;

use fitcoach_store::{Batch, Content, Fetch, RawError, RawStore, Recorded, Source};
use jiff::Timestamp;
use serde_json::{Value, json};

use crate::fail::AppError;

/// No real file comes near this. It stops a damaged one from filling memory.
const LARGEST: u64 = 256 * 1024 * 1024;

/// How many refused files are named in the result; all are counted.
const NAMED: usize = 20;

#[derive(Default)]
struct Tally {
    found: u64,
    new: u64,
    repeats: u64,
    already: u64,
    forgotten: u64,
    refused: u64,
    named: Vec<Value>,
}

impl Tally {
    fn refuse(&mut self, path: &Path, why: impl std::fmt::Display) {
        self.refused += 1;
        if self.named.len() < NAMED {
            self.named
                .push(json!({ "file": path.display().to_string(), "why": why.to_string() }));
        }
    }
}

/// Imports everything under `from`. Returns the report, and whether every
/// file was taken in.
pub(crate) fn v2(raw: &mut RawStore, from: &Path) -> Result<(Value, bool), AppError> {
    let mut sources = Vec::new();
    let mut skipped = Vec::new();
    for entry in sorted(from).map_err(|err| unreadable(from, &err))? {
        let name = entry.file_name();
        match Source::SYNCED.into_iter().find(|s| name == s.name()) {
            Some(source) => sources.push((source, entry)),
            None => skipped.push(name.to_string_lossy().into_owned()),
        }
    }
    if sources.is_empty() {
        return Err(AppError::invalid(format!(
            "{} has no garmin or peloton folder: give the folder that contains them",
            from.display()
        )));
    }
    let mut tally = Tally::default();
    let batch = raw.batch()?;
    for (source, folder) in sources {
        for kind in sorted(&folder.path()).map_err(|err| unreadable(&folder.path(), &err))? {
            for item in sorted(&kind.path()).map_err(|err| unreadable(&kind.path(), &err))? {
                for file in sorted(&item.path()).map_err(|err| unreadable(&item.path(), &err))? {
                    tally.found += 1;
                    match take_in(&batch, source, &kind, &item, &file) {
                        Ok(Recorded::New) => tally.new += 1,
                        Ok(Recorded::Repeat) => tally.repeats += 1,
                        Ok(Recorded::Already) => tally.already += 1,
                        Ok(Recorded::Forgotten) => tally.forgotten += 1,
                        // The store itself failed: going on would only
                        // repeat the failure for every file.
                        Err(Refusal::Store(err)) => return Err(err.into()),
                        Err(Refusal::File(why)) => tally.refuse(&file.path(), why),
                    }
                }
            }
        }
    }
    batch.commit()?;
    let complete = tally.refused == 0;
    Ok((
        json!({
            "files_found": tally.found,
            "new_contents": tally.new,
            "repeats": tally.repeats,
            "already_recorded": tally.already,
            "forgotten_on_purpose": tally.forgotten,
            "refused": tally.refused,
            "refused_files": tally.named,
            "skipped_unopened": skipped,
        }),
        complete,
    ))
}

enum Refusal {
    File(String),
    Store(RawError),
}

impl From<&str> for Refusal {
    fn from(why: &str) -> Self {
        Self::File(why.to_owned())
    }
}

fn take_in(
    batch: &Batch<'_>,
    source: Source,
    kind: &DirEntry,
    item: &DirEntry,
    file: &DirEntry,
) -> Result<Recorded, Refusal> {
    let text = |entry: &DirEntry| {
        entry
            .file_name()
            .into_string()
            .map_err(|_| "its name is not text")
    };
    let (kind, item, name) = (text(kind)?, text(item)?, text(file)?);
    let (stamp, is_json) = match (
        name.strip_suffix(".json.zst"),
        name.strip_suffix(".fit.zst"),
    ) {
        (Some(stamp), _) => (stamp, true),
        (_, Some(stamp)) => (stamp, false),
        _ => return Err("not a .json.zst or .fit.zst file".into()),
    };
    let at = fetched_at(stamp).ok_or("its name is not a fetch time")?;
    let bytes = decompress(&file.path()).map_err(|err| Refusal::File(err.to_string()))?;
    let content = if is_json {
        Content::Json(serde_json::from_slice(&bytes).map_err(|_| "its content is not JSON")?)
    } else {
        Content::Fit(bytes)
    };
    let fetch = Fetch {
        source,
        kind: &kind,
        item: &item,
        at,
    };
    batch.record(fetch, &content).map_err(|err| match err {
        RawError::Conflict(_) | RawError::Time(_) => Refusal::File(err.to_string()),
        err => Refusal::Store(err),
    })
}

/// v2 wrote `2030-01-02T07-00-00.000Z`: colons are not safe in file names.
fn fetched_at(stamp: &str) -> Option<Timestamp> {
    let (date, time) = stamp.split_once('T')?;
    format!("{date}T{}", time.replace('-', ":")).parse().ok()
}

fn decompress(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let read = zstd::Decoder::new(fs::File::open(path)?)?
        .take(LARGEST + 1)
        .read_to_end(&mut bytes)?;
    if read as u64 > LARGEST {
        return Err(io::Error::other("it is too large to be a raw file"));
    }
    Ok(bytes)
}

/// The entries of a folder by name, without the hidden ones the system
/// leaves behind.
fn sorted(folder: &Path) -> io::Result<Vec<DirEntry>> {
    let mut entries = fs::read_dir(folder)?.collect::<io::Result<Vec<_>>>()?;
    entries.retain(|entry| !entry.file_name().as_encoded_bytes().starts_with(b"."));
    entries.sort_by_key(DirEntry::file_name);
    Ok(entries)
}

fn unreadable(path: &Path, err: &io::Error) -> AppError {
    AppError::invalid(format!("{}: {err}", path.display()))
}
