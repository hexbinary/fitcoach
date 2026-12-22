//! What the phone keeps, in one SQLite file: the session being logged, the
//! last answer from the server, and the queue of what is not sent yet.
//! Nothing else: the records stay on the computer (ADR-0006 §2).

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension as _, params};
use serde_json::Value;

use crate::session::{Attached, Session};

const SCHEMA: &str = "
create table if not exists draft (
    one     integer primary key check (one = 1),
    session text    not null
) strict;
create table if not exists today (
    one        integer primary key check (one = 1),
    body       text    not null,
    fetched_ms integer not null
) strict;
create table if not exists outbox (
    seq        integer primary key autoincrement,
    item       text    not null,
    what       text    not null check (what in ('log', 'plan', 'media')),
    body       text,
    file       text,
    state      text    not null default 'waiting' check (state in ('waiting', 'refused')),
    message    text,
    problems   text,
    attempts   integer not null default 0,
    last_error text
) strict;
";

/// Something that went wrong with the phone's own file.
#[derive(Debug)]
pub(crate) struct StoreError(pub(crate) String);

impl From<rusqlite::Error> for StoreError {
    fn from(err: rusqlite::Error) -> Self {
        Self(err.to_string())
    }
}

impl From<std::io::Error> for StoreError {
    fn from(err: std::io::Error) -> Self {
        Self(err.to_string())
    }
}

/// One waiting or refused item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Waiting {
    pub(crate) seq: i64,
    pub(crate) item: String,
    pub(crate) what: String,
    pub(crate) body: Option<String>,
    pub(crate) file: Option<String>,
    pub(crate) refused: bool,
    pub(crate) message: Option<String>,
    pub(crate) problems: Vec<String>,
    pub(crate) attempts: u32,
    pub(crate) last_error: Option<String>,
}

/// The phone's file, and the folder its files wait in.
#[derive(Debug)]
pub(crate) struct Store {
    db: Connection,
    files: PathBuf,
}

impl Store {
    pub(crate) fn open(dir: &Path) -> Result<Self, StoreError> {
        let files = dir.join("files");
        std::fs::create_dir_all(&files)?;
        let db = Connection::open(dir.join("fitcoach.db"))?;
        db.execute_batch("pragma journal_mode = wal; pragma synchronous = full;")?;
        db.execute_batch(SCHEMA)?;
        Ok(Self { db, files })
    }

    pub(crate) fn draft(&self) -> Result<Option<Session>, StoreError> {
        let text: Option<String> = self
            .db
            .query_row("select session from draft where one = 1", [], |row| {
                row.get(0)
            })
            .optional()?;
        // A draft this version can't read is kept, not lost: it is only
        // replaced when a new session starts.
        Ok(text.and_then(|t| serde_json::from_str(&t).ok()))
    }

    pub(crate) fn save_draft(&self, session: &Session) -> Result<(), StoreError> {
        let text = serde_json::to_string(session).map_err(|err| StoreError(err.to_string()))?;
        self.db.execute(
            "insert into draft (one, session) values (1, ?1)
             on conflict (one) do update set session = excluded.session",
            [text],
        )?;
        Ok(())
    }

    pub(crate) fn clear_draft(&self) -> Result<(), StoreError> {
        self.db.execute("delete from draft", [])?;
        Ok(())
    }

