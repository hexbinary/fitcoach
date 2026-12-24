//! Clean records: everything rebuilt from the raw store (ADR-0003).

use fitcoach_core::{
    Activity, Day, ExerciseRecord, Issue, PlannedRecord, Recording, Records, StrengthSession,
    StrengthSet, WeighIn,
};
use jiff::Timestamp;
use rusqlite::{Connection, OpenFlags, OptionalExtension as _, Transaction, params};

use crate::DataFolder;
use crate::raw::private_file;

const FILE: &str = "fitcoach.db";
/// Raised when a table a rebuild does not make again changes. An older
/// program refuses a newer file. Version 2 added `audit`.
const VERSION: i64 = 2;

/// Kept across rebuilds: every write a command made, and when it reached
/// this computer.
const AUDIT: &str = "
create table if not exists audit (
    id          integer primary key,
    received_at text not null,
    command     text not null,
    kind        text not null,
    item        text not null,
    version_at  text not null,
    by          text not null,
    outcome     text not null
) strict;
";

/// Made again by every rebuild, so changing them needs no migration.
/// Anything the athlete enters goes in tables of its own.
const CLEAN: &str = "
drop table if exists strength_set;
drop table if exists strength_session;
drop table if exists planned_exercise;
drop table if exists planned_session;
drop table if exists exercise;
drop table if exists build;
drop table if exists issue;
drop table if exists weigh_in;
drop table if exists day;
drop table if exists recording;
drop table if exists activity;

create table activity (
    id           text    primary key,
    sport        text    not null,
    indoor       integer check (indoor in (0, 1)),
    title        text,
    start_utc    text    not null,
    local_date   text    not null,
    utc_offset_s integer not null,
    elapsed_s    real    check (elapsed_s > 0),
    duration_s   real    check (duration_s > 0),
    moving_s     real,
    distance_m   real,
    climb_m      real,
    avg_hr       real,
    max_hr       real,
    avg_power_w  real,
    hr_from      text    references recording (id) deferrable initially deferred,
    power_from   text    references recording (id) deferrable initially deferred
) strict;
create index activity_date on activity (local_date);

create table recording (
    id           text primary key,
    activity_id  text references activity (id) deferrable initially deferred,
    source       text not null check (source in ('garmin', 'peloton')),
    source_sport text not null,
    start_utc    text not null,
    elapsed_s    real not null,
    match_reason text not null
) strict;
create index recording_activity on recording (activity_id);

create table day (
    date            text    primary key,
    has_watch_data  integer not null check (has_watch_data in (0, 1)),
    steps           integer,
    resting_hr      integer,
    hrv_ms          real,
    sleep_start_utc text,
    sleep_end_utc   text,
    sleep_s         integer,
    deep_s          integer,
    light_s         integer,
    rem_s           integer,
    awake_s         integer
) strict;

create table weigh_in (
    id           text primary key,
    date         text not null,
    measured_utc text,
    weight_kg    real not null,
    body_fat_pct real,
    method       text not null
) strict;
create index weigh_in_date on weigh_in (date);

create table issue (
    about  text not null,
    field  text not null,
    reason text not null,
    primary key (about, field, reason)
) strict;

create table exercise (
    id         text    primary key,
    name       text    not null,
    mode       text    not null,
    load       text    not null,
    unilateral integer not null check (unilateral in (0, 1)),
    garmin     text,
    retired    integer not null check (retired in (0, 1))
) strict;

create table planned_session (
    id      text primary key,
    date    text not null,
    name    text not null,
    kind    text not null,
    done_by text
) strict;
create index planned_date on planned_session (date);

create table planned_exercise (
    planned_id text    not null references planned_session (id) deferrable initially deferred,
    position   integer not null,
    exercise   text    not null,
    sets       integer not null,
    reps       integer,
    weight     real,
    unit       text,
    hold_s     integer,
    primary key (planned_id, position)
) strict;

create table strength_session (
    id           text    primary key,
    source       text    not null check (source in ('log', 'watch')),
    log_id       text,
    recording_id text    references recording (id) deferrable initially deferred,
    activity_id  text    references activity (id) deferrable initially deferred,
    planned_id   text,
    kind         text    not null,
    start_utc    text    not null,
    end_utc      text,
    local_date   text    not null,
    joined       text    not null,
    notes        text,
    media        integer not null
) strict;
create index strength_session_date on strength_session (local_date);

