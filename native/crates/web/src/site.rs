//! Sites: a document the page asks the host to show on the web origin, with a script of the
//! page's choosing added to every HTML document of the site.
//!
//! A site is an http(s) document (fetched from a public address, or from a private one when the
//! user allowed its host), a document inside a
//! folder, or an empty document. It is served like a `{web}` item: at `/web/<token>/<id>/`, in
//! an opaque origin (the listener's sandbox header), so a script added to it reaches nothing of
//! the app and answers the page only by `postMessage`.

use std::collections::BTreeSet;
use std::fmt::Write;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use axum::body::Body;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use http_body_util::{BodyExt, Empty, Limited};
use hyper_util::rt::TokioIo;
use skyde_fetch::{Refused, System, Target};

/// Redirects followed by hand: every hop is resolved, checked and pinned again.
const MAX_REDIRECTS: usize = 5;
/// Bytes of a fetched document.
const MAX_DOCUMENT: usize = 16 * 1024 * 1024;
/// Seconds a fetched document may take in all.
const FETCH_SECONDS: u64 = 60;
/// An empty HTML document.
const BLANK: &str = "<!doctype html><html><head></head><body></body></html>";

/// Where a site's documents come from.
#[derive(Clone, Debug)]
pub enum Upstream {
    /// One http(s) document, shown at the site's root; its own relative links resolve against
    /// its URL, so the page loads what it needs from the site itself. `allowed` are the hosts
    /// the user allowed on their private network when the site was opened.
    Url {
        /// The document's address.
        url: String,
        /// The hosts that may resolve to a private address.
        allowed: BTreeSet<String>,
    },
    /// A folder; its files are served under the site's path.
    Folder(PathBuf),
    /// An empty document.
    Blank,
}

/// A site: its documents and the script added to each HTML one.
#[derive(Clone, Debug)]
pub struct Site {
    /// Where the documents come from.
    pub upstream: Upstream,
    /// The script added to the site's HTML documents (`""` adds none).
    pub script: String,
}

