//! Figures and videos a kernel wrote to its outputs folder: pulled to this Mac's cache, announced
//! to the pages as `media` events and served at `/media/<session>/<file>`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::{Path as RoutePath, State};
use axum::http::{StatusCode, header};
use axum::response::Response;
use axum::routing::get;
use serde_json::{Value, json};
use skyde_core::Host;

/// Newest media kept for `hello`.
pub const MEDIA_KEEP: usize = 50;
/// The largest media file pulled (the host agent applies the same cap).
const MEDIA_MAX: u64 = 200 << 20;
/// Image and video extensions, with their kind.
const KINDS: [(&str, &str); 9] = [
    ("png", "image"),
    ("jpg", "image"),
    ("jpeg", "image"),
    ("gif", "image"),
    ("svg", "image"),
    ("webp", "image"),
    ("mp4", "video"),
    ("webm", "video"),
    ("mov", "video"),
];

/// The kind (`image` or `video`) of a file name by its extension.
#[must_use]
pub fn kind_of(name: &str) -> Option<&'static str> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    KINDS
        .iter()
        .find(|(known, _)| *known == ext)
        .map(|(_, kind)| *kind)
}

/// Whether `session` is a session name: 1-32 of `A-Za-z0-9_-`.
#[must_use]
pub fn is_session_name(session: &str) -> bool {
    (1..=32).contains(&session.len())
        && session
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// A file an agent announced, checked: a plain file name (no path part, no leading dot) with a
/// media extension, a size within the cap and a time. `None` for any other announcement.
#[must_use]
pub fn announced(file: &Value) -> Option<(String, u64, f64)> {
    let name = file["name"].as_str()?;
    let plain = !name.is_empty()
        && name.chars().count() <= 200
        && !name.starts_with('.')
        && !name
            .chars()
            .any(|c| matches!(c, '/' | '\\') || c.is_control());
    let size = file["size"].as_u64().filter(|size| *size <= MEDIA_MAX)?;
    let mtime = file["mtime"].as_f64()?;
    (plain && kind_of(name).is_some()).then(|| (name.to_owned(), size, mtime))
}

/// The `media` event of a pulled file.
#[must_use]
pub fn media_event(session: &str, name: &str, size: u64, mtime: f64) -> Value {
    let kind = kind_of(name).unwrap_or("image");
    let url = format!("/media/{session}/{}?v={mtime}", percent_encode(name));
    json!({"ev": "media", "name": name, "kind": kind, "size": size, "mtime": mtime, "url": url})
}

/// `text` for a URL path: everything but unreserved characters as `%XX`.
fn percent_encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                char::from(b).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// `GET /media/<session>/<file>`: a file of the cache.
pub fn routes(cache: PathBuf) -> Router<Arc<Host>> {
    Router::new()
        .route("/media/{session}/{name}", get(serve))
        .layer(axum::Extension(cache))
}

async fn serve(
    State(_host): State<Arc<Host>>,
    axum::Extension(cache): axum::Extension<PathBuf>,
    RoutePath((session, name)): RoutePath<(String, String)>,
) -> Result<Response, StatusCode> {
    if !is_session_name(&session) || kind_of(&name).is_none() {
        return Err(StatusCode::NOT_FOUND);
    }
    let root = tokio::fs::canonicalize(cache.join(&session))
        .await
        .map_err(|_| StatusCode::NOT_FOUND)?;
    let path = tokio::fs::canonicalize(root.join(&name))
        .await
        .map_err(|_| StatusCode::NOT_FOUND)?;
    if path.parent() != Some(root.as_path()) || !path.is_file() {
        return Err(StatusCode::NOT_FOUND);
    }
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|_| StatusCode::NOT_FOUND)?;
    Response::builder()
        .header(header::CONTENT_TYPE, mime(&path))
        .body(Body::from(bytes))
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

/// The content type of a media file.
fn mime(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("svg") => "image/svg+xml",
        Some("webp") => "image/webp",
        Some("mp4") => "video/mp4",
        Some("webm") => "video/webm",
        _ => "video/quicktime",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_media_names_with_a_size_and_a_time_are_announced() {
        let ok = json!({"name": "fig one.png", "size": 4, "mtime": 1.5});
        assert_eq!(announced(&ok), Some(("fig one.png".into(), 4, 1.5)));
        for bad in [
            json!({"name": ".hidden.png", "size": 1, "mtime": 1}),
            json!({"name": "a/b.png", "size": 1, "mtime": 1}),
            json!({"name": "notes.txt", "size": 1, "mtime": 1}),
            json!({"name": "a.png", "size": 999_999_999_999u64, "mtime": 1}),
            json!({"name": "a.png", "size": "1", "mtime": 1}),
        ] {
            assert_eq!(announced(&bad), None, "{bad}");
        }
    }

    #[test]
    fn the_event_url_names_the_session_the_quoted_file_and_its_time() {
        let event = media_event("s1", "fig one.png", 4, 2.5);
        assert_eq!(event["url"], "/media/s1/fig%20one.png?v=2.5");
        assert_eq!(event["kind"], "image");
        assert!(is_session_name("a_b-1") && !is_session_name("a b") && !is_session_name(""));
    }
}
