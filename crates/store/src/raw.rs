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
/// Version 1 had no entered data and no record of what was forgotten.
const VERSION: i64 = 2;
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
    source     text not null check (source in ('garmin', 'peloton', 'entered')),
    kind       text not null check (kind <> ''),
    item       text not null check (item <> ''),
    fetched_at text not null check (length(fetched_at) = 24),
    hash       blob not null references payload (hash),
    unique (source, kind, item, fetched_at)
) strict;
";

/// The index and guards on `fetch`, made again when version 1 is upgraded.
const FETCH_GUARDS: &str = "
create index fetch_hash on fetch (hash);

create trigger fetch_no_update before update on fetch
    begin select raise(abort, 'the raw store is append-only'); end;
create trigger fetch_no_delete before delete on fetch
    begin select raise(abort, 'the raw store is append-only'); end;
";

/// Guards on `payload`; version 1 already has them.
const PAYLOAD_GUARDS: &str = "
create trigger payload_no_update before update on payload
    begin select raise(abort, 'the raw store is append-only'); end;
create trigger payload_no_delete before delete on payload
    begin select raise(abort, 'the raw store is append-only'); end;
";

/// What was deleted on purpose (ADR-0007 §5): never the content itself.
const FORGOTTEN: &str = "
create table forgotten (
    id           integer primary key,
    source       text not null,
    kind         text not null,
    item         text not null,
    hash         blob check (hash is null or length(hash) = 32),
    forgotten_at text not null check (length(forgotten_at) = 24),
    reason       text not null check (reason <> '')
) strict;
create index forgotten_item on forgotten (source, kind, item);

create trigger forgotten_no_update before update on forgotten
    begin select raise(abort, 'the record of what was forgotten is append-only'); end;
create trigger forgotten_no_delete before delete on forgotten
    begin select raise(abort, 'the record of what was forgotten is append-only'); end;
";

/// Version 1's `fetch` refuses the source `entered`, and a check can't be
/// changed in place: the table is copied into one that allows it.
const FETCH_V1_TO_V2: &str = "
create table fetch_v2 (
    id         integer primary key,
    source     text not null check (source in ('garmin', 'peloton', 'entered')),
    kind       text not null check (kind <> ''),
    item       text not null check (item <> ''),
    fetched_at text not null check (length(fetched_at) = 24),
    hash       blob not null references payload (hash),
    unique (source, kind, item, fetched_at)
) strict;
insert into fetch_v2 (id, source, kind, item, fetched_at, hash)
    select id, source, kind, item, fetched_at, hash from fetch order by id;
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
    /// Version 1 of the store cannot hold entered data.
    #[error("the raw store has version {found} and needs an upgrade first: run `fitcoach upgrade`")]
    NeedsUpgrade {
        /// The file's version.
        found: i64,
    },
    /// Copying `fetch` during an upgrade lost or added rows.
    #[error("the upgrade was stopped: {before} fetches before, {after} after")]
    UpgradeMismatch {
        /// Rows before.
        before: u64,
        /// Rows after.
        after: u64,
    },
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
    /// What a person entered through fitcoach (ADR-0004).
    Entered,
}

impl Source {
    /// Every source there is.
    pub const ALL: [Self; 3] = [Self::Garmin, Self::Peloton, Self::Entered];

    /// The sources a sync reads from.
    pub const SYNCED: [Self; 2] = [Self::Garmin, Self::Peloton];

    /// The name used in the store.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Garmin => "garmin",
            Self::Peloton => "peloton",
            Self::Entered => "entered",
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
    /// The item was deleted on purpose, so it is not kept again
    /// (ADR-0007 §5).
    Forgotten,
}

/// What to delete on purpose: everything from one source, or one kind,
/// or one item.
#[derive(Debug, Clone, Copy)]
pub struct Forget<'a> {
    /// The source.
    pub source: Source,
    /// Only this kind.
    pub kind: Option<&'a str>,
    /// Only this item; needs a kind.
    pub item: Option<&'a str>,
}

/// What [`RawStore::forget`] removes or removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Forgot {
    /// Fetches.
    pub fetches: u64,
    /// Distinct items, as `(kind, item)`.
    pub items: Vec<(String, String)>,
    /// Contents no other fetch used.
    pub contents: u64,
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

