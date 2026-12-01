//! The file routes: media under the file root, uploads with progress, folder creation and
//! one-time download links. The core's guard already demands the token (and the page's Origin
//! when the browser sends one) on `/files/` and `/api/`.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Body;
use axum::extract::{Path as UrlPath, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use futures::StreamExt;
use skyde_core::Host;
use skyde_core::error::Error;
use skyde_core::protocol::events::Upload;
use skyde_core::protocol::{Target, TargetKind};
use tokio::io::AsyncWriteExt;
use tokio_util::io::ReaderStream;
use tower_http::services::ServeFile;

use crate::local::real_path;
use crate::remote::{self, Refused};
use crate::scratch::{Scratch, nonce};
use crate::state::{self, Files};
use crate::types::{MAX_NAME, MAX_REL, XFER_CAP, is_media_file};
use skyde_core::shared::Link;

/// Seconds a dragged-out download link stays valid.
const LINK_TTL: Duration = Duration::from_secs(60);

type Params = Query<HashMap<String, String>>;

/// A one-time download: the host's target, the file's path there, and when the link expires.
pub struct DownloadLink {
    target: Target,
    path: String,
    expiry: Instant,
}

/// A text answer with `status`.
fn say(status: StatusCode, text: impl Into<String>) -> Response {
    (status, text.into()).into_response()
}

/// The transport target of a request: the SSH alias in `?host=`, or this Mac when absent.
fn request_target(query: &HashMap<String, String>) -> Target {
    match query.get("host").filter(|h| !h.is_empty()) {
        Some(alias) => Target {
            kind: TargetKind::Ssh,
            host: Some(alias.clone()),
            ..Target::default()
        },
        None => Target::default(),
    }
}

/// True for a path component that must not be created on a host: empty, `.`, `..`, a control
/// character, or too long.
fn unsafe_part(part: &str) -> bool {
    matches!(part, "" | "." | "..")
        || part.chars().any(|c| c.is_control() && (c as u32) < 0x20)
        || part.chars().count() > MAX_NAME
}

fn unsafe_rel(rel: &str) -> bool {
    rel.split('/').any(unsafe_part)
}

/// The routes of this part.
pub fn routes(files: &Arc<Files>) -> Router<Arc<Host>> {
    let upload_files = Arc::clone(files);
    let link_files = Arc::clone(files);
    let take_files = Arc::clone(files);
    Router::new()
        .route(
            "/files/{*p}",
            get(
                move |State(host): State<Arc<Host>>, UrlPath(p): UrlPath<String>, req: Request| {
                    root_file(host, p, req)
                },
            ),
        )
        .route("/api/mkdir", post(mkdir))
        .route(
            "/api/upload",
            post(
                move |State(host): State<Arc<Host>>, q: Params, body: Body| {
                    upload(Arc::clone(&upload_files), host, q, body)
                },
            ),
        )
        .route(
            "/api/download",
            post(move |q: Params, headers: HeaderMap| {
                let answer = download_link(&link_files, &q.0, &headers);
                async move { answer }
            }),
        )
        .route(
            "/dl/{nonce}",
            get(
                move |State(host): State<Arc<Host>>, UrlPath(n): UrlPath<String>, h: HeaderMap| {
                    download(Arc::clone(&take_files), host, n, h)
                },
            ),
        )
}

/// `GET /files/<path>`: a media file under the file root. The root changes when another folder
/// is opened, so this is not a static route.
async fn root_file(host: Arc<Host>, path: String, request: Request) -> Response {
    let not_found = || StatusCode::NOT_FOUND.into_response();
    let Ok(root) = state::root_folder(&host) else {
        return not_found();
    };
    let full = real_path(&root.join(&path));
    if !is_media_file(&path) || !full.starts_with(&root) || !full.is_file() {
        return not_found();
    }
    let Some(etag) = entity_tag(&full) else {
        return not_found();
    };
    let unchanged = request
        .headers()
        .get(header::IF_NONE_MATCH)
        .is_some_and(|offered| offered.as_bytes() == etag.as_bytes());
    let mut response = if unchanged {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        match ServeFile::new(full).try_call(request).await {
            Ok(response) => response.into_response(),
            Err(_) => return not_found(),
        }
    };
    response.headers_mut().insert(header::ETAG, etag);
    response
}

/// The entity tag of a file: its modification time (ns) and size in hex, so a changed file
/// never matches a cached copy.
fn entity_tag(path: &Path) -> Option<HeaderValue> {
    let stat = std::fs::metadata(path).ok()?;
    let nanos = stat
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    HeaderValue::from_str(&format!("\"{nanos:x}-{:x}\"", stat.len())).ok()
}

/// `POST /api/mkdir?dir=<abs>&rel=<sub/folders>[&host=]`: create folders on the host (a dropped
/// empty folder).
async fn mkdir(State(host): State<Arc<Host>>, Query(query): Params) -> Response {
    let (folder, rel) = (
        query.get("dir").map_or("", String::as_str),
        query.get("rel").map_or("", String::as_str),
    );
    if !folder.starts_with('/') || rel.is_empty() || unsafe_rel(rel) {
        return say(
            StatusCode::BAD_REQUEST,
            format!(
                "dir must be an absolute path and rel a folder path without empty, '.', '..' or \
                 control-character parts of at most {MAX_NAME} characters; got dir={folder:?}, rel={rel:?}"
            ),
        );
    }
    let target = request_target(&query);
    let made = match Link::open(&host, &target).await {
        Ok(link) => {
            let made = remote::mkdir(link.transport(), folder, rel).await;
            link.release().await;
            made
        }
        Err(error) => Err(Refused::Other(error)),
    };
    match made {
        Ok(()) => axum::Json(serde_json::json!({"ok": true})).into_response(),
        Err(refused) => refusal(refused, ""),
    }
}

/// Stream the request body into `into`; its size, or a refusal when it passes the transfer cap.
async fn receive(body: Body, into: &Path) -> Result<u64, (StatusCode, String)> {
    let mut file = tokio::fs::File::create(into)
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
    let (mut size, mut stream) = (0u64, body.into_data_stream());
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
        size += chunk.len() as u64;
        if size > XFER_CAP {
            return Err((
                StatusCode::PAYLOAD_TOO_LARGE,
                "the file is over the transfer limit".into(),
            ));
        }
        file.write_all(&chunk)
            .await
            .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
    }
    file.flush()
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
    Ok(size)
}