create table strength_set (
    session_id     text    not null references strength_session (id) deferrable initially deferred,
    position       integer not null,
    exercise_id    text,
    watch_exercise text,
    side           text,
    kind           text    not null,
    at_utc         text,
    weight         real,
    unit           text,
    weight_kg      real,
    reps           integer,
    rir            integer,
    hold_s         integer,
    fatigue        text,
    primary key (session_id, position)
) strict;
create index strength_set_exercise on strength_set (exercise_id);

create table build (
    only_one    integer primary key check (only_one = 1),
    built_at    text    not null,
    raw_fetches integer not null,
    rules       integer not null
) strict;
";

/// What went wrong with the records.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum RecordError {
    /// `SQLite` refused.
    #[error("the records: {0}")]
    Database(#[from] rusqlite::Error),
    /// The file could not be made.
    #[error("the records: {0}")]
    Io(#[from] std::io::Error),
    /// The file was made by a newer fitcoach.
    #[error("the records have version {found}, and this program knows up to {VERSION}")]
    Newer {
        /// The file's version.
        found: i64,
    },
    /// Rows point to rows that do not exist: a mistake in this program.
    #[error("the new records do not fit together, so the old ones were kept")]
    Broken,
}

/// One write, for the audit log.
#[derive(Debug, Clone, Copy)]
pub struct Audit<'a> {
    /// When it reached this computer.
    pub received_at: Timestamp,
    /// The command, such as `log`.
    pub command: &'a str,
    /// The raw store's kind.
    pub kind: &'a str,
    /// The item.
    pub item: &'a str,
    /// The version's own time.
    pub version_at: Timestamp,
    /// Who entered it.
    pub by: &'a str,
    /// What happened: `new`, `repeat` or `unchanged`.
    pub outcome: &'a str,
}

/// The last rebuild, and how much it made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Built {
    /// When, in UTC.
    pub at: String,
    /// How many fetches the raw store had.
    pub raw_fetches: u64,
    /// Which version of the rules it used.
    pub rules: i64,
    /// Activities made.
    pub activities: u64,
    /// Days made.
    pub days: u64,
    /// Issues found.
    pub issues: u64,
}

/// The database of records in a data folder.
#[derive(Debug)]
pub struct RecordStore {
    pub(crate) db: Connection,
}

impl RecordStore {
    /// Opens the database, creating the folder and the file if needed.
    ///
    /// # Errors
    ///
    /// If the folder or file cannot be made or read, or is from a newer
    /// fitcoach.
    pub fn open(folder: &DataFolder) -> Result<Self, RecordError> {
        folder.create().map_err(std::io::Error::other)?;
        let path = folder.path().join(FILE);
        private_file(&path)?;
        let db = Connection::open(path)?;
        db.busy_timeout(std::time::Duration::from_secs(10))?;
        db.pragma_update(None, "journal_mode", "wal")?;
        // Checked once at the end of a rebuild instead: dropping tables that
        // point to each other is refused otherwise.
        db.pragma_update(None, "foreign_keys", false)?;
        known(&db)?;
        // What is deleted is overwritten, so a forgotten text is not left in
        // the file's free space (ADR-0010 §8).
        db.pragma_update(None, "secure_delete", true)?;
        db.execute_batch(AUDIT)?;
        db.execute_batch(crate::library::KEPT)?;
        Ok(Self { db })
    }

    /// Notes a write in the audit log.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn audit(&self, entry: &Audit<'_>) -> Result<(), RecordError> {
        self.db.execute(
            "insert into audit (received_at, command, kind, item, version_at, by, outcome)
             values (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                text(entry.received_at),
                entry.command,
                entry.kind,
                entry.item,
                text(entry.version_at),
                entry.by,
                entry.outcome
            ],
        )?;
        Ok(())
    }

    /// Empties the write-ahead file, where deleted text could still be.
    /// Whether it worked: another program reading the records prevents it.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn scrub(&self) -> Result<bool, RecordError> {
        Ok(crate::raw::scrub(&self.db)?)
    }

    /// Starts a rebuild. Another one has to wait until this one ends, so
    /// read the original data after this, not before.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn rebuild(&mut self) -> Result<Rebuild<'_>, RecordError> {
        Ok(Rebuild {
            tx: self
                .db
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?,
        })
    }
}

