//! What both syncs share: asking for one thing, recording the answer, and
//! knowing when to stop.

use std::collections::{BTreeMap, HashMap};
use std::future::Future;

use fitcoach_store::{Content, Fetch, RawError, RawStore, Recorded, Source};
use jiff::civil::Date;
use jiff::{SignedDuration, Timestamp};
use serde_json::Value;

/// A day can still change for this long: a watch that syncs late, an
/// activity that is edited.
const SETTLES_AFTER_DAYS: i64 = 7;
/// How often a day that can still change is asked for again, once it is
/// older than yesterday.
const RECHECK: SignedDuration = SignedDuration::from_hours(12);
/// And for today and yesterday. Short, but not zero: a sync that is stopped
/// and started again must get further than the last one.
pub(crate) const RECHECK_RECENT: SignedDuration = SignedDuration::from_mins(10);
/// This many failures in a row means the service is down or has changed.
const FAILURES_IN_A_ROW: u32 = 5;
/// How many problems are named in the report; all are counted.
const NAMED: usize = 20;

/// Why one thing could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReadError {
    /// The source has no such thing. An answer, not a failure.
    #[error("not found")]
    NotFound,
    /// The source asked us to slow down.
    #[error("rate limited")]
    RateLimited,
    /// A person has to log in.
    #[error("login required")]
    LoginRequired,
    /// Anything else. Never holds the response.
    #[error("{0}")]
    Failed(String),
}

/// What to sync.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    /// Today, where the person is.
    pub today: Date,
    /// Nothing before this day. Without it, everything there is.
    pub since: Option<Date>,
    /// At most this many reads.
    pub limit: Option<u64>,
}

/// How a sync ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Everything was asked for.
    Complete,
    /// [`Options::limit`] was reached. The next sync carries on.
    Limit,
    /// The source asked us to slow down. Try again later.
    RateLimited,
    /// A person has to log in.
    LoginRequired,
    /// Too many failures in a row.
    Failing,
}

impl Outcome {
    /// The name used in results.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::Limit => "limit_reached",
            Self::RateLimited => "rate_limited",
            Self::LoginRequired => "login_required",
            Self::Failing => "failing",
        }
    }
}

/// One thing that could not be read. The next sync asks for it again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// What it is, such as `sleep`.
    pub kind: &'static str,
    /// Which one.
    pub item: String,
    /// What went wrong.
    pub why: String,
}

/// What a sync did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// How it ended.
    pub outcome: Outcome,
    /// Things asked for.
    pub reads: u64,
    /// Answers the store did not have.
    pub new: u64,
    /// How many things could not be read.
    pub failed: u64,
    /// The first of them.
    pub problems: Vec<Problem>,
    /// The first day with data, as far as the source can tell.
    pub history_from: Option<Date>,
}

/// Why a sync stops early.
pub(crate) enum Halt {
    Outcome(Outcome),
    Store(RawError),
}

impl From<RawError> for Halt {
    fn from(err: RawError) -> Self {
        Self::Store(err)
    }
}

/// One sync of one source.
pub(crate) struct Run<'a> {
    raw: &'a mut RawStore,
    source: Source,
    clock: &'a dyn Fn() -> Timestamp,
    pub(crate) options: Options,
    last: HashMap<&'static str, BTreeMap<String, Timestamp>>,
    in_a_row: u32,
    pub(crate) report: Report,
}

impl<'a> Run<'a> {
    pub(crate) fn new(
        raw: &'a mut RawStore,
        source: Source,
        options: Options,
        clock: &'a dyn Fn() -> Timestamp,
    ) -> Self {
        Self {
            raw,
            source,
            clock,
            options,
            last: HashMap::new(),
            in_a_row: 0,
            report: Report {
                outcome: Outcome::Complete,
                reads: 0,
                new: 0,
                failed: 0,
                problems: Vec::new(),
                history_from: None,
            },
        }
    }

    /// The report, once the sync has ended with `result`.
    pub(crate) fn finish(mut self, result: Result<(), Halt>) -> Result<Report, RawError> {
        match result {
            Ok(()) => {}
            Err(Halt::Outcome(outcome)) => self.report.outcome = outcome,
            Err(Halt::Store(err)) => return Err(err),
        }
        Ok(self.report)
    }

