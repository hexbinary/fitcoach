//! The core as the app uses it: an answer from the server, a session
//! logged, the queue sent. No network: answers are made up here. All values
//! invented.

#![allow(clippy::unwrap_used)]

use serde_json::json;

use super::*;

const START: i64 = 1_898_272_800_000; // 2030-02-25T18:00:00Z
const MINUTE: i64 = 60_000;

fn today() -> Vec<u8> {
    json!({
        "date": "2030-02-25", "weight_unit": "lb", "up_to_date": true,
        "planned": [{
            "id": "plan-a", "format": 1, "by": "claude", "date": "2030-02-25", "name": "Upper A",
            "exercises": [{ "exercise": "bench", "sets": 2, "reps": 10, "weight": 40.0, "unit": "lb" }],
        }],
        "recent": [{
            "id": "plan-b", "format": 1, "by": "claude", "date": "2030-02-20", "name": "Upper B",
            "exercises": [{ "exercise": "bench", "sets": 3, "reps": 8 }],
        }],
        "exercises": {
            "bench": {
                "format": 1, "by": "athlete", "name": "Bench", "mode": "reps", "load": "per_hand",
                "unilateral": false, "cues": ["Shoulders down"],
                "history": [{ "date": "2030-02-20", "lines": ["35 lb × 8 @2"],
                              "sets": [{ "kind": "working", "weight": 35.0, "unit": "lb", "reps": 8 }] }],
                "pictures": [format!("{}.jpg", "b".repeat(64))],
            },
        },
        "next": { "bench": "Suggested: 37.5 lb." },
    })
    .to_string()
    .into_bytes()
}

fn core(dir: &tempfile::TempDir) -> Arc<Core> {
    Core::open(dir.path().display().to_string()).unwrap()
}

#[test]
fn a_session_survives_the_app_closing() {
    let dir = tempfile::tempdir().unwrap();
    {
        let core = core(&dir);
        core.set_today(today(), START).unwrap();
        core.start_plan("plan-a".to_owned(), START, -25_200)
            .unwrap();
        core.confirm_set(0, 0, START + MINUTE).unwrap();
    }
    let core = core(&dir);
    let session = core.session().unwrap();
    assert_eq!(session.done_sets, 1);
    assert_eq!(session.exercises[0].history, ["2030-02-20: 35 lb × 8 @2"]);
    assert_eq!(
        session.exercises[0].next.as_deref(),
        Some("Suggested: 37.5 lb.")
    );
    // Shown, never applied: the plan's weight stays.
    assert_eq!(session.exercises[0].sets[0].weight, Some(40.0));
    assert_eq!(session.exercises[0].cues, ["Shoulders down"]);
    assert_eq!(session.exercises[0].pictures.len(), 1);
    assert_eq!(core.today().unwrap().date, "2030-02-25");
    let plans: Vec<_> = core.plans().into_iter().map(|p| (p.id, p.today)).collect();
    assert_eq!(
        plans,
        [("plan-a".to_owned(), true), ("plan-b".to_owned(), false)]
    );
    // One at a time.
    assert!(core.start_plan("plan-b".to_owned(), START, 0).is_err());
}

