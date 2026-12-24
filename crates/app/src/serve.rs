//! `fitcoach serve`: the one way in for the phone and the browser
//! (ADR-0005). It listens on this computer only; `tailscale serve` brings
//! the owner's devices to it. Every answer is the same JSON the commands
//! give, and every write goes through the same checks.

use std::fmt::Write as _;
use std::io::Write as _;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, put};
use fitcoach_api::{By, kind};
use fitcoach_core::check;
use fitcoach_store::{DataFolder, MediaStore, RawStore, Source};
use jiff::Timestamp;
use jiff::civil::Date;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use crate::enter::{self, Entry, Exists};
use crate::fail::AppError;
use crate::{media, pages, phone, rebuild, sync};

/// The port, unless another is asked for.
pub(crate) const PORT: u16 = 4747;
/// The largest file the phone may send: a few minutes of video.
const MOST_BYTES: usize = 512 * 1024 * 1024;
/// The largest JSON the phone may send.
const MOST_JSON: usize = 1024 * 1024;

/// What every request shares.
#[derive(Debug)]
pub(crate) struct Shared {
    folder: DataFolder,
    /// The owner's Tailscale login.
    owner: String,
    /// One write at a time: each rebuilds the records.
    writes: Mutex<()>,
}

impl Shared {
    pub(crate) fn new(folder: DataFolder, owner: String) -> Arc<Self> {
        Arc::new(Self {
            folder,
            owner,
            writes: Mutex::new(()),
        })
    }
}

/// Listens until the process is stopped.
pub(crate) fn run(shared: Arc<Shared>, port: u16) -> Result<(), AppError> {
    if shared.owner.trim().is_empty() || !shared.owner.contains('@') {
        return Err(AppError::invalid(
            "--owner is the Tailscale login of the person whose data this is, such as you@example.com",
        ));
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .build()
        .map_err(|err| AppError::internal(format!("starting: {err}")))?;
    runtime.block_on(async move {
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let listener = tokio::net::TcpListener::bind(address)
            .await
            .map_err(|err| AppError::invalid(format!("listening on {address}: {err}")))?;
        let started = json!({
            "listening": address.to_string(),
            "data_folder": shared.folder.path().display().to_string(),
        });
        // Said once, so a person or launchd's log knows it is up.
        let _ = writeln!(std::io::stdout().lock(), "{started}");
        axum::serve(listener, router(shared))
            .await
            .map_err(|err| AppError::internal(format!("serving: {err}")))
    })
}

/// Every route, behind the owner check.
pub(crate) fn router(shared: Arc<Shared>) -> Router {
    Router::new()
        .route("/", get(sessions_page))
        .route("/exercises", get(exercises_page))
        .route("/exercises/{id}", get(exercise_page))
        .route("/plans", get(plans_page))
        .route("/style.css", get(style))
        .route("/theme/{choice}", get(theme))
        .route("/api/health", get(health))
        .route("/api/today", get(today))
        .route("/api/logs/{id}", put(log))
        .route("/api/plans/{id}", put(plan))
        .route(
            "/api/media/{name}",
            get(file)
                .put(add_file)
                .layer(DefaultBodyLimit::max(MOST_BYTES)),
        )
        .layer(DefaultBodyLimit::max(MOST_JSON))
        .layer(middleware::from_fn_with_state(shared.clone(), owner_only))
        .with_state(shared)
}

/// Lets in the owner over Tailscale, and this computer directly. Anything
/// else is refused before it reaches a handler.
async fn owner_only(State(shared): State<Arc<Shared>>, request: Request, next: Next) -> Response {
    match allowed(request.headers(), &shared.owner) {
        Ok(()) => next.run(request).await,
        Err(why) => answer(
            StatusCode::FORBIDDEN,
            &json!({ "error": "forbidden", "message": why }),
        ),
    }
}

fn allowed(headers: &HeaderMap, owner: &str) -> Result<(), &'static str> {
    let text = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    // A page on another site can point its own name at this computer; the
    // name it asked for gives it away.
    let host = text("host").unwrap_or_default();
    let name = host.rsplit_once(':').map_or(host, |(name, _)| name);
    if !(matches!(name, "localhost" | "127.0.0.1" | "[::1]") || name.ends_with(".ts.net")) {
        return Err("not a name this server answers to");
    }
    if headers.contains_key("tailscale-funnel-request") {
        return Err("never from the internet: Tailscale Funnel must stay off");
    }
    match text("tailscale-user-login") {
        Some(login) if login == owner => Ok(()),
        Some(_) => Err("only the owner's devices"),
        // Through a proxy without a login: a tagged device, or not Tailscale.
        None if headers.contains_key("x-forwarded-for") => Err("only the owner's devices"),
        None => Ok(()),
    }
}

/// A version sent by the phone: when it was saved there, and the value.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sent {
    saved_at: Timestamp,
    value: Value,
}