/// `POST /api/upload?dir=<abs>&name=<file>[&rel=][&host=<alias>][&overwrite=1]`: stream the body
/// to a temporary file, then copy it to the host, reporting progress to the pages.
async fn upload(files: Arc<Files>, host: Arc<Host>, Query(query): Params, body: Body) -> Response {
    let _ = files; // the routes share one state; an upload keeps nothing in it
    let get = |key: &str| query.get(key).map_or("", String::as_str);
    let (folder, name, rel) = (get("dir"), get("name"), get("rel"));
    if !folder.starts_with('/')
        || name.is_empty()
        || name == "."
        || name == ".."
        || name.chars().count() > MAX_NAME
        || name.chars().any(|c| c == '/' || (c as u32) < 0x20)
    {
        return say(
            StatusCode::BAD_REQUEST,
            format!(
                "dir must be an absolute path and name a file name without '/' or control \
                 characters, not '.' or '..', at most {MAX_NAME} characters; got dir={folder:?}, name={name:?}"
            ),
        );
    }
    if (!rel.is_empty() && unsafe_rel(rel)) || rel.chars().count() > MAX_REL {
        return say(
            StatusCode::BAD_REQUEST,
            format!(
                "rel must be a folder path of at most {MAX_REL} characters without empty, '.', \
                 '..' or control-character parts; got {rel:?}"
            ),
        );
    }
    let Ok(scratch) = Scratch::new(&host.config) else {
        return say(StatusCode::BAD_GATEWAY, "cannot make the transfer folder");
    };
    if std::fs::create_dir_all(&scratch.0).is_err() {
        return say(StatusCode::BAD_GATEWAY, "cannot make the transfer folder");
    }
    let local = scratch.0.join("up");
    let size = match receive(body, &local).await {
        Ok(size) => size,
        Err((status, text)) => return say(status, text),
    };
    let target = request_target(&query);
    let progress = |sent: u64, total: u64| {
        host.send(&Upload {
            name: name.to_owned(),
            sent,
            total,
        });
    };
    let overwrite = get("overwrite") == "1";
    let done = match Link::open(&host, &target).await {
        Ok(link) => {
            let done = remote::upload(
                link.transport(),
                folder,
                rel,
                name,
                &local,
                overwrite,
                &progress,
            )
            .await;
            link.release().await;
            done
        }
        Err(error) => Err(Refused::Other(error)),
    };
    match done {
        Ok(()) => axum::Json(serde_json::json!({"ok": true, "size": size})).into_response(),
        Err(refused) => refusal(refused, name),
    }
}