    /// Asks for one thing and records the answer. `None` if it could not be
    /// read; that is counted, and the sync goes on.
    pub(crate) async fn ask(
        &mut self,
        kind: &'static str,
        item: &str,
        read: impl Future<Output = Result<Content, ReadError>>,
    ) -> Result<Option<Content>, Halt> {
        if self.options.limit.is_some_and(|l| self.report.reads >= l) {
            return Err(Halt::Outcome(Outcome::Limit));
        }
        self.report.reads += 1;
        let content = match read.await {
            Ok(content) => content,
            // "Asked, and there was nothing" (ADR-0001 §5).
            Err(ReadError::NotFound) => Content::Json(Value::Null),
            Err(ReadError::RateLimited) => return Err(Halt::Outcome(Outcome::RateLimited)),
            Err(ReadError::LoginRequired) => return Err(Halt::Outcome(Outcome::LoginRequired)),
            Err(ReadError::Failed(why)) => {
                self.report.failed += 1;
                if self.report.problems.len() < NAMED {
                    self.report.problems.push(Problem {
                        kind,
                        item: item.to_owned(),
                        why,
                    });
                }
                self.in_a_row += 1;
                if self.in_a_row >= FAILURES_IN_A_ROW {
                    return Err(Halt::Outcome(Outcome::Failing));
                }
                return Ok(None);
            }
        };
        self.in_a_row = 0;
        let at = (self.clock)();
        let fetch = Fetch {
            source: self.source,
            kind,
            item,
            at,
        };
        if self.raw.record(fetch, &content)? == Recorded::New {
            self.report.new += 1;
        }
        self.last_of(kind)?.insert(item.to_owned(), at);
        Ok(Some(content))
    }

    fn last_of(&mut self, kind: &'static str) -> Result<&mut BTreeMap<String, Timestamp>, Halt> {
        // Not `entry().or_insert_with()`: reading the store can fail.
        if !self.last.contains_key(kind) {
            let known = self.raw.last_fetches(self.source, kind)?;
            self.last.insert(kind, known);
        }
        Ok(self.last.entry(kind).or_default())
    }

    /// Whether this was ever fetched.
    pub(crate) fn has(&mut self, kind: &'static str, item: &str) -> Result<bool, Halt> {
        Ok(self.last_of(kind)?.contains_key(item))
    }

    /// Whether to ask for something that belongs to `day`: never asked, or
    /// the last answer came while the day could still change.
    pub(crate) fn due(&mut self, kind: &'static str, item: &str, day: Date) -> Result<bool, Halt> {
        self.due_since(kind, item, day, None)
    }

    /// The same, for what a watch uploads. `later` is when data from after
    /// `day` was first seen. An answer from before that may have come before
    /// the watch uploaded `day`, or all of it, however long ago `day` is.
    pub(crate) fn due_since(
        &mut self,
        kind: &'static str,
        item: &str,
        day: Date,
        later: Option<Timestamp>,
    ) -> Result<bool, Halt> {
        let today = self.options.today;
        let now = (self.clock)();
        let Some(last) = self.last_of(kind)?.get(item).copied() else {
            return Ok(true);
        };
        if later.is_some_and(|later| last < later) {
            return Ok(true);
        }
        let settled = days_after(day, SETTLES_AFTER_DAYS + 1);
        if utc_day(last) >= settled {
            return Ok(false);
        }
        let wait = if day >= days_after(today, -1) {
            RECHECK_RECENT
        } else {
            RECHECK
        };
        Ok(now.duration_since(last) >= wait)
    }

    /// Whether this was last fetched at least `wait` ago.
    pub(crate) fn older_than(
        &mut self,
        kind: &'static str,
        item: &str,
        wait: SignedDuration,
    ) -> Result<bool, Halt> {
        let now = (self.clock)();
        let last = self.last_of(kind)?.get(item).copied();
        Ok(last.is_none_or(|last| now.duration_since(last) >= wait))
    }

    pub(crate) fn latest(&self, kind: &str, item: &str) -> Result<Option<Content>, Halt> {
        Ok(self
            .raw
            .latest(self.source, kind, item)?
            .map(|fetched| fetched.content))
    }

    pub(crate) fn latest_json(&self, kind: &str, item: &str) -> Result<Option<Value>, Halt> {
        Ok(match self.latest(kind, item)? {
            Some(Content::Json(value)) => Some(value),
            _ => None,
        })
    }

    /// Every distinct JSON answer of one kind, with its item and when that
    /// item first had it.
    pub(crate) fn first_seen(&self, kind: &str) -> Result<Vec<(String, Timestamp, Value)>, Halt> {
        let found = self.raw.first_fetches(self.source, kind)?;
        Ok(found
            .into_iter()
            .filter_map(|(item, fetched)| match fetched.content {
                Content::Json(value) => Some((item, fetched.at, value)),
                Content::Fit(_) => None,
            })
            .collect())
    }

    /// When this was last fetched.
    pub(crate) fn fetched_at(
        &mut self,
        kind: &'static str,
        item: &str,
    ) -> Result<Option<Timestamp>, Halt> {
        Ok(self.last_of(kind)?.get(item).copied())
    }

    pub(crate) fn history(&self, kind: &str) -> Result<Vec<Value>, Halt> {
        let contents = self.raw.history(self.source, kind)?;
        Ok(contents
            .into_iter()
            .filter_map(|content| match content {
                Content::Json(value) => Some(value),
                Content::Fit(_) => None,
            })
            .collect())
    }
}

/// `day` moved by `days`, stopping at the calendar's ends.
pub(crate) fn days_after(day: Date, days: i64) -> Date {
    day.saturating_add(SignedDuration::from_hours(24 * days))
}

/// The day it was in UTC.
pub(crate) fn utc_day(at: Timestamp) -> Date {
    jiff::tz::Offset::UTC.to_datetime(at).date()
}

/// An array's elements; nothing for anything else.
pub(crate) fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}
