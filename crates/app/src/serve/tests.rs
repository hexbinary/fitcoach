//! The server's handlers, called directly: no network, no Tailscale. All
//! values are invented.

#![allow(clippy::unwrap_used)]

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use tower::ServiceExt as _;

use super::*;

const OWNER: &str = "athlete@example.com";

struct Server {
    _tmp: tempfile::TempDir,
    shared: Arc<Shared>,
}

impl Server {
    /// A data folder with two exercises and a plan for 4 March 2030.
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let folder = DataFolder::at(tmp.path().join("data")).unwrap();
        let shared = Shared::new(folder, OWNER.to_owned());
        let server = Self { _tmp: tmp, shared };
        server.enter(
            kind::SETTINGS,
            fitcoach_api::SETTINGS_ITEM,
            "2030-03-01T09:00:00Z",
            json!({ "format": 1, "by": "athlete", "weight_unit": "lb" }),
        );
        server.enter(
            kind::EXERCISE,
            "bench",
            "2030-03-01T10:00:00Z",
            json!({
                "format": 1, "by": "athlete", "name": "Dumbbell bench press", "mode": "reps",
                "load": "per_hand", "unilateral": false, "cues": ["Shoulders down"],
            }),
        );
        server.enter(
            kind::EXERCISE,
            "side-plank",
            "2030-03-01T10:00:01Z",
            json!({
                "format": 1, "by": "athlete", "name": "Side plank", "mode": "hold",
                "load": "none", "unilateral": true, "start_side": "right",
                "clinician": { "text": "Hold 20 seconds.", "who": "the physio", "date": "2030-01-05" },
            }),
        );
        for (id, date, name) in [
            ("plan-a", "2030-03-04", "Upper A"),
            ("plan-old", "2030-02-25", "Upper A"),
            ("plan-b", "2030-02-27", "Upper B"),
        ] {
            server.enter(
                kind::PLANNED_SESSION,
                id,
                "2030-03-01T10:00:02Z",
                json!({
                    "format": 1, "by": "claude", "date": date, "name": name,
                    "exercises": [{ "exercise": "bench", "sets": 2, "reps": 10, "weight": 40.0, "unit": "lb" }],
                }),
            );
        }
        server
    }

    fn enter(&self, item_kind: &'static str, id: &str, at: &str, value: Value) {
        enter::enter(
            &self.shared.folder,
            Entry {
                command: "test",
                kind: item_kind,
                id: Some(id.to_owned()),
                value,
                saved_at: at.parse().unwrap(),
                exists: Exists::Either,
                check: true,
            },
        )
        .unwrap();
    }

    async fn send(&self, request: Request<Body>) -> (StatusCode, Vec<u8>) {
        let response = router(self.shared.clone()).oneshot(request).await.unwrap();
        let status = response.status();
        (
            status,
            to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap()
                .to_vec(),
        )
    }

    async fn json(&self, request: Request<Body>) -> (StatusCode, Value) {
        let (status, bytes) = self.send(request).await;
        (status, serde_json::from_slice(&bytes).unwrap())
    }
}

fn get(uri: &str) -> Request<Body> {
    Request::get(uri)
        .header("host", "127.0.0.1:4747")
        .body(Body::empty())
        .unwrap()
}

fn put_json(uri: &str, value: &Value) -> Request<Body> {
    Request::put(uri)
        .header("host", "127.0.0.1:4747")
        .header("content-type", "application/json")
        .body(Body::from(value.to_string()))
        .unwrap()
}

fn log(saved_at: &str, reps: u32) -> Value {
    json!({
        "saved_at": saved_at,
        "value": {
            "format": 1, "by": "athlete", "utc_offset_s": -25200, "planned": "plan-a",
            "exercises": [{
                "exercise": "bench",
                "sets": [
                    { "at": "2030-03-04T18:05:00Z", "weight": 40.0, "unit": "lb", "reps": reps, "rir": 2 },
                    { "at": "2030-03-04T18:08:00Z", "weight": 40.0, "unit": "lb", "reps": 9, "rir": 1 },
                ],
            }],
        },
    })
}

fn run<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

