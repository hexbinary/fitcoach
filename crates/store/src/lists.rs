//! Short lists read from the records.

use jiff::civil::Date;
use rusqlite::{ToSql, named_params};

use crate::RecordError;
use crate::records::RecordReader;

/// Which rows to list.
#[derive(Debug, Clone, Copy)]
pub struct Range {
    /// Nothing before this date.
    pub since: Option<Date>,
    /// Nothing after this date.
    pub until: Option<Date>,
    /// At most this many, newest first.
    pub limit: u32,
}

/// The newest rows that match, and how many match in all.
#[derive(Debug, Clone, PartialEq)]
pub struct Listed<T> {
    /// How many match, listed or not.
    pub found: u64,
    /// The rows, newest first.
    pub rows: Vec<T>,
}

/// One activity in a list. `None` is unknown.
#[derive(Debug, Clone, PartialEq)]
#[allow(missing_docs, reason = "the same as in `fitcoach_core::Activity`")]
pub struct ActivityRow {
    pub id: String,
    /// Where the athlete was, to the minute.
    pub start_local: String,
    pub sport: String,
    pub title: Option<String>,
    pub indoor: Option<bool>,
    pub duration_s: Option<f64>,
    pub moving_s: Option<f64>,
    pub distance_m: Option<f64>,
    pub climb_m: Option<f64>,
    pub avg_hr: Option<f64>,
    pub max_hr: Option<f64>,
    pub avg_power_w: Option<f64>,
    /// Its other recordings, besides the one that gave it its id.
    pub also: Vec<String>,
    /// What is doubtful about it, each as `field: reason`.
    pub issues: Vec<String>,
}

/// One day in a list. `None` is unknown.
#[derive(Debug, Clone, PartialEq)]
#[allow(missing_docs, reason = "the same as in `fitcoach_core::Day`")]
pub struct DayRow {
    pub date: String,
    pub has_watch_data: bool,
    pub steps: Option<i64>,
    pub resting_hr: Option<i64>,
    pub hrv_ms: Option<f64>,
    pub sleep_s: Option<i64>,
    pub deep_s: Option<i64>,
    pub rem_s: Option<i64>,
    pub awake_s: Option<i64>,
    /// The last weigh-in of that date.
    pub weight_kg: Option<f64>,
    /// What is doubtful about it, each as `field: reason`.
    pub issues: Vec<String>,
}

/// What adding up needs of one activity. `None` is unknown.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionRow {
    /// The day it counts towards.
    pub local_date: String,
    /// The sport's name.
    pub sport: String,
    /// The training time, unless it is doubtful.
    pub duration_s: Option<f64>,
    /// The part of it Garmin saw moving.
    pub moving_s: Option<f64>,
    /// Whether it was logged as physio.
    pub physio: bool,
    /// Whether it may be the same as another one.
    pub possible_duplicate: bool,
}

/// What recovery needs of one day. `None` is unknown or doubtful.
#[derive(Debug, Clone, PartialEq)]
pub struct NightRow {
    /// The day the night ended.
    pub date: String,
    /// Seconds asleep.
    pub sleep_s: Option<i64>,
    /// Heart rate variability, in milliseconds.
    pub hrv_ms: Option<f64>,
    /// Resting heart rate.
    pub resting_hr: Option<i64>,
}

/// Between the parts of a list in one column. Not in any id or reason.
const BREAK: char = '\n';

fn parts(joined: Option<String>) -> Vec<String> {
    joined
        .map(|text| text.split(BREAK).map(str::to_owned).collect())
        .unwrap_or_default()
}

