//! The raw store: original data, append-only, each content kept once
//! (ADR-0001).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use rusqlite::{Connection, OpenFlags, OptionalExtension as _, Transaction, params};
use serde_json::Value;
use sha2::{Digest as _, Sha256};

use crate::DataFolder;

const FILE: &str = "raw.db";
/// Raised when the tables change; an older program refuses a newer file.
const VERSION: i64 = 1;
const ZSTD_LEVEL: i32 = 9;

const SCHEMA: &str = "
create table payload (
    hash   blob    primary key check (length(hash) = 32),
    format text    not null check (format in ('json', 'fit')),
    size   integer not null check (size >= 0),
    body   blob    not null
) strict;

create table fetch (
    id         integer primary key,
    source     text not null check (source in ('garmin', 'peloton')),
    kind       text not null check (kind <> ''),
    item       text not null check (item <> ''),
    fetched_at text not null check (length(fetched_at) = 24),
    hash       blob not null references payload (hash),
    unique (source, kind, item, fetched_at)
) strict;

create index fetch_hash on fetch (hash);

create trigger payload_no_update before update on payload
    begin select raise(abort, 'the raw store is append-only'); end;
create trigger payload_no_delete before delete on payload
    begin select raise(abort, 'the raw store is append-only'); end;
create trigger fetch_no_update before update on fetch
    begin select raise(abort, 'the raw store is append-only'); end;
create trigger fetch_no_delete before delete on fetch
    begin select raise(abort, 'the raw store is append-only'); end;
";

/// What went wrong in the raw store. Messages name items, never contents.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum RawError {
    /// `SQLite` refused.
    #[error("the raw store: {0}")]
    Database(#[from] rusqlite::Error),
    /// Compressing or reading a file failed.
    #[error("the raw store: {0}")]
    Io(#[from] std::io::Error),
    /// The file was made by a newer fitcoach.
    #[error("the raw store has version {found}, and this program knows up to {VERSION}")]
    Newer {
        /// The file's version.
        found: i64,
    },
    /// This fetch is already recorded, with another content.
    #[error("{0} is already recorded with a different content")]
    Conflict(String),
    /// A stored content does not match its checksum.
    #[error("{0} is damaged: its content does not match its checksum")]
    Damaged(String),
    /// Fetch times are kept as years 0 to 9999.
    #[error("{0} has a fetch time out of range")]
    Time(String),
    /// A backup never replaces a file.
    #[error("{} already exists", .0.display())]
    BackupExists(PathBuf),
}

/// Where data comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    /// Garmin Connect.
    Garmin,
    /// Peloton.
    Peloton,
}

impl Source {
    /// Every source there is.
    pub const ALL: [Self; 2] = [Self::Garmin, Self::Peloton];

    /// The name used in the store.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Garmin => "garmin",
            Self::Peloton => "peloton",
        }
    }
}

/// One thing fetched at one moment.
#[derive(Debug, Clone, Copy)]
pub struct Fetch<'a> {
    /// Where it came from.
    pub source: Source,
    /// What it is, such as `sleep`.
    pub kind: &'a str,
    /// The source's own id, or a date.
    pub item: &'a str,
    /// When it was fetched. Kept to the millisecond.
    pub at: Timestamp,
}

impl Fetch<'_> {
    fn label(&self) -> String {
        format!(
            "{} {} {} at {}",
            self.source.name(),
            self.kind,
            self.item,
            self.at
        )
    }
}

/// An original content.
#[derive(Clone, PartialEq)]
pub enum Content {
    /// A JSON answer. Every field and value, in no particular field order.
    Json(Value),
    /// A FIT file, byte for byte.
    Fit(Vec<u8>),
}

/// Says what it is, not what is in it: `Debug` output ends up in logs.
impl std::fmt::Debug for Content {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Json(_) => f.write_str("Json(..)"),
            Self::Fit(bytes) => write!(f, "Fit({} bytes)", bytes.len()),
        }
    }
}

impl Content {
    const fn format(&self) -> &'static str {
        match self {
            Self::Json(_) => "json",
            Self::Fit(_) => "fit",
        }
    }

    /// The bytes that are stored and checksummed.
    fn bytes(&self) -> Vec<u8> {
        match self {
            Self::Json(value) => {
                let mut out = String::new();
                write_sorted(value, &mut out);
                out.into_bytes()
            }
            Self::Fit(bytes) => bytes.clone(),
        }
    }
}