/// Index of the end of the first opening tag `<name ...>` in `html`, ignoring case.
fn tag_end(html: &[u8], name: &str) -> Option<usize> {
    let lower = html.to_ascii_lowercase();
    let open = format!("<{name}");
    let mut from = 0;
    while let Some(at) = find(&lower[from..], open.as_bytes()).map(|i| i + from) {
        let after = lower.get(at + open.len()).copied();
        if matches!(after, Some(b'>' | b' ' | b'\t' | b'\n' | b'\r' | b'/')) {
            return find(&lower[at..], b">").map(|i| at + i + 1);
        }
        from = at + open.len();
    }
    None
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// `text` as an HTML attribute value.
fn attribute(text: &str) -> String {
    text.replace('&', "&amp;").replace('"', "&quot;")
}

/// `html` with `<base href>` (when `base` is given) and `<script>` added at the top of its head,
/// before anything else of the document runs; the document itself is otherwise untouched.
#[must_use]
pub fn add_to_head(html: &[u8], base: Option<&str>, script: &str) -> Vec<u8> {
    let mut extra = String::new();
    if let Some(base) = base {
        let _ = write!(extra, "<base href=\"{}\">", attribute(base));
    }
    if !script.is_empty() {
        // a script text must not end its own element
        let _ = write!(
            extra,
            "<script>{}</script>",
            script.replace("</script", "<\\/script")
        );
    }
    let at = tag_end(html, "head")
        .or_else(|| tag_end(html, "html"))
        .unwrap_or(0);
    [&html[..at], extra.as_bytes(), &html[at..]].concat()
}

fn failed(status: StatusCode, text: String) -> Response {
    (status, text).into_response()
}

fn document(content_type: &str, body: Vec<u8>) -> Response {
    let mut response = Response::new(Body::from(body));
    if let Ok(value) = HeaderValue::from_str(content_type) {
        response.headers_mut().insert(header::CONTENT_TYPE, value);
    }
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// The answer to `GET <rest>` of `site`; `rest` is the path after the site's id (no query).
pub async fn serve(site: &Site, rest: &str) -> Response {
    match &site.upstream {
        Upstream::Blank => document(
            "text/html",
            add_to_head(BLANK.as_bytes(), None, &site.script),
        ),
        Upstream::Url { url, allowed } if rest.is_empty() => {
            let limit = Duration::from_secs(FETCH_SECONDS);
            match tokio::time::timeout(limit, fetch_document(url, allowed)).await {
                Ok(Ok((content_type, body, final_url))) => {
                    let html = content_type.starts_with("text/html");
                    let body = if html {
                        add_to_head(&body, Some(&final_url), &site.script)
                    } else {
                        body
                    };
                    document(&content_type, body)
                }
                Ok(Err(refused)) => failed(StatusCode::BAD_GATEWAY, refused.to_string()),
                Err(_) => failed(StatusCode::GATEWAY_TIMEOUT, format!("{url} took too long")),
            }
        }
        Upstream::Url { .. } => StatusCode::NOT_FOUND.into_response(),
        Upstream::Folder(root) => serve_file(root, rest, &site.script),
    }
}

/// One GET of `url`, redirects followed by hand: (content type, body, the URL finally read).
async fn fetch_document(
    url: &str,
    allowed: &BTreeSet<String>,
) -> Result<(String, Vec<u8>, String), Refused> {
    let mut url = url.to_owned();
    for _ in 0..=MAX_REDIRECTS {
        let target = Target::parse(&url)?;
        let stream = skyde_fetch::connect(&target, &System, allowed).await?;
        let (mut sender, driver) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .map_err(|error| Refused(format!("{}: {error}", target.authority)))?;
        let driving = tokio::spawn(driver);
        let request = hyper::Request::builder()
            .uri(&target.path)
            .header(header::HOST, &target.authority)
            .header(header::ACCEPT, "text/html,*/*")
            .header(header::ACCEPT_ENCODING, "identity")
            .header(header::USER_AGENT, "skyde-theme-import")
            .body(Empty::<Bytes>::new())
            .map_err(|error| Refused(format!("bad request: {error}")))?;
        let answer = sender
            .send_request(request)
            .await
            .map_err(|error| Refused(format!("{}: {error}", target.authority)))?;
        let (parts, body) = answer.into_parts();
        let header_of = |name| parts.headers.get(name).and_then(|v| v.to_str().ok());
        if parts.status.is_redirection()
            && let Some(next) = header_of(header::LOCATION)
        {
            url = join_url(&url, next)?;
            driving.abort();
            continue;
        }
        let content_type = header_of(header::CONTENT_TYPE)
            .unwrap_or("text/html")
            .to_owned();
        let collected = Limited::new(body, MAX_DOCUMENT)
            .collect()
            .await
            .map_err(|_| Refused(format!("response over {MAX_DOCUMENT} bytes")))?;
        driving.abort();
        return Ok((content_type, collected.to_bytes().to_vec(), url));
    }
    Err(Refused("too many redirects".into()))
}

/// `reference` resolved against the absolute URL `base` (the forms a `Location` takes).
fn join_url(base: &str, reference: &str) -> Result<String, Refused> {
    if reference.contains("://") {
        return Ok(reference.to_owned());
    }
    let target = Target::parse(base)?;
    let scheme = if target.https { "https" } else { "http" };
    let origin = format!("{scheme}://{}", target.authority);
    if let Some(absolute) = reference.strip_prefix("//") {
        return Ok(format!("{scheme}://{absolute}"));
    }
    if reference.starts_with('/') {
        return Ok(format!("{origin}{reference}"));
    }
    let directory = target.path.split(['?', '#']).next().unwrap_or("/");
    let directory = &directory[..=directory.rfind('/').unwrap_or(0)];
    Ok(format!("{origin}{directory}{reference}"))
}

/// A file of the folder `root` named by the request path `rest`; never outside the folder.
fn serve_file(root: &Path, rest: &str, script: &str) -> Response {
    let decoded: PathBuf = rest
        .split('/')
        .filter(|part| !part.is_empty())
        .map(percent_decoded)
        .collect();
    let plain = decoded
        .components()
        .all(|part| matches!(part, Component::Normal(_)));
    let Ok(path) = root.join(&decoded).canonicalize() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(root) = root.canonicalize() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !plain || !path.starts_with(&root) || !path.is_file() {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Ok(bytes) = std::fs::read(&path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let content_type = media_type(&path);
    if content_type.starts_with("text/html") {
        return document(content_type, add_to_head(&bytes, None, script));
    }
    document(content_type, bytes)
}

pub(crate) fn percent_decoded(part: &str) -> String {
    let bytes = part.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = bytes
            .get(at + 1..at + 3)
            .and_then(|h| std::str::from_utf8(h).ok());
        match (bytes[at], hex.and_then(|h| u8::from_str_radix(h, 16).ok())) {
            (b'%', Some(byte)) => {
                out.push(byte);
                at += 3;
            }
            (byte, _) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The media type of a site file, by its extension (what a built docs folder holds).
fn media_type(path: &Path) -> &'static str {
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    match extension.to_ascii_lowercase().as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_head_gets_the_base_and_the_script_first_and_nothing_else_changes() {
        let html = b"<!DOCTYPE html><HTML lang=en><HEAD data-x=1><title>t</title></HEAD><body></body></html>";
        let out = add_to_head(html, Some("https://a.example/d/"), "go()</script>x");
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains(
            "<HEAD data-x=1><base href=\"https://a.example/d/\"><script>go()<\\/script>x</script><title>"
        ));
        assert!(text.ends_with("</HEAD><body></body></html>"));
        // no head: after the html tag; no tags at all: at the top; a header tag is not a head
        assert!(
            String::from_utf8(add_to_head(b"<html><body>x", None, "s()"))
                .unwrap()
                .starts_with("<html><script>s()</script><body>")
        );
        assert_eq!(
            add_to_head(b"<header>x", None, "s()"),
            b"<script>s()</script><header>x"
        );
    }

    #[test]
    fn a_location_is_resolved_against_the_url_it_came_from() {
        let base = "https://docs.example/a/b/page.html?q=1";
        assert_eq!(
            join_url(base, "https://x.example/y").unwrap(),
            "https://x.example/y"
        );
        assert_eq!(
            join_url(base, "//x.example/y").unwrap(),
            "https://x.example/y"
        );
        assert_eq!(
            join_url(base, "/root").unwrap(),
            "https://docs.example/root"
        );
        assert_eq!(
            join_url(base, "next.html").unwrap(),
            "https://docs.example/a/b/next.html"
        );
    }

    #[test]
    fn a_folder_site_serves_files_inside_it_only_and_adds_the_script_to_html() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("index.html"), "<head></head>hi").unwrap();
        std::fs::create_dir(folder.path().join("_static")).unwrap();
        std::fs::write(folder.path().join("_static/a b.css"), "p{}").unwrap();
        let served = |rest: &str| serve_file(folder.path(), rest, "s()");
        assert_eq!(served("index.html").status(), StatusCode::OK);
        assert_eq!(served("_static/a%20b.css").status(), StatusCode::OK);
        assert_eq!(served("../x").status(), StatusCode::NOT_FOUND);
        assert_eq!(served("%2e%2e/index.html").status(), StatusCode::NOT_FOUND);
        assert_eq!(
            served("_static").status(),
            StatusCode::NOT_FOUND,
            "a folder is no file"
        );
    }
}