/// The records as one rebuild left them, for reading only. A rebuild that
/// ends in the meantime is not seen, so all answers fit together.
#[derive(Debug)]
pub struct RecordReader {
    pub(crate) db: Connection,
    built: Built,
}

impl RecordReader {
    /// Opens the records; `None` if there was no rebuild yet. Changes
    /// nothing.
    ///
    /// # Errors
    ///
    /// If the file cannot be read, or is from a newer fitcoach.
    pub fn open(folder: &DataFolder) -> Result<Option<Self>, RecordError> {
        let path = folder.path().join(FILE);
        if !path.exists() {
            return Ok(None);
        }
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let db = Connection::open_with_flags(path, flags)?;
        db.busy_timeout(std::time::Duration::from_secs(10))?;
        // Never ended: closing the file does.
        db.execute_batch("begin")?;
        // The file exists before its first rebuild is kept.
        if known(&db)? == 0 {
            return Ok(None);
        }
        let built = db
            .query_row(
                "select built_at, raw_fetches, rules,
                     (select count(*) from activity),
                     (select count(*) from day),
                     (select count(*) from issue)
                 from build",
                [],
                |row| {
                    Ok(Built {
                        at: row.get(0)?,
                        raw_fetches: row.get(1)?,
                        rules: row.get(2)?,
                        activities: row.get(3)?,
                        days: row.get(4)?,
                        issues: row.get(5)?,
                    })
                },
            )
            .optional()?;
        Ok(built.map(|built| Self { db, built }))
    }

    /// The rebuild that made them.
    #[must_use]
    pub const fn built(&self) -> &Built {
        &self.built
    }
}

/// The file's version, if this program knows it.
fn known(db: &Connection) -> Result<i64, RecordError> {
    let found = db.query_row("pragma user_version", [], |row| row.get(0))?;
    if found > VERSION {
        return Err(RecordError::Newer { found });
    }
    Ok(found)
}

/// A rebuild under way. Dropped without [`Rebuild::finish`], it leaves the
/// old records as they were.
#[derive(Debug)]
pub struct Rebuild<'a> {
    tx: Transaction<'a>,
}