/// Writes JSON with sorted keys and no spaces. Sorting is done here, not
/// left to `serde_json`: another crate can turn on its `preserve_order`
/// feature for the whole program, which would change every checksum.
fn write_sorted(value: &Value, out: &mut String) {
    match value {
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_sorted(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut fields: Vec<_> = map.iter().collect();
            fields.sort_unstable_by_key(|(name, _)| name.as_str());
            out.push('{');
            for (i, (name, field)) in fields.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::from(name.as_str()).to_string());
                out.push(':');
                write_sorted(field, out);
            }
            out.push('}');
        }
        scalar => out.push_str(&scalar.to_string()),
    }
}

/// What recording a fetch did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recorded {
    /// A content the store did not have.
    New,
    /// A new fetch of a content the store already had.
    Repeat,
    /// This very fetch was already recorded. Nothing changed.
    Already,
}

/// A content, and when it was fetched.
#[derive(Debug, Clone, PartialEq)]
pub struct Fetched {
    /// When it was fetched.
    pub at: Timestamp,
    /// What was fetched.
    pub content: Content,
}

/// How much the store holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Counts {
    /// Distinct contents.
    pub contents: u64,
    /// The sources that have any fetch.
    pub sources: Vec<SourceCounts>,
}

/// How much the store holds from one source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceCounts {
    /// The source's name.
    pub source: String,
    /// Fetches recorded.
    pub fetches: u64,
    /// The latest fetch.
    pub latest: String,
}

/// What [`RawStore::verify`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verified {
    /// Contents checked.
    pub contents: u64,
    /// What is wrong. Empty when all is well.
    pub problems: Vec<Problem>,
}

/// Something [`RawStore::verify`] found wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem(pub String);

/// The store of original data in a data folder.
#[derive(Debug)]
pub struct RawStore {
    db: Connection,
}

impl RawStore {
    /// Opens the store, creating the folder and the file if needed.
    ///
    /// # Errors
    ///
    /// If the folder or file cannot be made or read, or is from a newer
    /// fitcoach.
    pub fn open(folder: &DataFolder) -> Result<Self, RawError> {
        folder.create().map_err(std::io::Error::other)?;
        let path = folder.path().join(FILE);
        private_file(&path)?;
        let mut db = Connection::open(path)?;
        db.pragma_update(None, "journal_mode", "wal")?;
        // An exclusive transaction: two programs starting together must not
        // both create the tables.
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if version(&tx)? == 0 {
            tx.execute_batch(SCHEMA)?;
            tx.pragma_update(None, "user_version", VERSION)?;
        }
        tx.commit()?;
        Self::ready(db)
    }

    /// Opens the store for reading only; `None` if there is none yet.
    ///
    /// # Errors
    ///
    /// If the file cannot be read, or is from a newer fitcoach.
    pub fn open_existing(folder: &DataFolder) -> Result<Option<Self>, RawError> {
        let path = folder.path().join(FILE);
        if !path.exists() {
            return Ok(None);
        }
        Self::read_only(&path).map(Some)
    }

    fn read_only(path: &Path) -> Result<Self, RawError> {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        Self::ready(Connection::open_with_flags(path, flags)?)
    }

    fn ready(db: Connection) -> Result<Self, RawError> {
        db.busy_timeout(std::time::Duration::from_secs(10))?;
        db.pragma_update(None, "foreign_keys", true)?;
        // Without this, `insert or replace` would get past the triggers.
        db.pragma_update(None, "recursive_triggers", true)?;
        let found = version(&db)?;
        if found > VERSION {
            return Err(RawError::Newer { found });
        }
        Ok(Self { db })
    }

