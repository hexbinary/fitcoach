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
    pub duration_s: f64,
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
        const MATCH: &str = "from activity a
            where (:since is null or local_date >= :since)
              and (:until is null or local_date <= :until)
              and (:sport is null or sport = :sport)";
        let (since, until) = range.text();
        let found = self.db.query_row(
            &format!("select count(*) {MATCH}"),
            named_params! { ":since": since, ":until": until, ":sport": sport },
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
                     (select * from issue where about = a.id order by field, reason))
             {MATCH}
             order by start_utc desc, id desc limit :limit"
        ))?;
        let rows = query.query_map(
            named_params! {
                ":since": since, ":until": until, ":sport": sport, ":limit": range.limit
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
                })
            },
        )?;
        let rows = rows.collect::<Result<_, _>>()?;
        Ok(Listed { found, rows })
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

impl Range {
    fn text(&self) -> (Option<String>, Option<String>) {
        let text = |date: Option<Date>| date.map(|date| date.to_string());
        (text(self.since), text(self.until))
    }
}