impl Rebuild<'_> {
    /// Replaces all records.
    ///
    /// # Errors
    ///
    /// If the database refuses, or the records do not fit together. The old
    /// ones are then kept.
    pub fn finish(
        self,
        records: &Records,
        at: Timestamp,
        raw_fetches: u64,
        rules: i64,
    ) -> Result<(), RecordError> {
        self.tx.execute_batch(CLEAN)?;
        for activity in &records.activities {
            self.activity(activity)?;
        }
        for recording in &records.recordings {
            self.recording(recording)?;
        }
        for day in &records.days {
            self.day(day)?;
        }
        for weigh_in in &records.weigh_ins {
            self.weigh_in(weigh_in)?;
        }
        for issue in &records.issues {
            self.issue(issue)?;
        }
        for exercise in &records.exercises {
            self.exercise(exercise)?;
        }
        for planned in &records.planned {
            self.planned(planned)?;
        }
        for session in &records.strength_sessions {
            self.strength_session(session)?;
        }
        for set in &records.strength_sets {
            self.strength_set(set)?;
        }
        self.tx.execute(
            "insert into build (only_one, built_at, raw_fetches, rules) values (1, ?1, ?2, ?3)",
            params![text(at), raw_fetches, rules],
        )?;
        if self.tx.prepare("pragma foreign_key_check")?.exists([])? {
            return Err(RecordError::Broken);
        }
        self.tx.pragma_update(None, "user_version", VERSION)?;
        Ok(self.tx.commit()?)
    }

    fn activity(&self, a: &Activity) -> Result<(), RecordError> {
        self.tx
            .prepare_cached(
                "insert into activity (id, sport, indoor, title, start_utc, local_date,
                     utc_offset_s, elapsed_s, duration_s, moving_s, distance_m, climb_m,
                     avg_hr, max_hr, avg_power_w, hr_from, power_from)
                 values (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
                     ?16, ?17)",
            )?
            .execute(params![
                a.id,
                a.sport.name(),
                a.indoor,
                a.title,
                text(a.start),
                a.local_date.to_string(),
                a.utc_offset_s,
                a.elapsed_s,
                a.duration_s,
                a.moving_s,
                a.distance_m,
                a.climb_m,
                a.avg_hr,
                a.max_hr,
                a.avg_power_w,
                a.hr_from,
                a.power_from,
            ])?;
        Ok(())
    }

    fn recording(&self, r: &Recording) -> Result<(), RecordError> {
        self.tx
            .prepare_cached(
                "insert into recording (id, activity_id, source, source_sport, start_utc,
                     elapsed_s, match_reason)
                 values (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?
            .execute(params![
                r.id,
                r.activity_id,
                r.source,
                r.source_sport,
                text(r.start),
                r.elapsed_s,
                r.match_reason,
            ])?;
        Ok(())
    }

    fn day(&self, d: &Day) -> Result<(), RecordError> {
        let sleep = d.sleep.as_ref();
        self.tx
            .prepare_cached(
                "insert into day (date, has_watch_data, steps, resting_hr, hrv_ms,
                     sleep_start_utc, sleep_end_utc, sleep_s, deep_s, light_s, rem_s, awake_s)
                 values (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            )?
            .execute(params![
                d.date.to_string(),
                d.has_watch_data,
                d.steps,
                d.resting_hr,
                d.hrv_ms,
                sleep.and_then(|s| s.start).map(text),
                sleep.and_then(|s| s.end).map(text),
                sleep.map(|s| s.total_s),
                sleep.and_then(|s| s.deep_s),
                sleep.and_then(|s| s.light_s),
                sleep.and_then(|s| s.rem_s),
                sleep.and_then(|s| s.awake_s),
            ])?;
        Ok(())
    }

    fn weigh_in(&self, w: &WeighIn) -> Result<(), RecordError> {
        self.tx
            .prepare_cached(
                "insert into weigh_in (id, date, measured_utc, weight_kg, body_fat_pct, method)
                 values (?1, ?2, ?3, ?4, ?5, ?6)",
            )?
            .execute(params![
                w.id,
                w.date.to_string(),
                w.measured.map(text),
                w.weight_kg,
                w.body_fat_pct,
                w.method,
            ])?;
        Ok(())
    }

    fn exercise(&self, e: &ExerciseRecord) -> Result<(), RecordError> {
        self.tx
            .prepare_cached(
                "insert into exercise (id, name, mode, load, unilateral, garmin, retired)
                 values (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?
            .execute(params![
                e.id,
                e.name,
                e.mode,
                e.load,
                e.unilateral,
                e.garmin,
                e.retired
            ])?;
        Ok(())
    }

    fn planned(&self, p: &PlannedRecord) -> Result<(), RecordError> {
        self.tx
            .prepare_cached(
                "insert into planned_session (id, date, name, kind, done_by)
                 values (?1, ?2, ?3, ?4, ?5)",
            )?
            .execute(params![p.id, p.date.to_string(), p.name, p.kind, p.done_by])?;
        for (position, e) in (1..).zip(&p.exercises) {
            self.tx
                .prepare_cached(
                    "insert into planned_exercise (planned_id, position, exercise, sets, reps,
                         weight, unit, hold_s)
                     values (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                )?
                .execute(params![
                    p.id, position, e.exercise, e.sets, e.reps, e.weight, e.unit, e.hold_s
                ])?;
        }
        Ok(())
    }

    fn strength_session(&self, s: &StrengthSession) -> Result<(), RecordError> {
        self.tx
            .prepare_cached(
                "insert into strength_session (id, source, log_id, recording_id, activity_id,
                     planned_id, kind, start_utc, end_utc, local_date, joined, notes, media)
                 values (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            )?
            .execute(params![
                s.id,
                s.source,
                s.log_id,
                s.recording_id,
                s.activity_id,
                s.planned_id,
                s.kind,
                text(s.start),
                s.end.map(text),
                s.local_date.to_string(),
                s.joined,
                s.notes,
                s.media,
            ])?;
        Ok(())
    }

    fn strength_set(&self, s: &StrengthSet) -> Result<(), RecordError> {
        self.tx
            .prepare_cached(
                "insert into strength_set (session_id, position, exercise_id, watch_exercise,
                     side, kind, at_utc, weight, unit, weight_kg, reps, rir, hold_s, fatigue)
                 values (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            )?
            .execute(params![
                s.session_id,
                s.position,
                s.exercise_id,
                s.watch_exercise,
                s.side,
                s.kind,
                s.at.map(text),
                s.weight,
                s.unit,
                s.weight_kg,
                s.reps,
                s.rir,
                s.hold_s,
                s.fatigue,
            ])?;
        Ok(())
    }

    fn issue(&self, i: &Issue) -> Result<(), RecordError> {
        self.tx
            .prepare_cached("insert into issue (about, field, reason) values (?1, ?2, ?3)")?
            .execute(params![i.about, i.field, i.reason])?;
        Ok(())
    }
}

/// UTC to the second, so that text order is time order.
fn text(at: Timestamp) -> String {
    at.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> (tempfile::TempDir, DataFolder) {
        let tmp = tempfile::tempdir().unwrap();
        let folder = DataFolder::at(tmp.path().join("data")).unwrap();
        (tmp, folder)
    }

    fn last_built(folder: &DataFolder) -> Option<Built> {
        let reader = RecordReader::open(folder).unwrap()?;
        Some(reader.built().clone())
    }

    fn at() -> Timestamp {
        "2030-01-02T03:04:05Z".parse().unwrap()
    }

    fn recording(id: &str, activity: Option<&str>) -> Recording {
        Recording {
            id: id.to_owned(),
            activity_id: activity.map(str::to_owned),
            source: "garmin",
            source_sport: "running".to_owned(),
            start: at(),
            elapsed_s: 60.0,
            match_reason: "only recording".to_owned(),
        }
    }

    fn one_day() -> Records {
        let mut records = Records::default();
        records.days.push(Day {
            date: "2030-01-02".parse().unwrap(),
            has_watch_data: true,
            steps: None,
            resting_hr: Some(50),
            hrv_ms: None,
            sleep: None,
        });
        records
    }

    fn build(store: &mut RecordStore, records: &Records) -> Result<(), RecordError> {
        store.rebuild()?.finish(records, at(), 7, 1)
    }

    #[test]
    fn nothing_is_made_by_looking() {
        let (_tmp, folder) = folder();
        assert_eq!(last_built(&folder), None);
        assert!(!folder.exists());
        RecordStore::open(&folder).unwrap();
        assert_eq!(last_built(&folder), None);
    }

    #[test]
    fn a_rebuild_replaces_what_was_there() {
        let (_tmp, folder) = folder();
        let mut store = RecordStore::open(&folder).unwrap();
        build(&mut store, &one_day()).unwrap();
        build(&mut store, &one_day()).unwrap();
        let built = last_built(&folder).unwrap();
        assert_eq!((built.days, built.raw_fetches), (1, 7));
        assert_eq!(built.at, "2030-01-02T03:04:05Z");
    }

    #[test]
    fn a_failed_rebuild_keeps_the_old_records() {
        let (_tmp, folder) = folder();
        let mut store = RecordStore::open(&folder).unwrap();
        build(&mut store, &one_day()).unwrap();
        let before = last_built(&folder);

        let mut lost = Records::default();
        lost.recordings
            .push(recording("garmin:1", Some("garmin:9")));
        assert!(matches!(build(&mut store, &lost), Err(RecordError::Broken)));
        let mut twice = Records::default();
        twice.recordings.push(recording("garmin:1", None));
        twice.recordings.push(recording("garmin:1", None));
        assert!(build(&mut store, &twice).is_err());
        assert_eq!(last_built(&folder), before);
    }

    #[test]
    fn other_tables_are_left_alone() {
        let (_tmp, folder) = folder();
        let mut store = RecordStore::open(&folder).unwrap();
        build(&mut store, &one_day()).unwrap();
        store
            .db
            .execute_batch("create table entered (x text) strict; insert into entered values ('a')")
            .unwrap();
        build(&mut store, &Records::default()).unwrap();
        let kept: u64 = store
            .db
            .query_row("select count(*) from entered", [], |row| row.get(0))
            .unwrap();
        assert_eq!(kept, 1);
    }

    #[test]
    fn a_newer_file_is_refused() {
        let (_tmp, folder) = folder();
        let store = RecordStore::open(&folder).unwrap();
        store.db.pragma_update(None, "user_version", 99).unwrap();
        drop(store);
        assert!(matches!(
            RecordStore::open(&folder),
            Err(RecordError::Newer { found: 99 })
        ));
        assert!(RecordReader::open(&folder).is_err());
    }
}