    /// Starts a batch: everything recorded in it is kept, or nothing.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn batch(&mut self) -> Result<Batch<'_>, RawError> {
        Ok(Batch {
            tx: self
                .db
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?,
        })
    }

    /// Records one fetch. Use [`RawStore::batch`] for many.
    ///
    /// # Errors
    ///
    /// As [`Batch::record`].
    pub fn record(&mut self, fetch: Fetch<'_>, content: &Content) -> Result<Recorded, RawError> {
        let batch = self.batch()?;
        let recorded = batch.record(fetch, content)?;
        batch.commit()?;
        Ok(recorded)
    }

    /// The most recently fetched content of one item.
    ///
    /// # Errors
    ///
    /// [`RawError::Damaged`] if the content does not match its checksum.
    pub fn latest(
        &self,
        source: Source,
        kind: &str,
        item: &str,
    ) -> Result<Option<Fetched>, RawError> {
        let row = self
            .db
            .prepare_cached(
                "select f.fetched_at, p.hash, p.format, p.size, p.body
                 from fetch f join payload p using (hash)
                 where f.source = ?1 and f.kind = ?2 and f.item = ?3
                 order by f.fetched_at desc limit 1",
            )?
            .query_row(params![source.name(), kind, item], |row| {
                Ok((row.get::<_, String>(0)?, Stored::from_row(row, 1)?))
            })
            .optional()?;
        let Some((at, stored)) = row else {
            return Ok(None);
        };
        let label = || format!("{} {kind} {item}", source.name());
        Ok(Some(Fetched {
            at: at.parse().map_err(|_| RawError::Time(label()))?,
            content: stored.open().ok_or_else(|| RawError::Damaged(label()))?,
        }))
    }

    /// The most recently fetched content of every item of one kind, by item.
    ///
    /// # Errors
    ///
    /// [`RawError::Damaged`] if a content does not match its checksum.
    pub fn latest_all(
        &self,
        source: Source,
        kind: &str,
    ) -> Result<Vec<(String, Content)>, RawError> {
        let mut query = self.db.prepare_cached(
            "select f.item, p.hash, p.format, p.size, p.body
             from (
                 select item, max(fetched_at) as at from fetch
                 where source = ?1 and kind = ?2 group by item
             ) last
             join fetch f on f.source = ?1 and f.kind = ?2
                 and f.item = last.item and f.fetched_at = last.at
             join payload p using (hash)
             order by f.item",
        )?;
        let mut rows = query.query([source.name(), kind])?;
        let mut found = Vec::new();
        while let Some(row) = rows.next()? {
            let item: String = row.get(0)?;
            let content = Stored::from_row(row, 1)?
                .open()
                .ok_or_else(|| RawError::Damaged(format!("{} {kind} {item}", source.name())))?;
            found.push((item, content));
        }
        Ok(found)
    }

    /// The items of one kind, in order.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn items(&self, source: Source, kind: &str) -> Result<Vec<String>, RawError> {
        let mut query = self.db.prepare_cached(
            "select distinct item from fetch where source = ?1 and kind = ?2 order by item",
        )?;
        let items = query.query_map([source.name(), kind], |row| row.get(0))?;
        Ok(items.collect::<Result<_, _>>()?)
    }

    /// When each item of one kind was last fetched.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn last_fetches(
        &self,
        source: Source,
        kind: &str,
    ) -> Result<BTreeMap<String, Timestamp>, RawError> {
        let mut query = self.db.prepare_cached(
            "select item, max(fetched_at) from fetch
             where source = ?1 and kind = ?2 group by item",
        )?;
        let rows = query.query_map([source.name(), kind], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        rows.map(|row| {
            let (item, at) = row?;
            let at = at
                .parse()
                .map_err(|_| RawError::Time(format!("{} {kind} {item}", source.name())))?;
            Ok((item, at))
        })
        .collect()
    }

    /// Every distinct content ever fetched of one kind, whatever the item,
    /// oldest first by its latest fetch. For lists read page by page, where
    /// things move from one page to the next.
    ///
    /// # Errors
    ///
    /// [`RawError::Damaged`] if a content does not match its checksum.
    pub fn history(&self, source: Source, kind: &str) -> Result<Vec<Content>, RawError> {
        let mut query = self.db.prepare_cached(
            "select p.hash, p.format, p.size, p.body
             from payload p join (
                 select hash, max(fetched_at) as at from fetch
                 where source = ?1 and kind = ?2 group by hash
             ) f using (hash)
             order by f.at",
        )?;
        let mut rows = query.query([source.name(), kind])?;
        let mut contents = Vec::new();
        while let Some(row) = rows.next()? {
            let stored = Stored::from_row(row, 0)?;
            contents.push(
                stored
                    .open()
                    .ok_or_else(|| RawError::Damaged(format!("{} {kind}", source.name())))?,
            );
        }
        Ok(contents)
    }

    /// How much the store holds.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn counts(&self) -> Result<Counts, RawError> {
        let contents = self
            .db
            .query_row("select count(*) from payload", [], |row| row.get(0))?;
        let mut query = self.db.prepare(
            "select source, count(*), max(fetched_at) from fetch group by source order by source",
        )?;
        let sources = query
            .query_map([], |row| {
                Ok(SourceCounts {
                    source: row.get(0)?,
                    fetches: row.get(1)?,
                    latest: row.get(2)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(Counts { contents, sources })
    }

    /// Checks the file, the links between tables and every checksum.
    ///
    /// # Errors
    ///
    /// If the database cannot be read at all. Damage that can be named is
    /// reported in [`Verified::problems`] instead.
    pub fn verify(&self) -> Result<Verified, RawError> {
        let mut problems = Vec::new();
        let mut check = self.db.prepare("pragma integrity_check")?;
        for line in check.query_map([], |row| row.get::<_, String>(0))? {
            let line = line?;
            if line != "ok" {
                problems.push(Problem(format!("the file: {line}")));
            }
        }
        let orphans: u64 = self.db.query_row(
            "select count(*) from fetch where hash not in (select hash from payload)",
            [],
            |row| row.get(0),
        )?;
        if orphans > 0 {
            problems.push(Problem(format!("{orphans} fetches have no content")));
        }
        let mut contents = 0;
        let mut query = self
            .db
            .prepare("select hash, format, size, body from payload")?;
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            contents += 1;
            let stored = Stored::from_row(row, 0)?;
            if stored.open().is_none() {
                problems.push(Problem(format!(
                    "{}: its content does not match its checksum",
                    self.used_by(&stored.hash)?
                )));
            }
        }
        Ok(Verified { contents, problems })
    }

    fn used_by(&self, hash: &[u8]) -> Result<String, RawError> {
        let name = self
            .db
            .query_row(
                "select source || ' ' || kind || ' ' || item from fetch where hash = ?1 limit 1",
                [hash],
                |row| row.get(0),
            )
            .optional()?;
        Ok(name.unwrap_or_else(|| "a content no fetch uses".to_owned()))
    }

    /// Writes a complete copy to `path`, then checks the copy.
    ///
    /// # Errors
    ///
    /// If `path` exists, cannot be written, or the copy has a problem.
    pub fn backup(&self, path: &Path) -> Result<Verified, RawError> {
        if path.exists() {
            return Err(RawError::BackupExists(path.to_path_buf()));
        }
        // Written under another name first: a file with the final name is
        // always complete and checked.
        let partial = path.with_extension("partial");
        if partial.exists() {
            std::fs::remove_file(&partial)?;
        }
        private_file(&partial)?;
        let done = self.copy_and_check(&partial);
        if matches!(&done, Ok(checked) if checked.problems.is_empty()) {
            std::fs::rename(&partial, path)?;
        } else {
            std::fs::remove_file(&partial)?;
        }
        done
    }

    fn copy_and_check(&self, path: &Path) -> Result<Verified, RawError> {
        let name = path
            .to_str()
            .ok_or_else(|| std::io::Error::other("the backup path is not valid text"))?;
        self.db.execute("vacuum into ?1", [name])?;
        std::fs::File::open(path)?.sync_all()?;
        Self::read_only(path)?.verify()
    }
}

/// Fetches recorded together. Dropped without [`Batch::commit`], it leaves
/// the store as it was.
#[derive(Debug)]
pub struct Batch<'a> {
    tx: Transaction<'a>,
}

impl Batch<'_> {
    /// Records a fetch.
    ///
    /// # Errors
    ///
    /// [`RawError::Conflict`] if this fetch is already recorded with another
    /// content. The batch can go on after it.
    pub fn record(&self, fetch: Fetch<'_>, content: &Content) -> Result<Recorded, RawError> {
        let at = stamp(fetch.at).ok_or_else(|| RawError::Time(fetch.label()))?;
        let bytes = content.bytes();
        let hash = Sha256::digest(&bytes);
        let hash = hash.as_slice();
        let known: Option<Vec<u8>> = self
            .tx
            .prepare_cached(
                "select hash from fetch
                 where source = ?1 and kind = ?2 and item = ?3 and fetched_at = ?4",
            )?
            .query_row(
                params![fetch.source.name(), fetch.kind, fetch.item, at],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(known) = known {
            return if known == hash {
                Ok(Recorded::Already)
            } else {
                Err(RawError::Conflict(fetch.label()))
            };
        }
        let have: bool = self
            .tx
            .prepare_cached("select exists (select 1 from payload where hash = ?1)")?
            .query_row([hash], |row| row.get(0))?;
        if !have {
            let body = zstd::bulk::compress(&bytes, ZSTD_LEVEL)?;
            self.tx
                .prepare_cached(
                    "insert into payload (hash, format, size, body) values (?1, ?2, ?3, ?4)",
                )?
                .execute(params![hash, content.format(), bytes.len(), body])?;
        }
        self.tx
            .prepare_cached(
                "insert into fetch (source, kind, item, fetched_at, hash)
                 values (?1, ?2, ?3, ?4, ?5)",
            )?
            .execute(params![
                fetch.source.name(),
                fetch.kind,
                fetch.item,
                at,
                hash
            ])?;
        Ok(if have {
            Recorded::Repeat
        } else {
            Recorded::New
        })
    }

    /// Keeps everything recorded in this batch.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn commit(self) -> Result<(), RawError> {
        Ok(self.tx.commit()?)
    }
}