#[test]
fn today_has_the_plan_recent_plans_and_the_catalog() {
    let server = Server::new();
    run(async {
        let (status, today) = server.json(get("/api/today?date=2030-03-04")).await;
        assert_eq!(status, StatusCode::OK, "{today}");
        assert_eq!(today["planned"].as_array().unwrap().len(), 1);
        assert_eq!(today["planned"][0]["id"], "plan-a");
        // One per name, newest first, never today's.
        let recent: Vec<&str> = today["recent"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["id"].as_str().unwrap())
            .collect();
        assert_eq!(recent, ["plan-b", "plan-old"]);
        assert_eq!(today["exercises"]["bench"]["cues"][0], "Shoulders down");
        assert_eq!(
            today["exercises"]["side-plank"]["clinician"]["text"],
            "Hold 20 seconds."
        );
        assert_eq!(today["exercises"]["bench"]["history"], json!([]));
    });
}

#[test]
fn a_log_sent_twice_is_kept_once_and_shows_as_history() {
    let server = Server::new();
    run(async {
        let first = log("2030-03-04T19:00:00Z", 10);
        let (status, answer) = server.json(put_json("/api/logs/log-1", &first)).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert_eq!(answer["outcome"], "new");
        let (_, again) = server.json(put_json("/api/logs/log-1", &first)).await;
        assert_eq!(again["outcome"], "unchanged");
        assert_eq!(again["records"]["strength_sessions"], 1);

        let (_, today) = server.json(get("/api/today?date=2030-03-05")).await;
        let history = &today["exercises"]["bench"]["history"];
        assert_eq!(history[0]["date"], "2030-03-04");
        assert_eq!(
            history[0]["lines"],
            json!(["40 lb × 10 @2", "40 lb × 9 @1"])
        );
        assert_eq!(history[0]["sets"][0]["weight"], 40.0);
        assert_eq!(history[0]["sets"][0]["reps"], 10);
    });
}