#[test]
fn a_finished_session_waits_in_the_queue_until_the_server_has_it() {
    let dir = tempfile::tempdir().unwrap();
    let core = core(&dir);
    core.set_today(today(), START).unwrap();
    core.start_plan("plan-a".to_owned(), START, -25_200)
        .unwrap();
    assert!(core.finish(START + MINUTE).is_err(), "nothing done yet");
    core.confirm_set(0, 0, START + MINUTE).unwrap();
    let video = dir.path().join("form.MOV");
    std::fs::write(&video, b"pretend video").unwrap();
    core.attach(0, Some(0), video.display().to_string())
        .unwrap();
    let id = core.finish(START + 2 * MINUTE).unwrap();
    assert!(core.session().is_none());

    // The file goes first, then the log that names it.
    let first = core.next_request().unwrap().unwrap();
    assert!(first.path.starts_with("/api/media/"));
    assert_eq!(first.path.rsplit_once('.').unwrap().1, "mov");
    assert_eq!(first.body, b"pretend video");
    let status = core.not_sent(first.item, "no signal".to_owned()).unwrap();
    assert_eq!(status.waiting, 2);
    assert_eq!(status.last_error.as_deref(), Some("no signal"));
    // Tried again, it is the same request.
    let again = core.next_request().unwrap().unwrap();
    assert_eq!(again, first);
    core.answered(again.item, 200, b"{}".to_vec()).unwrap();

    let log = core.next_request().unwrap().unwrap();
    assert_eq!(log.path, format!("/api/logs/{id}"));
    let body: Value = serde_json::from_slice(&log.body).unwrap();
    assert_eq!(body["saved_at"], "2030-02-25T18:02:00Z");
    assert_eq!(body["value"]["planned"], "plan-a");
    assert_eq!(
        body["value"]["exercises"][0]["sets"][0]["at"],
        "2030-02-25T18:01:00Z"
    );
    let status = core.answered(log.item, 200, b"{}".to_vec()).unwrap();
    assert_eq!(
        status,
        QueueStatus {
            waiting: 0,
            refused: 0,
            last_error: None
        }
    );
    assert!(core.next_request().unwrap().is_none());
    assert_eq!(
        std::fs::read_dir(dir.path().join("files")).unwrap().count(),
        0
    );
}

#[test]
fn a_refused_log_is_kept_with_its_problems_and_can_be_sent_again() {
    let dir = tempfile::tempdir().unwrap();
    let core = core(&dir);
    core.set_today(today(), START).unwrap();
    core.start_plan("plan-a".to_owned(), START, 0).unwrap();
    core.confirm_set(0, 0, START + MINUTE).unwrap();
    core.finish(START + 2 * MINUTE).unwrap();
    let request = core.next_request().unwrap().unwrap();
    let answer = json!({ "error": "invalid_input", "message": "the strength log was not kept",
                         "problems": ["exercises[0].exercise: bench is retired"] });
    let status = core
        .answered(request.item, 422, answer.to_string().into_bytes())
        .unwrap();
    assert_eq!((status.waiting, status.refused), (0, 1));
    assert!(core.next_request().unwrap().is_none());
    let queue = core.queue().unwrap();
    assert_eq!(
        queue[0].problems,
        ["exercises[0].exercise: bench is retired"]
    );
    core.retry(request.item).unwrap();
    assert_eq!(core.next_request().unwrap().unwrap().item, request.item);
}

#[test]
fn a_log_with_problems_is_not_finished() {
    let dir = tempfile::tempdir().unwrap();
    let core = core(&dir);
    core.set_today(today(), START).unwrap();
    core.start_plan("plan-a".to_owned(), START, 0).unwrap();
    let too_many = SetValues {
        weight: Some(40.0),
        reps: Some(10),
        rir: Some(9),
        hold_s: None,
        fatigue: None,
        kind: "working".to_owned(),
    };
    core.edit_set(0, 0, too_many).unwrap();
    core.confirm_set(0, 0, START + MINUTE).unwrap();
    let MobileError::Refused { problems, .. } = core.finish(START + 2 * MINUTE).unwrap_err() else {
        panic!("refused")
    };
    assert!(problems[0].contains("rir"), "{problems:?}");
    assert!(core.session().is_some());
}

#[test]
fn values_must_be_ones_the_formats_know() {
    let dir = tempfile::tempdir().unwrap();
    let core = core(&dir);
    assert!(
        core.start_empty("Extra".to_owned(), "yoga".to_owned(), START, 0)
            .is_err()
    );
    core.start_empty("Extra".to_owned(), "physio".to_owned(), START, 0)
        .unwrap();
    assert!(
        core.add_exercise("bench".to_owned()).is_err(),
        "no catalog yet"
    );
    core.set_today(today(), START).unwrap();
    let view = core.add_exercise("bench".to_owned()).unwrap();
    assert_eq!(view.exercises[0].sets[0].weight, Some(35.0));
    let odd = SetValues {
        weight: None,
        reps: None,
        rir: None,
        hold_s: None,
        fatigue: Some("very".to_owned()),
        kind: "working".to_owned(),
    };
    assert!(core.edit_set(0, 0, odd).is_err());
    assert!(
        core.attach(0, None, "/nowhere/notes.txt".to_owned())
            .is_err()
    );
    core.discard().unwrap();
    assert!(core.session().is_none());
}