/// What [`RawStore::upgrade`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Upgraded {
    /// The version before.
    pub from: i64,
    /// The version now.
    pub to: i64,
    /// Fetches carried over, all of them.
    pub fetches: u64,
}

/// The store of original data in a data folder.
#[derive(Debug)]
pub struct RawStore {
    db: Connection,
    version: i64,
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
            tx.execute_batch(FETCH_GUARDS)?;
            tx.execute_batch(PAYLOAD_GUARDS)?;
            tx.execute_batch(FORGOTTEN)?;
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
        Ok(Self { db, version: found })
    }

    /// The file's version. Version 1 works for Garmin and Peloton data, but
    /// needs [`RawStore::upgrade`] before anything entered can be kept.
    #[must_use]
    pub const fn version(&self) -> i64 {
        self.version
    }

    /// Brings a version 1 store to this version, in one transaction: `fetch`
    /// is copied into a table that also allows entered data, and the record
    /// of what was forgotten is added. Nothing is changed if any count
    /// differs. Take a backup first.
    ///
    /// # Errors
    ///
    /// If the database refuses, or the copy does not match.
    pub fn upgrade(&mut self) -> Result<Upgraded, RawError> {
        let from = self.version;
        let count = |db: &Connection, table: &str| -> Result<u64, RawError> {
            Ok(
                db.query_row(&format!("select count(*) from {table}"), [], |row| {
                    row.get(0)
                })?,
            )
        };
        if from == VERSION {
            let fetches = count(&self.db, "fetch")?;
            return Ok(Upgraded {
                from,
                to: VERSION,
                fetches,
            });
        }
        let tx = self
            .db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let before = count(&tx, "fetch")?;
        tx.execute_batch(FETCH_V1_TO_V2)?;
        let copied = count(&tx, "fetch_v2")?;
        let same: bool = tx.query_row(
            "select not exists (
                 select id, source, kind, item, fetched_at, hash from fetch
                 except
                 select id, source, kind, item, fetched_at, hash from fetch_v2
             )",
            [],
            |row| row.get(0),
        )?;
        if copied != before || !same {
            return Err(RawError::UpgradeMismatch {
                before,
                after: copied,
            });
        }
        // Dropping a table fires no delete triggers; they go with it.
        tx.execute_batch(
            "drop table fetch;
             alter table fetch_v2 rename to fetch;",
        )?;
        tx.execute_batch(FETCH_GUARDS)?;
        tx.execute_batch(FORGOTTEN)?;
        let after = count(&tx, "fetch")?;
        if after != before || tx.prepare("pragma foreign_key_check")?.exists([])? {
            return Err(RawError::UpgradeMismatch { before, after });
        }
        tx.pragma_update(None, "user_version", VERSION)?;
        tx.commit()?;
        self.version = VERSION;
        Ok(Upgraded {
            from,
            to: VERSION,
            fetches: after,
        })
    }

    /// What [`RawStore::forget`] would remove. Changes nothing.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn to_forget(&self, what: Forget<'_>) -> Result<Forgot, RawError> {
        forgettable(&self.db, what)
    }

    /// Deletes on purpose, in one transaction: the matching fetches, the
    /// contents nothing else uses, and a note in `forgotten` of what went,
    /// never the content (ADR-0007 §5). The append-only guards are lifted
    /// only inside it.
    ///
    /// # Errors
    ///
    /// [`RawError::NeedsUpgrade`] for a version 1 store, or if the database
    /// refuses. Nothing changes then.
    pub fn forget(
        &mut self,
        what: Forget<'_>,
        at: Timestamp,
        reason: &str,
    ) -> Result<Forgot, RawError> {
        if self.version < 2 {
            return Err(RawError::NeedsUpgrade {
                found: self.version,
            });
        }
        let at = stamp(at).ok_or_else(|| RawError::Time("forgetting".to_owned()))?;
        // Overwritten, not only marked as free (ADR-0010 §8).
        self.db.pragma_update(None, "secure_delete", true)?;
        let tx = self
            .db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let forgot = forgettable(&tx, what)?;
        let filter = "source = ?1 and (?2 is null or kind = ?2) and (?3 is null or item = ?3)";
        let args = params![what.source.name(), what.kind, what.item];
        tx.execute(
            &format!(
                "insert into forgotten (source, kind, item, hash, forgotten_at, reason)
                 select distinct source, kind, item, hash, ?4, ?5 from fetch where {filter}"
            ),
            params![what.source.name(), what.kind, what.item, at, reason],
        )?;
        tx.execute_batch(
            "create temp table gone as select distinct hash from fetch where 0;
             drop trigger fetch_no_delete;
             drop trigger payload_no_delete;",
        )?;
        tx.execute(
            &format!("insert into temp.gone select distinct hash from fetch where {filter}"),
            args,
        )?;
        tx.execute(&format!("delete from fetch where {filter}"), args)?;
        tx.execute_batch(
            "delete from payload where hash in (select hash from temp.gone)
                 and hash not in (select hash from fetch);
             drop table temp.gone;
             create trigger fetch_no_delete before delete on fetch
                 begin select raise(abort, 'the raw store is append-only'); end;
             create trigger payload_no_delete before delete on payload
                 begin select raise(abort, 'the raw store is append-only'); end;",
        )?;
        tx.commit()?;
        Ok(forgot)
    }

    /// Empties the write-ahead file, where deleted content could still be.
    /// Whether it worked: another program reading the store prevents it.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn scrub(&self) -> Result<bool, RawError> {
        Ok(scrub(&self.db)?)
    }

    /// Starts a batch: everything recorded in it is kept, or nothing.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn batch(&mut self) -> Result<Batch<'_>, RawError> {
        Ok(Batch {
            version: self.version,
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

    /// Every distinct content of every item of one kind, with when that
    /// item first had it, oldest first.
    ///
    /// # Errors
    ///
    /// [`RawError::Damaged`] if a content does not match its checksum.
    pub fn first_fetches(
        &self,
        source: Source,
        kind: &str,
    ) -> Result<Vec<(String, Fetched)>, RawError> {
        let mut query = self.db.prepare_cached(
            "select f.item, f.at, p.hash, p.format, p.size, p.body
             from (
                 select item, hash, min(fetched_at) as at from fetch
                 where source = ?1 and kind = ?2 group by item, hash
             ) f join payload p using (hash)
             order by f.at, f.item",
        )?;
        let mut rows = query.query([source.name(), kind])?;
        let mut found = Vec::new();
        while let Some(row) = rows.next()? {
            let item: String = row.get(0)?;
            let at: String = row.get(1)?;
            let label = || format!("{} {kind} {item}", source.name());
            let fetched = Fetched {
                at: at.parse().map_err(|_| RawError::Time(label()))?,
                content: Stored::from_row(row, 2)?
                    .open()
                    .ok_or_else(|| RawError::Damaged(label()))?,
            };
            found.push((item, fetched));
        }
        Ok(found)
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
    version: i64,
}

impl Batch<'_> {
    /// Records a fetch.
    ///
    /// # Errors
    ///
    /// [`RawError::Conflict`] if this fetch is already recorded with another
    /// content. The batch can go on after it. [`RawError::NeedsUpgrade`] for
    /// entered data in a version 1 store.
    pub fn record(&self, fetch: Fetch<'_>, content: &Content) -> Result<Recorded, RawError> {
        if fetch.source == Source::Entered && self.version < 2 {
            return Err(RawError::NeedsUpgrade {
                found: self.version,
            });
        }
        let at = stamp(fetch.at).ok_or_else(|| RawError::Time(fetch.label()))?;
        if self.version >= 2 {
            let forgotten: bool = self
                .tx
                .prepare_cached(
                    "select exists (select 1 from forgotten
                     where source = ?1 and kind = ?2 and item = ?3)",
                )?
                .query_row(
                    params![fetch.source.name(), fetch.kind, fetch.item],
                    |row| row.get(0),
                )?;
            if forgotten {
                return Ok(Recorded::Forgotten);
            }
        }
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

/// What a [`Forget`] matches.
fn forgettable(db: &Connection, what: Forget<'_>) -> Result<Forgot, RawError> {
    let filter = "source = ?1 and (?2 is null or kind = ?2) and (?3 is null or item = ?3)";
    let args = params![what.source.name(), what.kind, what.item];
    let fetches = db.query_row(
        &format!("select count(*) from fetch where {filter}"),
        args,
        |row| row.get(0),
    )?;
    let mut query = db.prepare(&format!(
        "select distinct kind, item from fetch where {filter} order by kind, item"
    ))?;
    let items = query
        .query_map(args, |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let contents = db.query_row(
        &format!(
            "select count(distinct hash) from fetch f where {filter}
             and not exists (select 1 from fetch o where o.hash = f.hash
                 and not (o.source = ?1 and (?2 is null or o.kind = ?2)
                          and (?3 is null or o.item = ?3)))"
        ),
        args,
        |row| row.get(0),
    )?;
    Ok(Forgot {
        fetches,
        items,
        contents,
    })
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

/// Moves the write-ahead file into the database and empties it.
pub(crate) fn scrub(db: &Connection) -> rusqlite::Result<bool> {
    db.query_row("pragma wal_checkpoint(truncate)", [], |row| {
        Ok(row.get::<_, i64>(0)? == 0)
    })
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
        raw.db.pragma_update(None, "user_version", 3).unwrap();
        drop(raw);
        assert!(matches!(
            RawStore::open(&home.folder),
            Err(RawError::Newer { found: 3 })
        ));
    }

    /// Version 1's tables, exactly as that version made them.
    const V1: &str = "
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
        pragma user_version = 1;
    ";

    fn entered(at: &str) -> Fetch<'static> {
        Fetch {
            source: Source::Entered,
            kind: "strength_log",
            item: "log-1",
            at: at.parse().unwrap(),
        }
    }

    /// A version 1 store with two fetches of one content and a FIT file.
    fn version_1(home: &Home) -> RawStore {
        home.folder.create().unwrap();
        let db = Connection::open(home.folder.path().join(FILE)).unwrap();
        db.execute_batch(V1).unwrap();
        drop(db);
        let mut raw = RawStore::open(&home.folder).unwrap();
        assert_eq!(raw.version(), 1);
        raw.record(sleep(MORNING), &Content::Json(json!({"score": 80})))
            .unwrap();
        raw.record(sleep(NOON), &Content::Json(json!({"score": 80})))
            .unwrap();
        let file = Fetch {
            kind: "activity_fit",
            item: "1",
            ..sleep(NOON)
        };
        raw.record(file, &Content::Fit(vec![14, 0, 255, 0]))
            .unwrap();
        raw
    }

    #[test]
    fn a_new_store_takes_entered_data_at_once() {
        let home = home();
        let mut raw = RawStore::open(&home.folder).unwrap();
        assert_eq!(raw.version(), VERSION);
        let recorded = raw.record(entered(NOON), &Content::Json(json!({"format": 1})));
        assert_eq!(recorded.unwrap(), Recorded::New);
        assert_eq!(raw.counts().unwrap().sources[0].source, "entered");
    }

    #[test]
    fn version_1_keeps_working_but_refuses_entered_data() {
        let home = home();
        let mut raw = version_1(&home);
        let refused = raw.record(entered(NOON), &Content::Json(json!({"format": 1})));
        assert!(matches!(refused, Err(RawError::NeedsUpgrade { found: 1 })));
        let later = sleep("2030-01-03T07:00:00Z");
        assert_eq!(
            raw.record(later, &Content::Json(json!({"score": 70})))
                .unwrap(),
            Recorded::New
        );
    }

    #[test]
    fn an_upgrade_keeps_every_fetch_and_every_guard() {
        let home = home();
        let mut raw = version_1(&home);
        let before = raw.counts().unwrap();
        let upgraded = raw.upgrade().unwrap();
        assert_eq!(
            upgraded,
            Upgraded {
                from: 1,
                to: 2,
                fetches: 3
            }
        );
        assert_eq!(raw.counts().unwrap(), before);
        assert_eq!(raw.verify().unwrap().problems, []);
        assert_eq!(
            raw.latest(Source::Garmin, "sleep", "2030-01-02")
                .unwrap()
                .unwrap()
                .at,
            NOON.parse::<Timestamp>().unwrap()
        );
        raw.db
            .execute(
                "insert into forgotten (source, kind, item, forgotten_at, reason)
                 values ('garmin', 'sleep', 'x', '2030-01-02T12:00:00.000Z', 'test')",
                [],
            )
            .unwrap();
        for sql in [
            "update fetch set item = 'x'",
            "delete from fetch",
            "insert or replace into fetch select * from fetch",
            "delete from payload",
            "delete from forgotten",
        ] {
            let err = raw.db.execute(sql, []).unwrap_err().to_string();
            assert!(err.contains("append-only"), "{sql}: {err}");
        }
        raw.record(entered(NOON), &Content::Json(json!({"format": 1})))
            .unwrap();
        drop(raw);
        let again = RawStore::open(&home.folder).unwrap();
        assert_eq!(again.version(), 2);
        let index: bool = again
            .db
            .query_row(
                "select exists (select 1 from sqlite_master where name = 'fetch_hash')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(index);
    }

    #[test]
    fn upgrading_again_changes_nothing() {
        let home = home();
        let mut raw = version_1(&home);
        raw.upgrade().unwrap();
        let second = raw.upgrade().unwrap();
        assert_eq!((second.from, second.to, second.fetches), (2, 2, 3));
    }

    #[test]
    fn a_backup_of_version_1_can_be_upgraded_on_its_own() {
        let home = home();
        let raw = version_1(&home);
        let path = home.tmp.path().join("copy.db");
        raw.backup(&path).unwrap();
        let copy = RawStore::read_only(&path).unwrap();
        assert_eq!(copy.version(), 1);
        assert_eq!(copy.counts().unwrap(), raw.counts().unwrap());
    }

    #[test]
    fn forgetting_removes_only_what_was_asked_and_keeps_a_note() {
        let home = home();
        let mut raw = RawStore::open(&home.folder).unwrap();
        let shared = Content::Json(json!({"same": true}));
        raw.record(entered(MORNING), &Content::Json(json!({"v": 1})))
            .unwrap();
        raw.record(entered(NOON), &shared).unwrap();
        // Another item with the same content: that content must stay.
        let other = Fetch {
            item: "log-2",
            ..entered(NOON)
        };
        raw.record(other, &shared).unwrap();
        raw.record(sleep(NOON), &Content::Json(json!({"score": 80})))
            .unwrap();
        let what = Forget {
            source: Source::Entered,
            kind: Some("strength_log"),
            item: Some("log-1"),
        };
        let preview = raw.to_forget(what).unwrap();
        assert_eq!(
            preview,
            Forgot {
                fetches: 2,
                items: vec![("strength_log".to_owned(), "log-1".to_owned())],
                contents: 1,
            }
        );
        assert_eq!(raw.counts().unwrap().contents, 3);
        let at = "2030-01-03T00:00:00Z".parse().unwrap();
        assert_eq!(raw.forget(what, at, "entered by mistake").unwrap(), preview);
        assert!(
            raw.latest(Source::Entered, "strength_log", "log-1")
                .unwrap()
                .is_none()
        );
        assert!(
            raw.latest(Source::Entered, "strength_log", "log-2")
                .unwrap()
                .is_some()
        );
        assert_eq!(raw.counts().unwrap().contents, 2);
        assert_eq!(raw.verify().unwrap().problems, []);
        let notes: u64 = raw
            .db
            .query_row(
                "select count(*) from forgotten where reason = 'entered by mistake'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(notes, 2);
        // The guards are back.
        let err = raw
            .db
            .execute("delete from fetch", [])
            .unwrap_err()
            .to_string();
        assert!(err.contains("append-only"), "{err}");
        // Sent again, it is not kept.
        assert_eq!(
            raw.record(entered("2030-01-04T00:00:00Z"), &shared)
                .unwrap(),
            Recorded::Forgotten
        );
    }

    #[test]
    fn a_whole_source_can_be_forgotten_and_version_1_cannot() {
        let home = home();
        let mut raw = version_1(&home);
        let what = Forget {
            source: Source::Garmin,
            kind: None,
            item: None,
        };
        let at = "2030-01-03T00:00:00Z".parse().unwrap();
        assert!(matches!(
            raw.forget(what, at, "test"),
            Err(RawError::NeedsUpgrade { found: 1 })
        ));
        raw.upgrade().unwrap();
        let forgot = raw.forget(what, at, "leaving Garmin").unwrap();
        assert_eq!((forgot.fetches, forgot.contents), (3, 2));
        assert_eq!(raw.counts().unwrap().contents, 0);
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