#[test]
fn an_older_version_arriving_late_does_not_win() {
    let server = Server::new();
    run(async {
        let newer = log("2030-03-04T19:10:00Z", 12);
        let older = log("2030-03-04T19:00:00Z", 10);
        server.json(put_json("/api/logs/log-1", &newer)).await;
        let (status, answer) = server.json(put_json("/api/logs/log-1", &older)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(answer["current"], false);
        let (_, today) = server.json(get("/api/today?date=2030-03-05")).await;
        assert_eq!(
            today["exercises"]["bench"]["history"][0]["lines"][0],
            "40 lb × 12 @2"
        );
    });
}

#[test]
fn a_log_with_problems_is_refused_whole() {
    let server = Server::new();
    run(async {
        let mut bad = log("2030-03-04T19:00:00Z", 10);
        bad["value"]["exercises"][0]["exercise"] = json!("nothing-like-it");
        let (status, answer) = server.json(put_json("/api/logs/log-1", &bad)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(answer["error"], "invalid_input");
        assert!(
            answer["problems"][0]
                .as_str()
                .unwrap()
                .contains("nothing-like-it")
        );
        let (status, answer) = server
            .json(put_json("/api/logs/log-1", &json!({ "value": {} })))
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{answer}");
    });
}

#[test]
fn only_the_owner_and_this_computer_get_in() {
    let server = Server::new();
    let with = |pairs: &[(&str, &str)]| {
        let mut request = Request::get("/api/health");
        for (name, value) in pairs {
            request = request.header(*name, *value);
        }
        request.body(Body::empty()).unwrap()
    };
    run(async {
        let ts = ("host", "mac.example.ts.net");
        let local = ("host", "localhost:4747");
        let cases = [
            (vec![local], StatusCode::OK),
            (vec![ts, ("tailscale-user-login", OWNER)], StatusCode::OK),
            (
                vec![ts, ("tailscale-user-login", "someone@example.com")],
                StatusCode::FORBIDDEN,
            ),
            (
                vec![ts, ("x-forwarded-for", "100.64.0.9")],
                StatusCode::FORBIDDEN,
            ),
            (
                vec![
                    ts,
                    ("tailscale-user-login", OWNER),
                    ("tailscale-funnel-request", "?1"),
                ],
                StatusCode::FORBIDDEN,
            ),
            (
                vec![("host", "attacker.example.com")],
                StatusCode::FORBIDDEN,
            ),
            (vec![], StatusCode::FORBIDDEN),
        ];
        for (headers, expected) in cases {
            let (status, _) = server.send(with(&headers)).await;
            assert_eq!(status, expected, "{headers:?}");
        }
    });
}

#[test]
fn a_video_is_kept_only_when_its_checksum_matches() {
    let server = Server::new();
    let bytes = b"not really a video".to_vec();
    let hash = hex(&Sha256::digest(&bytes));
    let put = |name: &str| {
        Request::put(format!("/api/media/{name}"))
            .header("host", "localhost")
            .body(Body::from(bytes.clone()))
            .unwrap()
    };
    run(async {
        let wrong = format!("{}.mov", "0".repeat(64));
        let (status, _) = server.json(put(&wrong)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        let (status, answer) = server.json(put(&format!("{hash}.mov"))).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert_eq!(answer["id"], hash);
        let (status, back) = server.send(get(&format!("/api/media/{hash}.mov"))).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(back, bytes);
        let (status, _) = server.json(get("/api/media/..%2Fraw.db")).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    });
}

#[test]
fn a_document_is_not_given_out() {
    let server = Server::new();
    let folder = &server.shared.folder;
    let file = folder.path().join("report.pdf");
    std::fs::write(&file, b"a report").unwrap();
    let stored = MediaStore::of(folder).put(&file, "pdf").unwrap();
    run(async {
        let name = format!("/api/media/{}.pdf", stored.hash);
        let (status, _) = server.json(get(&name)).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    });
}

fn page_text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[test]
fn the_pages_show_sessions_history_and_plans() {
    let server = Server::new();
    run(async {
        let mut sent = log("2030-03-04T19:00:00Z", 10);
        sent["value"]["notes"] = json!("Felt <b>strong</b> & steady");
        let (status, answer) = server.json(put_json("/api/logs/log-1", &sent)).await;
        assert_eq!(status, StatusCode::OK, "{answer}");

        let response = router(server.shared.clone())
            .oneshot(get("/"))
            .await
            .unwrap();
        let policy = response.headers()[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap()
            .to_owned();
        assert!(policy.contains("script-src 'none'"), "{policy}");
        let sessions = page_text(&to_bytes(response.into_body(), usize::MAX).await.unwrap());
        assert!(sessions.contains("4 Mar 2030"), "{sessions}");
        assert!(sessions.contains("Upper A"));
        assert!(sessions.contains("40 lb × 10 @2"));
        assert!(sessions.contains(r#"href="/exercises/bench""#));
        // What was typed is shown as text, never as markup.
        assert!(
            sessions.contains("Felt &#60;b&#62;strong&#60;/b&#62; &#38; steady"),
            "{sessions}"
        );

        let (status, bytes) = server.send(get("/exercises")).await;
        let catalog = page_text(&bytes);
        assert_eq!(status, StatusCode::OK, "{catalog}");
        assert!(catalog.contains("Dumbbell bench press"));
        assert!(catalog.contains("Side plank"));
        assert!(catalog.contains("Not done yet"));

        let (_, bytes) = server.send(get("/exercises/bench")).await;
        let bench = page_text(&bytes);
        assert!(bench.contains("Shoulders down"));
        assert!(bench.contains("40 lb × 9 @1"));
        let (_, bytes) = server.send(get("/exercises/side-plank")).await;
        let side_plank = page_text(&bytes);
        assert!(side_plank.contains("Hold 20 seconds."));
        assert!(side_plank.contains("Not done yet"));

        let (status, bytes) = server.send(get("/plans")).await;
        let plans = page_text(&bytes);
        assert_eq!(status, StatusCode::OK, "{plans}");
        assert!(plans.contains("2 × 10 at 40 lb"));
        assert!(plans.contains("logged Mon 4 Mar 2030"), "{plans}");

        let (status, bytes) = server.send(get("/style.css")).await;
        assert_eq!(status, StatusCode::OK);
        assert!(page_text(&bytes).contains(".session"));
    });
}

#[test]
fn a_page_that_cannot_be_drawn_says_why() {
    let server = Server::new();
    run(async {
        let (status, bytes) = server.send(get("/exercises/nothing-like-it")).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert!(page_text(&bytes).contains("there is no exercise nothing-like-it"));

        let tmp = tempfile::tempdir().unwrap();
        let empty = Shared::new(
            DataFolder::at(tmp.path().join("data")).unwrap(),
            OWNER.to_owned(),
        );
        for uri in ["/", "/exercises", "/plans"] {
            let response = router(empty.clone()).oneshot(get(uri)).await.unwrap();
            assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY, "{uri}");
        }
    });
}

#[test]
fn the_pages_are_for_the_owner_only() {
    let server = Server::new();
    run(async {
        let request = Request::get("/")
            .header("host", "mac.example.ts.net")
            .header("tailscale-user-login", "someone@example.com")
            .body(Body::empty())
            .unwrap();
        let (status, _) = server.send(request).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    });
}

#[test]
fn the_theme_switch_is_kept_in_a_cookie_and_goes_back() {
    let server = Server::new();
    let switch = |choice: &str, referer: &str| {
        Request::get(format!("/theme/{choice}"))
            .header("host", "localhost:4747")
            .header("referer", referer)
            .body(Body::empty())
            .unwrap()
    };
    run(async {
        let response = router(server.shared.clone())
            .oneshot(switch("dark", "http://localhost:4747/exercises/bench"))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(response.headers()[header::LOCATION], "/exercises/bench");
        let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
        assert!(cookie.starts_with("theme=dark;"), "{cookie}");

        let request = Request::get("/plans")
            .header("host", "localhost:4747")
            .header("cookie", "other=1; theme=dark")
            .body(Body::empty())
            .unwrap();
        let (_, bytes) = server.send(request).await;
        assert!(page_text(&bytes).contains(r#"<html lang="en" data-theme="dark">"#));
        let (_, bytes) = server.send(get("/plans")).await;
        assert!(page_text(&bytes).contains(r#"<html lang="en">"#));

        // Going back never leaves this server.
        let response = router(server.shared.clone())
            .oneshot(switch(
                "auto",
                "http://elsewhere.example.com//evil.example.com/x",
            ))
            .await
            .unwrap();
        assert_eq!(response.headers()[header::LOCATION], "/");
        assert!(
            response.headers()[header::SET_COOKIE]
                .to_str()
                .unwrap()
                .contains("Max-Age=0")
        );
        let (status, _) = server.send(switch("purple", "")).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    });
}

#[test]
fn a_suggested_weight_reaches_the_phone_and_the_page() {
    let server = Server::new();
    run(async {
        let (status, _) = server
            .json(put_json(
                "/api/logs/log-1",
                &log("2030-03-04T19:00:00Z", 10),
            ))
            .await;
        assert_eq!(status, StatusCode::OK);
        let next = async |date: &str| {
            let (_, today) = server.json(get(&format!("/api/today?date={date}"))).await;
            // Never inside the exercise: older installs refuse that.
            assert_eq!(today["exercises"]["bench"].get("next"), None);
            today["next"].clone()
        };
        // Nine of ten planned reps on the last set.
        let after = next("2030-03-06").await;
        let text = after["bench"].as_str().unwrap();
        assert!(text.starts_with("Suggested: stay at 40 lb."), "{text}");
        assert_eq!(after.get("side-plank"), None);
        // Not from a session still to come, and not after a long break.
        assert_eq!(next("2030-03-03").await, json!({}));
        let late = next("2030-05-04").await;
        assert!(
            late["bench"]
                .as_str()
                .unwrap()
                .starts_with("No suggested weight")
        );

        let mut full = log("2030-03-04T19:05:00Z", 10);
        full["value"]["exercises"][0]["sets"][1]["reps"] = json!(10);
        server.json(put_json("/api/logs/log-1", &full)).await;
        let after = next("2030-03-06").await;
        assert!(
            after["bench"]
                .as_str()
                .unwrap()
                .starts_with("Suggested: 45 lb.")
        );

        let today: Date = "2030-03-06".parse().unwrap();
        let page = pages::exercise(&server.shared.folder, "bench", today).unwrap();
        assert!(page.contains("Suggested: 45 lb."), "{page}");
        assert!(page.contains("The plan decides"));
        assert!(!page.contains("<svg"), "one session is not a line");
        let mut earlier = log("2030-02-25T19:00:00Z", 10);
        for (at, set) in ["2030-02-25T18:05:00Z", "2030-02-25T18:08:00Z"]
            .iter()
            .zip(0..)
        {
            let set: usize = set;
            earlier["value"]["exercises"][0]["sets"][set]["at"] = json!(at);
            earlier["value"]["exercises"][0]["sets"][set]["weight"] = json!(35.0);
        }
        let (status, answer) = server.json(put_json("/api/logs/log-0", &earlier)).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        let page = pages::exercise(&server.shared.folder, "bench", today).unwrap();
        assert!(
            page.contains("<title>Mon 25 Feb 2030: 35 lb</title>"),
            "{page}"
        );

        let listed = crate::progress::list(&server.shared.folder, today).unwrap();
        assert_eq!(listed["exercises"][0]["next"], "raise");
        assert_eq!(listed["exercises"][0]["weight"], 45.0);
        assert_eq!(listed["exercises"].as_array().unwrap().len(), 1);
    });
}