/// A `payload` row as it is on disk.
struct Stored {
    hash: Vec<u8>,
    format: String,
    size: usize,
    body: Vec<u8>,
}

impl Stored {
    fn from_row(row: &rusqlite::Row<'_>, first: usize) -> rusqlite::Result<Self> {
        Ok(Self {
            hash: row.get(first)?,
            format: row.get(first + 1)?,
            size: row.get(first + 2)?,
            body: row.get(first + 3)?,
        })
    }

    /// The content, or `None` if it is damaged in any way.
    fn open(&self) -> Option<Content> {
        // The size comes from the same damaged file, so it cannot be trusted
        // to allocate by: decompression stops there but grows as it goes.
        let mut bytes = Vec::new();
        let limit = u64::try_from(self.size).ok()?.checked_add(1)?;
        let mut body = std::io::Read::take(zstd::Decoder::new(&*self.body).ok()?, limit);
        std::io::Read::read_to_end(&mut body, &mut bytes).ok()?;
        if bytes.len() != self.size || Sha256::digest(&bytes).as_slice() != self.hash {
            return None;
        }
        match self.format.as_str() {
            "json" => serde_json::from_slice(&bytes).ok().map(Content::Json),
            "fit" => Some(Content::Fit(bytes)),
            _ => None,
        }
    }
}