#[derive(Debug, Deserialize)]
struct Day {
    date: Option<Date>,
}

#[derive(Debug, Deserialize)]
struct Shown {
    shown: Option<u32>,
}

#[derive(Debug, Deserialize)]
struct Taken {
    taken_at: Option<Timestamp>,
}

async fn health(State(shared): State<Arc<Shared>>) -> Response {
    blocking(move || {
        let raw = RawStore::open_existing(&shared.folder)?;
        Ok(json!({
            "version": env!("CARGO_PKG_VERSION"),
            "raw_version": raw.as_ref().map(RawStore::version),
            "records": rebuild::last(&shared.folder, raw.as_ref())?,
            "last_sync": sync::last(&shared.folder),
        }))
    })
    .await
}

async fn today(State(shared): State<Arc<Shared>>, Query(day): Query<Day>) -> Response {
    let date = day
        .date
        .unwrap_or_else(|| jiff::ZonedDateTime::now().date());
    blocking(move || phone::today(&shared.folder, date)).await
}

async fn sessions_page(
    State(shared): State<Arc<Shared>>,
    Query(asked): Query<Shown>,
    headers: HeaderMap,
) -> Response {
    let now = jiff::ZonedDateTime::now();
    page(&headers, move || {
        pages::sessions(&shared.folder, asked.shown, &now)
    })
    .await
}

async fn exercises_page(State(shared): State<Arc<Shared>>, headers: HeaderMap) -> Response {
    page(&headers, move || pages::exercises(&shared.folder)).await
}

async fn exercise_page(
    State(shared): State<Arc<Shared>>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let today = jiff::ZonedDateTime::now().date();
    page(&headers, move || {
        pages::exercise(&shared.folder, &id, today)
    })
    .await
}

async fn plans_page(State(shared): State<Arc<Shared>>, headers: HeaderMap) -> Response {
    let today = jiff::ZonedDateTime::now().date();
    page(&headers, move || pages::plans(&shared.folder, today)).await
}

/// Keeps the light or dark choice in a cookie, or forgets it for `auto`,
/// and goes back to the page the switch was on.
async fn theme(Path(choice): Path<String>, headers: HeaderMap) -> Response {
    let cookie = match choice.as_str() {
        "light" | "dark" => {
            format!("{THEME}={choice}; Path=/; Max-Age=31536000; SameSite=Lax; HttpOnly")
        }
        "auto" => format!("{THEME}=; Path=/; Max-Age=0; SameSite=Lax; HttpOnly"),
        _ => return failed(&AppError::invalid("the theme is auto, light or dark")),
    };
    let back = headers
        .get(header::REFERER)
        .and_then(|v| v.to_str().ok())
        .and_then(path_of)
        .unwrap_or_else(|| "/".to_owned());
    (
        StatusCode::SEE_OTHER,
        [(header::LOCATION, back), (header::SET_COOKIE, cookie)],
    )
        .into_response()
}

/// The cookie that keeps the theme.
const THEME: &str = "theme";

/// The page's path in a referring URL, so going back never leaves this
/// server.
fn path_of(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let path = &rest[rest.find('/')?..];
    (!path.starts_with("//")).then(|| path.to_owned())
}

/// The light or dark choice kept in the cookie, if any.
fn theme_of(headers: &HeaderMap) -> Option<&'static str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == THEME)
        .and_then(|(_, value)| match value {
            "light" => Some("light"),
            "dark" => Some("dark"),
            _ => None,
        })
}

async fn style() -> Response {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        pages::STYLE,
    )
        .into_response()
}

async fn log(State(shared): State<Arc<Shared>>, Path(id): Path<String>, body: Bytes) -> Response {
    entered(shared, "serve log", kind::STRENGTH_LOG, id, body).await
}

async fn plan(State(shared): State<Arc<Shared>>, Path(id): Path<String>, body: Bytes) -> Response {
    entered(shared, "serve plan", kind::PLANNED_SESSION, id, body).await
}

/// Keeps a log or a plan the phone sent. Sending it again is harmless: the
/// answer says `unchanged`.
async fn entered(
    shared: Arc<Shared>,
    command: &'static str,
    item_kind: &'static str,
    id: String,
    body: Bytes,
) -> Response {
    blocking(move || {
        let sent: Sent = serde_json::from_slice(&body)
            .map_err(|err| AppError::invalid(format!("not a version: {err}")))?;
        let _one = shared
            .writes
            .lock()
            .map_err(|_| AppError::internal("a write failed"))?;
        enter::enter(
            &shared.folder,
            Entry {
                command,
                kind: item_kind,
                id: Some(id),
                value: sent.value,
                saved_at: sent.saved_at,
                exists: Exists::Either,
                check: true,
            },
        )
    })
    .await
}