impl RecordReader {
    /// Lists activities by the day they count towards.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn activities(
        &self,
        range: Range,
        sport: Option<&str>,
    ) -> Result<Listed<ActivityRow>, RecordError> {
        self.chosen(range, sport, None)
    }

    /// The activity with this id, or with a recording of this id.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn activity(&self, id: &str) -> Result<Option<ActivityRow>, RecordError> {
        let one = Range {
            since: None,
            until: None,
            limit: 1,
        };
        Ok(self.chosen(one, None, Some(id))?.rows.pop())
    }

    fn chosen(
        &self,
        range: Range,
        sport: Option<&str>,
        id: Option<&str>,
    ) -> Result<Listed<ActivityRow>, RecordError> {
        const MATCH: &str = "from activity a
            where (:since is null or local_date >= :since)
              and (:until is null or local_date <= :until)
              and (:sport is null or sport = :sport)
              and (:id is null or id = :id
                   or id = (select activity_id from recording where id = :id))";
        let (since, until) = range.text();
        let found = self.db.query_row(
            &format!("select count(*) {MATCH}"),
            named_params! { ":since": since, ":until": until, ":sport": sport, ":id": id },
            |row| row.get(0),
        )?;
        let mut query = self.db.prepare(&format!(
            "select id, strftime('%Y-%m-%dT%H:%M', start_utc, utc_offset_s || ' seconds'),
                 sport, title, indoor, duration_s, distance_m, climb_m, avg_hr, max_hr,
                 avg_power_w,
                 (select group_concat(id, char(10)) from
                     (select id from recording r where r.activity_id = a.id and r.id <> a.id
                      order by id)),
                 (select group_concat(field || ': ' || reason, char(10)) from
                     (select * from issue where about = a.id order by field, reason)),
                 moving_s
             {MATCH}
             order by start_utc desc, id desc limit :limit"
        ))?;
        let rows = query.query_map(
            named_params! {
                ":since": since, ":until": until, ":sport": sport, ":id": id,
                ":limit": range.limit
            },
            |row| {
                Ok(ActivityRow {
                    id: row.get(0)?,
                    start_local: row.get(1)?,
                    sport: row.get(2)?,
                    title: row.get(3)?,
                    indoor: row.get(4)?,
                    duration_s: row.get(5)?,
                    distance_m: row.get(6)?,
                    climb_m: row.get(7)?,
                    avg_hr: row.get(8)?,
                    max_hr: row.get(9)?,
                    avg_power_w: row.get(10)?,
                    also: parts(row.get(11)?),
                    issues: parts(row.get(12)?),
                    moving_s: row.get(13)?,
                })
            },
        )?;
        let rows = rows.collect::<Result<_, _>>()?;
        Ok(Listed { found, rows })
    }

    /// Every activity up to a day, oldest first.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn sessions(&self, until: Date) -> Result<Vec<SessionRow>, RecordError> {
        let mut query = self.db.prepare(
            "select local_date, sport,
                 case when exists (select 1 from issue
                     where about = a.id and field = 'duration_s') then null
                 else duration_s end,
                 exists (select 1 from strength_session s
                     where a.id in (s.id, s.activity_id) and s.kind = 'physio'),
                 exists (select 1 from issue
                     where about = a.id and reason like 'possible duplicate of %'),
                 moving_s
             from activity a where local_date <= ?1 order by local_date, start_utc, id",
        )?;
        let rows = query.query_map([until.to_string()], |row| {
            Ok(SessionRow {
                local_date: row.get(0)?,
                sport: row.get(1)?,
                duration_s: row.get(2)?,
                physio: row.get(3)?,
                possible_duplicate: row.get(4)?,
                moving_s: row.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Every day up to a day, oldest first, without its doubtful values.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn nights(&self, until: Date) -> Result<Vec<NightRow>, RecordError> {
        let trusted = |field: &str| {
            format!(
                "case when exists (select 1 from issue
                     where about = day.date and field = '{field}') then null else {field} end"
            )
        };
        let mut query = self.db.prepare(&format!(
            "select date, {}, {}, {} from day where date <= ?1 order by date",
            trusted("sleep_s"),
            trusted("hrv_ms"),
            trusted("resting_hr"),
        ))?;
        let rows = query.query_map([until.to_string()], |row| {
            Ok(NightRow {
                date: row.get(0)?,
                sleep_s: row.get(1)?,
                hrv_ms: row.get(2)?,
                resting_hr: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The last weight of each day that has one, in kilograms, up to a day,
    /// without the doubtful ones.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn weights(&self, until: Date) -> Result<Vec<(String, f64)>, RecordError> {
        // The later ones of a day come last, and win.
        let mut query = self.db.prepare(
            "select date, weight_kg from weigh_in w where date <= ?1
                 and not exists (select 1 from issue
                     where about = w.id and field = 'weight_kg')
             order by date, measured_utc nulls first, id",
        )?;
        let rows = query.query_map([until.to_string()], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The steps of each day that has them, up to a day, without the
    /// doubtful ones.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn steps(&self, until: Date) -> Result<Vec<(String, i64)>, RecordError> {
        let mut query = self.db.prepare(
            "select date, steps from day where date <= ?1 and steps is not null
                 and not exists (select 1 from issue
                     where about = day.date and field = 'steps')
             order by date",
        )?;
        let rows = query.query_map([until.to_string()], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Every day up to a day on which a watch measured something, as
    /// `2030-03-04`. Garmin also marks days as having watch data when nothing
    /// was measured, such as with the watch in a drawer: those are left out.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn watch_days(&self, until: Date) -> Result<Vec<String>, RecordError> {
        let mut query = self.db.prepare(
            "select date from day where has_watch_data and date <= ?1
                   and coalesce(steps, resting_hr, hrv_ms, sleep_s) is not null
                 order by date",
        )?;
        let days = query.query_map([until.to_string()], |row| row.get(0))?;
        Ok(days.collect::<Result<_, _>>()?)
    }

    /// The last day with watch data, as `2030-03-04`.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn last_watch_day(&self) -> Result<Option<String>, RecordError> {
        let query = "select max(date) from day where has_watch_data";
        Ok(self.db.query_row(query, [], |row| row.get(0))?)
    }

    /// Lists days, also those with only a weigh-in.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn days(&self, range: Range) -> Result<Listed<DayRow>, RecordError> {
        const MATCH: &str = "from (select date from day union select date from weigh_in) d
            left join day using (date)
            where (:since is null or d.date >= :since)
              and (:until is null or d.date <= :until)";
        let (since, until) = range.text();
        let span: [(&str, &dyn ToSql); 2] = [(":since", &since), (":until", &until)];
        let found = self
            .db
            .query_row(&format!("select count(*) {MATCH}"), &span, |row| row.get(0))?;
        // An undated weigh-in comes before a dated one of the same day.
        let mut query = self.db.prepare(&format!(
            "select d.date, coalesce(has_watch_data, 0), steps, resting_hr, hrv_ms, sleep_s,
                 deep_s, rem_s, awake_s,
                 (select weight_kg from weigh_in w where w.date = d.date
                  order by measured_utc desc nulls last, id desc limit 1),
                 (select group_concat(field || ': ' || reason, char(10)) from
                     (select field, reason from issue where about = d.date
                      union
                      select field, reason from issue join weigh_in w on w.id = about
                      where w.date = d.date
                      order by 1, 2))
             {MATCH}
             order by d.date desc limit :limit"
        ))?;
        let rows = query.query_map(
            named_params! { ":since": since, ":until": until, ":limit": range.limit },
            |row| {
                Ok(DayRow {
                    date: row.get(0)?,
                    has_watch_data: row.get(1)?,
                    steps: row.get(2)?,
                    resting_hr: row.get(3)?,
                    hrv_ms: row.get(4)?,
                    sleep_s: row.get(5)?,
                    deep_s: row.get(6)?,
                    rem_s: row.get(7)?,
                    awake_s: row.get(8)?,
                    weight_kg: row.get(9)?,
                    issues: parts(row.get(10)?),
                })
            },
        )?;
        let rows = rows.collect::<Result<_, _>>()?;
        Ok(Listed { found, rows })
    }
}

/// One strength or physio session in a list. `None` is unknown.
#[derive(Debug, Clone, PartialEq)]
#[allow(
    missing_docs,
    reason = "the same as in `fitcoach_core::StrengthSession`"
)]
pub struct StrengthRow {
    pub id: String,
    pub local_date: String,
    /// Where the athlete was, to the minute.
    pub start_local: Option<String>,
    pub kind: String,
    pub source: String,
    pub activity_id: Option<String>,
    pub joined: String,
    pub planned_id: Option<String>,
    pub planned_name: Option<String>,
    pub notes: Option<String>,
    pub media: u64,
    /// Its sets, in order.
    pub sets: Vec<SetRow>,
    /// What is doubtful about it, each as `field: reason`.
    pub issues: Vec<String>,
}

/// One set in a list. `None` is not measured.
#[derive(Debug, Clone, PartialEq)]
#[allow(missing_docs, reason = "the same as in `fitcoach_core::StrengthSet`")]
pub struct SetRow {
    pub exercise_id: Option<String>,
    pub exercise_name: Option<String>,
    pub watch_exercise: Option<String>,
    pub side: Option<String>,
    pub kind: String,
    pub weight: Option<f64>,
    pub unit: Option<String>,
    pub weight_kg: Option<f64>,
    pub reps: Option<u32>,
    pub rir: Option<u8>,
    pub hold_s: Option<u32>,
    pub fatigue: Option<String>,
}

/// One catalog entry.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(
    missing_docs,
    reason = "the same as in `fitcoach_core::ExerciseRecord`"
)]
pub struct ExerciseRow {
    pub id: String,
    pub name: String,
    pub mode: String,
    pub load: String,
    pub unilateral: bool,
    pub garmin: Option<String>,
    pub retired: bool,
}

impl RecordReader {
    /// Lists strength and physio sessions, newest first, with their sets.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn strength(&self, range: Range) -> Result<Listed<StrengthRow>, RecordError> {
        const MATCH: &str = "from strength_session s
            where (:since is null or local_date >= :since)
              and (:until is null or local_date <= :until)";
        let (since, until) = range.text();
        let span: [(&str, &dyn ToSql); 2] = [(":since", &since), (":until", &until)];
        let found = self
            .db
            .query_row(&format!("select count(*) {MATCH}"), &span, |row| row.get(0))?;
        let mut query = self.db.prepare(&format!(
            "select s.id, s.local_date,
                 (select strftime('%Y-%m-%dT%H:%M', s.start_utc, a.utc_offset_s || ' seconds')
                  from activity a where a.id = coalesce(s.activity_id, s.id)),
                 s.kind, s.source, s.activity_id, s.joined, s.planned_id,
                 (select name from planned_session p where p.id = s.planned_id),
                 s.notes, s.media,
                 (select group_concat(field || ': ' || reason, char(10)) from
                     (select * from issue where about = s.id order by field, reason))
             {MATCH}
             order by s.start_utc desc, s.id desc limit :limit"
        ))?;
        let rows = query.query_map(
            named_params! { ":since": since, ":until": until, ":limit": range.limit },
            |row| {
                Ok(StrengthRow {
                    id: row.get(0)?,
                    local_date: row.get(1)?,
                    start_local: row.get(2)?,
                    kind: row.get(3)?,
                    source: row.get(4)?,
                    activity_id: row.get(5)?,
                    joined: row.get(6)?,
                    planned_id: row.get(7)?,
                    planned_name: row.get(8)?,
                    notes: row.get(9)?,
                    media: row.get(10)?,
                    sets: Vec::new(),
                    issues: parts(row.get(11)?),
                })
            },
        )?;
        let mut rows: Vec<StrengthRow> = rows.collect::<Result<_, _>>()?;
        let mut sets = self.db.prepare_cached(
            "select t.exercise_id, e.name, t.watch_exercise, t.side, t.kind, t.weight, t.unit,
                 t.weight_kg, t.reps, t.rir, t.hold_s, t.fatigue
             from strength_set t left join exercise e on e.id = t.exercise_id
             where t.session_id = ?1 order by t.position",
        )?;
        for row in &mut rows {
            let found = sets.query_map([&row.id], |set| {
                Ok(SetRow {
                    exercise_id: set.get(0)?,
                    exercise_name: set.get(1)?,
                    watch_exercise: set.get(2)?,
                    side: set.get(3)?,
                    kind: set.get(4)?,
                    weight: set.get(5)?,
                    unit: set.get(6)?,
                    weight_kg: set.get(7)?,
                    reps: set.get(8)?,
                    rir: set.get(9)?,
                    hold_s: set.get(10)?,
                    fatigue: set.get(11)?,
                })
            })?;
            row.sets = found.collect::<Result<_, _>>()?;
        }
        Ok(Listed { found, rows })
    }

    /// The exercise catalog, by id.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub fn exercises(&self, retired: bool) -> Result<Vec<ExerciseRow>, RecordError> {
        let mut query = self.db.prepare(
            "select id, name, mode, load, unilateral, garmin, retired from exercise
             where ?1 or not retired order by id",
        )?;
        let rows = query.query_map([retired], |row| {
            Ok(ExerciseRow {
                id: row.get(0)?,
                name: row.get(1)?,
                mode: row.get(2)?,
                load: row.get(3)?,
                unilateral: row.get(4)?,
                garmin: row.get(5)?,
                retired: row.get(6)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

impl Range {
    fn text(&self) -> (Option<String>, Option<String>) {
        let text = |date: Option<Date>| date.map(|date| date.to_string());
        (text(self.since), text(self.until))
    }
}