fn version(db: &Connection) -> Result<i64, RawError> {
    Ok(db.pragma_query_value(None, "user_version", |row| row.get(0))?)
}

/// UTC to the millisecond, always 24 characters, so that text order is time
/// order.
fn stamp(at: Timestamp) -> Option<String> {
    let text = at.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string();
    (text.len() == 24).then_some(text)
}

/// Makes an empty file only the user can read, unless it exists. `SQLite`
/// gives its own side files the same permissions.
pub(crate) fn private_file(path: &Path) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.append(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options.open(path).map(drop)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    struct Home {
        tmp: tempfile::TempDir,
        folder: DataFolder,
    }

    fn home() -> Home {
        let tmp = tempfile::tempdir().unwrap();
        let folder = DataFolder::at(tmp.path().join("data")).unwrap();
        Home { tmp, folder }
    }

    fn sleep(at: &str) -> Fetch<'static> {
        Fetch {
            source: Source::Garmin,
            kind: "sleep",
            item: "2030-01-02",
            at: at.parse().unwrap(),
        }
    }

    const MORNING: &str = "2030-01-02T07:00:00Z";
    const NOON: &str = "2030-01-02T12:00:00Z";

    #[test]
    fn last_fetches_and_history_cover_every_fetch() {
        let home = home();
        let mut raw = RawStore::open(&home.folder).unwrap();
        let (old, new) = (Content::Json(json!([1])), Content::Json(json!([2])));
        raw.record(sleep(MORNING), &old).unwrap();
        raw.record(sleep(NOON), &new).unwrap();
        let last = raw.last_fetches(Source::Garmin, "sleep").unwrap();
        assert_eq!(last["2030-01-02"], NOON.parse::<Timestamp>().unwrap());
        assert!(
            raw.last_fetches(Source::Peloton, "sleep")
                .unwrap()
                .is_empty()
        );
        assert_eq!(raw.history(Source::Garmin, "sleep").unwrap(), [old, new]);
    }

    #[test]
    fn a_repeat_adds_a_fetch_and_no_content() {
        let home = home();
        let mut raw = RawStore::open(&home.folder).unwrap();
        let content = Content::Json(json!({"score": 80}));
        assert_eq!(raw.record(sleep(MORNING), &content).unwrap(), Recorded::New);
        assert_eq!(raw.record(sleep(NOON), &content).unwrap(), Recorded::Repeat);
        assert_eq!(
            raw.record(sleep(NOON), &content).unwrap(),
            Recorded::Already
        );
        let counts = raw.counts().unwrap();
        assert_eq!(counts.contents, 1);
        assert_eq!(counts.sources[0].fetches, 2);
        assert_eq!(counts.sources[0].latest, "2030-01-02T12:00:00.000Z");
    }

    #[test]
    fn the_latest_fetch_wins_whatever_the_order_of_arrival() {
        let home = home();
        let mut raw = RawStore::open(&home.folder).unwrap();
        let (old, new) = (Content::Json(json!(1)), Content::Json(json!(2)));
        raw.record(sleep(NOON), &new).unwrap();
        raw.record(sleep(MORNING), &old).unwrap();
        let latest = raw.latest(Source::Garmin, "sleep", "2030-01-02").unwrap();
        assert_eq!(latest.unwrap().content, new);
    }

    #[test]
    fn the_same_fetch_with_another_content_is_refused() {
        let home = home();
        let mut raw = RawStore::open(&home.folder).unwrap();
        raw.record(sleep(NOON), &Content::Json(json!(1))).unwrap();
        let err = raw.record(sleep(NOON), &Content::Json(json!(2)));
        assert!(matches!(err, Err(RawError::Conflict(_))));
        assert_eq!(raw.counts().unwrap().contents, 1);
    }

    #[test]
    fn field_order_does_not_matter_but_values_do() {
        let text = |json: &str| Content::Json(serde_json::from_str(json).unwrap()).bytes();
        assert_eq!(
            text(r#"{"b":[{"d":1,"c":2}],"a":null}"#),
            text(r#"{ "a": null, "b": [ {"c":2, "d":1} ] }"#)
        );
        assert_eq!(
            text(r#"{"b":1.50,"a":"é\n"}"#),
            r#"{"a":"é\n","b":1.5}"#.as_bytes()
        );
        assert_ne!(text("[1,2]"), text("[2,1]"));
        assert_ne!(text("{}"), text(r#"{"a":null}"#));
    }

    #[test]
    fn decimals_come_back_exactly() {
        let home = home();
        let mut raw = RawStore::open(&home.folder).unwrap();
        // Numbers that a fast, approximate reader gets wrong by one digit.
        let text = "[122.416294033786585,0.1,5e-324,1.7976931348623157e308,9007199254740993]";
        let value: Value = serde_json::from_str(text).unwrap();
        raw.record(sleep(NOON), &Content::Json(value)).unwrap();
        let back = raw.latest(Source::Garmin, "sleep", "2030-01-02").unwrap();
        let Content::Json(Value::Array(back)) = back.unwrap().content else {
            panic!("not an array");
        };
        assert_eq!(
            back[0].as_f64(),
            Some("122.416294033786585".parse().unwrap())
        );
        assert_eq!(back[2].as_f64(), Some(5e-324));
        assert_eq!(back[4].as_u64(), Some(9_007_199_254_740_993));
    }

    #[test]
    fn a_fit_file_and_an_empty_answer_are_kept_as_they_are() {
        let home = home();
        let mut raw = RawStore::open(&home.folder).unwrap();
        let fit = Content::Fit(vec![14, 0, 255, 0]);
        let file = Fetch {
            kind: "activity_fit",
            item: "1",
            ..sleep(NOON)
        };
        raw.record(file, &fit).unwrap();
        raw.record(sleep(NOON), &Content::Json(Value::Null))
            .unwrap();
        let get = |kind, item| raw.latest(Source::Garmin, kind, item).unwrap();
        assert_eq!(get("activity_fit", "1").unwrap().content, fit);
        assert_eq!(
            get("sleep", "2030-01-02").unwrap().content,
            Content::Json(Value::Null)
        );
        assert!(get("sleep", "2030-01-03").is_none());
    }

    #[test]
    fn nothing_can_be_changed_or_removed() {
        let home = home();
        let mut raw = RawStore::open(&home.folder).unwrap();
        raw.record(sleep(NOON), &Content::Json(json!(1))).unwrap();
        for sql in [
            "update payload set size = 0",
            "delete from payload",
            "update fetch set item = 'x'",
            "delete from fetch",
            "insert or replace into fetch select * from fetch",
        ] {
            let err = raw.db.execute(sql, []).unwrap_err().to_string();
            assert!(err.contains("append-only"), "{sql}: {err}");
        }
    }

    #[test]
    fn a_dropped_batch_leaves_nothing() {
        let home = home();
        let mut raw = RawStore::open(&home.folder).unwrap();
        let batch = raw.batch().unwrap();
        batch.record(sleep(NOON), &Content::Json(json!(1))).unwrap();
        drop(batch);
        assert_eq!(raw.counts().unwrap().contents, 0);
    }

    #[test]
    fn damage_is_named_and_never_returned() {
        let home = home();
        let mut raw = RawStore::open(&home.folder).unwrap();
        raw.record(sleep(NOON), &Content::Json(json!({"score": 80})))
            .unwrap();
        assert_eq!(raw.verify().unwrap().problems, []);
        let other = zstd::bulk::compress(br#"{"score":99}"#, 9).unwrap();
        raw.db
            .execute_batch("drop trigger payload_no_update")
            .unwrap();
        raw.db
            .execute("update payload set body = ?1", [other])
            .unwrap();
        let verified = raw.verify().unwrap();
        assert_eq!(verified.contents, 1);
        assert_eq!(verified.problems.len(), 1);
        assert!(verified.problems[0].0.contains("sleep 2030-01-02"));
        assert!(matches!(
            raw.latest(Source::Garmin, "sleep", "2030-01-02"),
            Err(RawError::Damaged(_))
        ));
        let backup = home.tmp.path().join("copy.db");
        assert_eq!(raw.backup(&backup).unwrap().problems.len(), 1);
        assert!(!backup.exists());
    }

    #[test]
    fn a_backup_is_complete_and_never_replaces_a_file() {
        let home = home();
        let mut raw = RawStore::open(&home.folder).unwrap();
        raw.record(sleep(NOON), &Content::Json(json!(1))).unwrap();
        let path = home.tmp.path().join("copy.db");
        raw.backup(&path).unwrap();
        let copy = RawStore::read_only(&path).unwrap();
        assert_eq!(copy.counts().unwrap(), raw.counts().unwrap());
        assert!(matches!(raw.backup(&path), Err(RawError::BackupExists(_))));
        assert!(!path.with_extension("partial").exists());
    }

    #[test]
    fn a_newer_store_is_refused() {
        let home = home();
        let raw = RawStore::open(&home.folder).unwrap();
        raw.db.pragma_update(None, "user_version", 2).unwrap();
        drop(raw);
        assert!(matches!(
            RawStore::open(&home.folder),
            Err(RawError::Newer { found: 2 })
        ));
    }

    #[test]
    fn looking_for_a_store_does_not_create_one() {
        let home = home();
        assert!(RawStore::open_existing(&home.folder).unwrap().is_none());
        assert!(!home.folder.exists());
    }

    #[cfg(unix)]
    #[test]
    fn only_the_user_can_read_the_files() {
        use std::os::unix::fs::PermissionsExt as _;
        let home = home();
        let mut raw = RawStore::open(&home.folder).unwrap();
        raw.record(sleep(NOON), &Content::Json(json!(1))).unwrap();
        raw.backup(&home.folder.path().join("copy.db")).unwrap();
        for entry in std::fs::read_dir(home.folder.path()).unwrap() {
            let entry = entry.unwrap();
            let mode = entry.metadata().unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "{:?}", entry.file_name());
        }
    }
}