/// Keeps an image or video the phone made, named `<sha256>.<ext>`. The
/// checksum must match, so a file cut short is never kept.
async fn add_file(
    State(shared): State<Arc<Shared>>,
    Path(name): Path<String>,
    Query(taken): Query<Taken>,
    body: Bytes,
) -> Response {
    blocking(move || {
        let (hash, ext) = media_name(&name)?;
        let digest = Sha256::digest(&body);
        let actual = hex(&digest);
        if actual != hash {
            return Err(AppError::invalid(
                "the file's checksum does not match its name: send it again",
            ));
        }
        let _one = shared
            .writes
            .lock()
            .map_err(|_| AppError::internal("a write failed"))?;
        shared.folder.create()?;
        let incoming = shared.folder.path().join("incoming");
        std::fs::create_dir_all(&incoming)
            .map_err(|err| AppError::internal(format!("{}: {err}", incoming.display())))?;
        let path = incoming.join(format!("{hash}.{ext}"));
        std::fs::write(&path, &body)
            .map_err(|err| AppError::internal(format!("{}: {err}", path.display())))?;
        let added = media::Added {
            by: By::Athlete,
            taken_at: taken.taken_at,
            saved_at: Timestamp::now(),
        };
        let result = media::add(
            &shared.folder,
            &path,
            false,
            media::Credits::default(),
            added,
        );
        let _ = std::fs::remove_file(&path);
        result
    })
    .await
}

/// Gives back a stored file.
async fn file(State(shared): State<Arc<Shared>>, Path(name): Path<String>) -> Response {
    let found = tokio::task::spawn_blocking(move || {
        let (hash, ext) = media_name(&name)?;
        // Documents are kept next to images and videos, and are not shown
        // here (ADR-0010 §7).
        let known = match RawStore::open_existing(&shared.folder)? {
            Some(raw) => raw.latest(Source::Entered, kind::MEDIA, hash)?.is_some(),
            None => false,
        };
        if !known {
            return Err(AppError::invalid(format!("there is no file {name}")));
        }
        let path = MediaStore::of(&shared.folder)
            .path(hash, ext)
            .map_err(|err| AppError::invalid(err.to_string()))?;
        let bytes = std::fs::read(&path)
            .map_err(|_| AppError::invalid(format!("there is no file {name}")))?;
        Ok::<_, AppError>((content_type(ext), bytes))
    })
    .await;
    match found {
        Ok(Ok((kind, bytes))) => ([(header::CONTENT_TYPE, kind)], bytes).into_response(),
        Ok(Err(err)) => failed(&err),
        Err(err) => failed(&AppError::internal(err.to_string())),
    }
}

/// Bytes in lowercase hex.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// `<sha256>.<ext>`, checked.
fn media_name(name: &str) -> Result<(&str, &str), AppError> {
    match name.split_once('.') {
        Some((hash, ext))
            if check::checksum(hash)
                && !ext.is_empty()
                && ext
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()) =>
        {
            Ok((hash, ext))
        }
        _ => Err(AppError::invalid(
            "a file is named by its SHA-256 and extension, such as <64 hex>.mov",
        )),
    }
}

fn content_type(ext: &str) -> &'static str {
    match ext {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "heic" => "image/heic",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        _ => "application/octet-stream",
    }
}

/// Runs work that reads or writes the data folder off the async thread.
async fn blocking<F>(work: F) -> Response
where
    F: FnOnce() -> Result<Value, AppError> + Send + 'static,
{
    match tokio::task::spawn_blocking(work).await {
        Ok(Ok(value)) => answer(StatusCode::OK, &value),
        Ok(Err(err)) => failed(&err),
        Err(err) => failed(&AppError::internal(err.to_string())),
    }
}

/// Draws a page off the async thread. The pages load nothing from
/// elsewhere and run no scripts, and no other site may frame them.
async fn page<F>(headers: &HeaderMap, work: F) -> Response
where
    F: FnOnce() -> Result<String, AppError> + Send + 'static,
{
    let theme = theme_of(headers);
    let (status, html) = match tokio::task::spawn_blocking(work).await {
        Ok(Ok(html)) => (StatusCode::OK, html),
        Ok(Err(err)) => (status_of(&err), pages::problem(err.message())),
        Err(err) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            pages::problem(&err.to_string()),
        ),
    };
    (
        status,
        [(
            header::CONTENT_SECURITY_POLICY,
            "default-src 'self'; script-src 'none'; frame-ancestors 'none'",
        )],
        Html(pages::themed(html, theme)),
    )
        .into_response()
}

fn status_of(err: &AppError) -> StatusCode {
    if err.is_internal() {
        StatusCode::INTERNAL_SERVER_ERROR
    } else {
        StatusCode::UNPROCESSABLE_ENTITY
    }
}

fn failed(err: &AppError) -> Response {
    answer(status_of(err), &err.object())
}

fn answer(status: StatusCode, value: &Value) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, "application/json")],
        value.to_string(),
    )
        .into_response()
}

#[cfg(test)]
mod tests;