/// The answer for a refused transfer: 409 for an existing file, 404 for a missing one, else 502.
fn refusal(refused: Refused, name: &str) -> Response {
    match refused {
        Refused::Exists => say(StatusCode::CONFLICT, format!("{name} exists")),
        Refused::Missing(text) => say(StatusCode::NOT_FOUND, text),
        Refused::Other(error) => say(StatusCode::BAD_GATEWAY, text_of(&error)),
    }
}

fn text_of(error: &Error) -> String {
    let text = error.to_string();
    if text.is_empty() {
        "transfer failed".into()
    } else {
        text
    }
}

/// `POST /api/download?path=<abs>[&host=<alias>]` (the page's Origin required): a one-time link
/// `/dl/<nonce>`, valid for a minute. A GET is answered 405 by the router: this route is POST only.
fn download_link(files: &Files, query: &HashMap<String, String>, headers: &HeaderMap) -> Response {
    if !headers.contains_key(header::ORIGIN) {
        return say(StatusCode::FORBIDDEN, "origin required");
    }
    let path = query.get("path").map_or("", String::as_str);
    if !path.starts_with('/') {
        return say(
            StatusCode::BAD_REQUEST,
            format!("path must be an absolute file path starting with '/'; got {path:?}"),
        );
    }
    let now = Instant::now();
    let nonce = nonce();
    let mut links = files
        .links
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    links.retain(|_, link| link.expiry >= now); // expired links are dropped lazily
    links.insert(
        nonce.clone(),
        DownloadLink {
            target: request_target(query),
            path: path.to_owned(),
            expiry: now + LINK_TTL,
        },
    );
    axum::Json(serde_json::json!({"url": format!("/dl/{nonce}")})).into_response()
}

/// `GET /dl/<nonce>`: pull the file from the host and stream it as an attachment. The link
/// works once and the main token is not involved.
async fn download(
    files: Arc<Files>,
    host: Arc<Host>,
    nonce: String,
    headers: HeaderMap,
) -> Response {
    let name = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    if !matches!(name.split(':').next(), Some("127.0.0.1" | "localhost")) {
        return say(StatusCode::FORBIDDEN, "bad origin");
    }
    let link = files
        .links
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&nonce);
    let Some(link) = link.filter(|l| l.expiry >= Instant::now()) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let basename = link.path.rsplit('/').next().unwrap_or("").to_owned();
    if matches!(basename.as_str(), "" | "." | "..") {
        return say(
            StatusCode::NOT_FOUND,
            format!("file not found on the host: {}", link.path),
        );
    }
    let Ok(scratch) = Scratch::new(&host.config) else {
        return say(StatusCode::BAD_GATEWAY, "cannot make the transfer folder");
    };
    if std::fs::create_dir_all(&scratch.0).is_err() {
        return say(StatusCode::BAD_GATEWAY, "cannot make the transfer folder");
    }
    let local = scratch.0.join(&basename);
    let pulled = match Link::open(&host, &link.target).await {
        Ok(opened) => {
            let pulled = remote::download(opened.transport(), &link.path, &local).await;
            opened.release().await;
            pulled
        }
        Err(error) => Err(Refused::Other(error)),
    };
    if let Err(refused) = pulled {
        return refusal(refused, "");
    }
    let Ok(file) = tokio::fs::File::open(&local).await else {
        return say(StatusCode::BAD_GATEWAY, "the pulled file is gone");
    };
    let length = file.metadata().await.map_or(0, |m| m.len());
    drop(scratch); // the open file stays readable; nothing is left on disk
    let disposition = format!("attachment; filename*=UTF-8''{}", percent_encode(&basename));
    let mut response = Response::new(Body::from_stream(ReaderStream::with_capacity(
        file,
        1 << 20,
    )));
    let out = response.headers_mut();
    out.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    out.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    if let Ok(value) = HeaderValue::from_str(&disposition) {
        out.insert(header::CONTENT_DISPOSITION, value);
    }
    response
}

