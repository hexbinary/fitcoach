//! Syncing from a pretend Peloton with an invented athlete.

// clippy.toml allows this in `#[test]` functions, but not in their helpers.
#![allow(clippy::unwrap_used)]
// The pretend service answers at once, but stands in for one that does not.
#![allow(clippy::unused_async_trait_impl)]

use std::cell::{Cell, RefCell};

use fitcoach_sources::{Options, Outcome, Peloton, PelotonAsk as Ask, ReadError, sync_peloton};
use fitcoach_store::{Content, DataFolder, RawStore, Source};
use jiff::civil::date;
use jiff::{SignedDuration, Timestamp};
use serde_json::json;

/// 1 January 2030.
const START: i64 = 1_893_456_000;
const DAY: i64 = 86_400;

/// `count` daily workouts that take turns between two classes, the second
/// of which Peloton no longer has.
struct World {
    count: i64,
    asked: RefCell<Vec<Ask>>,
}

fn id(number: i64) -> String {
    format!("{number:032x}")
}

impl Peloton for World {
    async fn read(&self, ask: Ask) -> Result<Content, ReadError> {
        self.asked.borrow_mut().push(ask.clone());
        Ok(Content::Json(match ask {
            Ask::Workouts(page) => {
                let first = self.count - i64::from(page) * 50;
                let data: Vec<_> = (1..=first)
                    .rev()
                    .take(50)
                    .map(|n| {
                        json!({
                            "id": id(n),
                            "start_time": START + n * DAY,
                            "ride": { "id": id(1_000 + n % 2) },
                        })
                    })
                    .collect();
                json!({ "data": data, "show_next": first > 50 })
            }
            Ask::Class(class) if class.to_string() == id(1_001) => {
                return Err(ReadError::NotFound);
            }
            other => json!({ "about": format!("{other:?}") }),
        }))
    }
}

#[tokio::test]
async fn all_workouts_once_and_each_class_once() {
    let tmp = tempfile::tempdir().unwrap();
    let folder = DataFolder::at(tmp.path().join("data")).unwrap();
    let mut raw = RawStore::open(&folder).unwrap();
    let world = World {
        count: 60,
        asked: RefCell::default(),
    };
    let now: Cell<Timestamp> = Cell::new("2030-06-01T12:00:00Z".parse().unwrap());
    let clock = || {
        now.set(now.get() + SignedDuration::from_secs(1));
        now.get()
    };
    let options = Options {
        today: date(2030, 6, 1),
        since: None,
        limit: None,
    };
    let report = sync_peloton(&world, &mut raw, options, &clock)
        .await
        .unwrap();
    assert_eq!(report.outcome, Outcome::Complete);
    assert_eq!(report.history_from, Some(date(2030, 1, 2)));
    for (kind, count) in [
        ("workout", 60),
        ("performance_graph", 60),
        ("ride_details", 2),
    ] {
        assert_eq!(raw.items(Source::Peloton, kind).unwrap().len(), count);
    }
    let gone = raw.latest(Source::Peloton, "ride_details", &id(1_001));
    assert_eq!(gone.unwrap().unwrap().content, Content::Json(json!(null)));

    // Nothing is new, so one look at the list is all.
    world.asked.take();
    sync_peloton(&world, &mut raw, options, &clock)
        .await
        .unwrap();
    assert_eq!(world.asked.take(), [Ask::Workouts(0)]);
}