    pub(crate) fn today(&self) -> Result<Option<(Value, i64)>, StoreError> {
        let row: Option<(String, i64)> = self
            .db
            .query_row(
                "select body, fetched_ms from today where one = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        Ok(row.and_then(|(body, at)| serde_json::from_str(&body).ok().map(|v| (v, at))))
    }

    pub(crate) fn save_today(&self, body: &Value, fetched_ms: i64) -> Result<(), StoreError> {
        self.db.execute(
            "insert into today (one, body, fetched_ms) values (1, ?1, ?2)
             on conflict (one) do update set body = excluded.body, fetched_ms = excluded.fetched_ms",
            params![body.to_string(), fetched_ms],
        )?;
        Ok(())
    }

    /// Copies a file into the phone's own folder, named by its checksum.
    pub(crate) fn keep_file(&self, from: &Path, file: &Attached) -> Result<(), StoreError> {
        let to = self.file_path(file);
        if !to.exists() {
            let partial = to.with_extension("partial");
            std::fs::copy(from, &partial)?;
            std::fs::rename(&partial, &to)?;
        }
        Ok(())
    }

    pub(crate) fn file_path(&self, file: &Attached) -> PathBuf {
        self.files.join(format!("{}.{}", file.hash, file.ext))
    }

    /// Queues a finished session's files and then its log, in one go, and
    /// clears the draft.
    pub(crate) fn finish(
        &mut self,
        files: &[Attached],
        log_id: &str,
        body: &Value,
    ) -> Result<(), StoreError> {
        let tx = self.db.transaction()?;
        for file in files {
            let name = format!("{}.{}", file.hash, file.ext);
            let queued: bool = tx.query_row(
                "select exists (select 1 from outbox where what = 'media' and item = ?1)",
                [&name],
                |row| row.get(0),
            )?;
            if !queued {
                tx.execute(
                    "insert into outbox (item, what, file) values (?1, 'media', ?1)",
                    [&name],
                )?;
            }
        }
        tx.execute(
            "insert into outbox (item, what, body) values (?1, 'log', ?2)",
            params![log_id, body.to_string()],
        )?;
        tx.execute("delete from draft", [])?;
        tx.commit()?;
        Ok(())
    }

    /// Everything waiting or refused, oldest first.
    pub(crate) fn outbox(&self) -> Result<Vec<Waiting>, StoreError> {
        let mut query = self.db.prepare_cached(
            "select seq, item, what, body, file, state, message, problems, attempts, last_error
             from outbox order by seq",
        )?;
        let rows = query.query_map([], |row| {
            let problems: Option<String> = row.get(7)?;
            Ok(Waiting {
                seq: row.get(0)?,
                item: row.get(1)?,
                what: row.get(2)?,
                body: row.get(3)?,
                file: row.get(4)?,
                refused: row.get::<_, String>(5)? == "refused",
                message: row.get(6)?,
                problems: problems
                    .and_then(|p| serde_json::from_str(&p).ok())
                    .unwrap_or_default(),
                attempts: row.get(8)?,
                last_error: row.get(9)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The server has it: gone from the queue, and its file from the phone.
    pub(crate) fn sent(&self, seq: i64) -> Result<(), StoreError> {
        let file: Option<Option<String>> = self
            .db
            .query_row("select file from outbox where seq = ?1", [seq], |row| {
                row.get(0)
            })
            .optional()?;
        self.db
            .execute("delete from outbox where seq = ?1", [seq])?;
        if let Some(Some(name)) = file {
            // Another queued item may still need it.
            let still: bool = self.db.query_row(
                "select exists (select 1 from outbox where file = ?1)",
                [&name],
                |row| row.get(0),
            )?;
            if !still {
                let _ = std::fs::remove_file(self.files.join(name));
            }
        }
        Ok(())
    }

    /// The server said no: kept, with why, for the athlete to see.
    pub(crate) fn refused(
        &self,
        seq: i64,
        message: &str,
        problems: &[String],
    ) -> Result<(), StoreError> {
        let problems =
            serde_json::to_string(problems).map_err(|err| StoreError(err.to_string()))?;
        self.db.execute(
            "update outbox set state = 'refused', message = ?2, problems = ?3,
                 attempts = attempts + 1
             where seq = ?1",
            params![seq, message, problems],
        )?;
        Ok(())
    }

    /// It didn't get there: tried again later.
    pub(crate) fn not_sent(&self, seq: i64, error: &str) -> Result<(), StoreError> {
        self.db.execute(
            "update outbox set attempts = attempts + 1, last_error = ?2 where seq = ?1",
            params![seq, error],
        )?;
        Ok(())
    }

    /// A refused item, to send again as it is.
    pub(crate) fn retry(&self, seq: i64) -> Result<(), StoreError> {
        self.db.execute(
            "update outbox set state = 'waiting', message = null, problems = null where seq = ?1",
            [seq],
        )?;
        Ok(())
    }
}