/// `text` percent-encoded as a header parameter: unreserved characters stay, every other byte
/// of the UTF-8 becomes `%XX`.
fn percent_encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' => {
                char::from(b).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use super::*;
    use crate::testing::host;

    fn origin() -> HeaderMap {
        HeaderMap::from_iter([(header::ORIGIN, HeaderValue::from_static("http://127.0.0.1"))])
    }

    fn loopback() -> HeaderMap {
        HeaderMap::from_iter([(header::HOST, HeaderValue::from_static("127.0.0.1:1"))])
    }

    #[test]
    fn a_download_link_expires_one_minute_after_it_is_made() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files::new(&host(dir.path()).config);
        let query = HashMap::from([("path".to_owned(), "/tmp/a.txt".to_owned())]);
        let before = Instant::now();
        download_link(&files, &query, &origin());
        let after = Instant::now();
        let links = files.links.lock().unwrap();
        let expiry = links.values().next().unwrap().expiry;
        let minute = Duration::from_secs(60);
        assert!(expiry >= before + minute && expiry <= after + minute);
    }

    #[tokio::test]
    async fn an_expired_download_link_is_refused_and_a_live_one_is_used_up_by_its_first_request() {
        let dir = tempfile::tempdir().unwrap();
        let host = host(&dir.path().join("state"));
        let files = Files::new(&host.config);
        let served = dir.path().join("a.txt");
        std::fs::write(&served, "data").unwrap();
        let path = served.to_str().unwrap().to_owned();
        let past = Instant::now().checked_sub(Duration::from_secs(1)).unwrap();
        let link = |expiry| DownloadLink {
            target: Target::default(),
            path: path.clone(),
            expiry,
        };
        {
            let mut links = files.links.lock().unwrap();
            links.insert("old".into(), link(past));
            links.insert("new".into(), link(Instant::now() + Duration::from_secs(60)));
        }
        let get = |nonce: &str| {
            download(
                Arc::clone(&files),
                Arc::clone(&host),
                nonce.into(),
                loopback(),
            )
        };

        assert_eq!(get("old").await.status(), StatusCode::NOT_FOUND);
        // past the checks the pull needs a connector, which this host lacks: a gateway error
        assert_eq!(get("new").await.status(), StatusCode::BAD_GATEWAY);
        assert_eq!(get("new").await.status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn a_dropped_folder_path_refuses_empty_dot_dotdot_control_and_long_parts() {
        for bad in ["", "a//b", "./a", "a/..", "a/\u{0}", &"x".repeat(256)] {
            assert!(unsafe_rel(bad), "{bad:?}");
        }
        assert!(!unsafe_rel("proj/sub dir"));
    }

    #[test]
    fn a_file_tag_changes_with_its_size() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.png");
        std::fs::write(&file, "a").unwrap();
        let first = entity_tag(&file).unwrap();
        std::fs::write(&file, "ab").unwrap();
        assert_ne!(entity_tag(&file).unwrap(), first);
        assert!(first.to_str().unwrap().starts_with('"'));
    }

    #[test]
    fn a_download_name_is_percent_encoded_for_the_header() {
        assert_eq!(percent_encode("b.txt"), "b.txt");
        assert_eq!(percent_encode("é x"), "%C3%A9%20x");
    }
}
