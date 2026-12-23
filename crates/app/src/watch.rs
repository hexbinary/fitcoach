//! When the watch's data last came in, and a notice when it has stopped.

use fitcoach_core::watch::{Gap, gap};
use fitcoach_store::{Content, RawStore, RecordReader, Source};
use jiff::civil::Date;
use jiff::{Timestamp, ZonedDateTime};
use serde_json::{Value, json};

use crate::fail::AppError;

/// What is known about the watch's data.
pub(crate) struct Watch {
    last_data: Option<Date>,
    /// The device that last uploaded to Garmin, and when. It can be another
    /// one than the watch, such as a scale.
    upload: Option<(String, ZonedDateTime)>,
    asked: Option<ZonedDateTime>,
    gap: Option<Gap>,
}

impl Watch {
    pub(crate) fn look(
        raw: Option<&RawStore>,
        reader: Option<&RecordReader>,
        now: &ZonedDateTime,
    ) -> Result<Self, AppError> {
        let zone = now.time_zone();
        let last_data = reader
            .map(RecordReader::last_watch_day)
            .transpose()?
            .flatten()
            .and_then(|day| day.parse().ok());
        let answer = raw
            .map(|raw| raw.latest(Source::Garmin, "last_upload", "self"))
            .transpose()?
            .flatten();
        let asked = answer
            .as_ref()
            .map(|a| a.at.to_zoned_datetime(zone.clone()));
        let upload = answer.and_then(|answer| match answer.content {
            Content::Json(value) => {
                let at = value["lastUsedDeviceUploadTime"].as_i64()?;
                let at = Timestamp::from_millisecond(at).ok()?;
                let name = value["lastUsedDeviceName"].as_str().unwrap_or("a device");
                Some((name.to_owned(), at.to_zoned_datetime(zone.clone())))
            }
            Content::Fit(_) => None,
        });
        let gap = gap(
            now.date(),
            asked.as_ref().map(ZonedDateTime::date),
            last_data,
        );
        Ok(Self {
            last_data,
            upload,
            asked,
            gap,
        })
    }

    /// One or two sentences for a person, when data has stopped coming in.
    pub(crate) fn notice(&self) -> Option<String> {
        let day = |day: Date| day.strftime("%a %-d %b").to_string();
        Some(match self.gap? {
            Gap::NotSynced(asked) => format!(
                "Garmin was last synced on {}, so newer watch data is not here yet.",
                day(asked)
            ),
            Gap::NoData(last) => {
                let upload = self.upload.as_ref().map_or_else(String::new, |(name, at)| {
                    let at = at.strftime("%a %-d %b at %H:%M");
                    format!(" The last upload to Garmin was {at}, from {name}.")
                });
                format!(
                    "No watch data after {}.{upload} If the watch was worn, sync it with \
                     Garmin Connect.",
                    day(last)
                )
            }
        })
    }

    pub(crate) fn object(&self) -> Value {
        json!({
            "last_day_with_data": self.last_data.map(|day| day.to_string()),
            "last_upload": self.upload.as_ref().map(|(name, at)| {
                json!({ "device": name, "at": at.timestamp().to_string() })
            }),
            "garmin_asked_at": self.asked.as_ref().map(|at| at.timestamp().to_string()),
            "notice": self.notice(),
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use fitcoach_store::{DataFolder, Fetch};

    use super::*;
    use crate::rebuild;

    fn notice(today: &str, asked: &str) -> Option<String> {
        let tmp = tempfile::tempdir().unwrap();
        let folder = DataFolder::at(tmp.path().join("data")).unwrap();
        let mut raw = RawStore::open(&folder).unwrap();
        let asked: Timestamp = asked.parse().unwrap();
        for (kind, item, value) in [
            (
                "daily_summary",
                "2030-03-04",
                json!({
                    "calendarDate": "2030-03-04", "includesWellnessData": true, "totalSteps": 4000,
                }),
            ),
            (
                "daily_summary",
                "2030-03-05",
                json!({ "calendarDate": "2030-03-05", "includesWellnessData": false }),
            ),
            (
                "last_upload",
                "self",
                // 4 March 2030, 15:30 UTC.
                json!({
                    "lastUsedDeviceName": "A watch",
                    "lastUsedDeviceUploadTime": 1_898_868_600_000_i64,
                }),
            ),
        ] {
            let fetch = Fetch {
                source: Source::Garmin,
                kind,
                item,
                at: asked,
            };
            raw.record(fetch, &Content::Json(value)).unwrap();
        }
        rebuild::rebuild(&folder, &raw).unwrap();
        let reader = RecordReader::open(&folder).unwrap();
        let now = today
            .parse::<Timestamp>()
            .unwrap()
            .to_zoned_datetime(jiff::tz::TimeZone::UTC);
        Watch::look(Some(&raw), reader.as_ref(), &now)
            .unwrap()
            .notice()
    }

    #[test]
    fn a_watch_that_stopped_uploading_is_noticed() {
        let said = notice("2030-03-06T18:00:00Z", "2030-03-06T17:00:00Z").unwrap();
        assert_eq!(
            said,
            "No watch data after Mon 4 Mar. The last upload to Garmin was Mon 4 Mar at 15:30, \
             from A watch. If the watch was worn, sync it with Garmin Connect."
        );
    }

    #[test]
    fn a_day_old_is_usual_and_an_old_sync_is_not_the_watch_s_fault() {
        assert_eq!(notice("2030-03-05T18:00:00Z", "2030-03-05T17:00:00Z"), None);
        let said = notice("2030-03-09T18:00:00Z", "2030-03-05T17:00:00Z").unwrap();
        assert!(
            said.starts_with("Garmin was last synced on Tue 5 Mar"),
            "{said}"
        );
    }
}
