//! `{web}` items: the apps of a deck are served from their OWN origin.
//!
//! A second listener on 127.0.0.1 (a random port, never the page's origin) serves them. Every item
//! has its own random token (`/web/<token>/<id>/...`; a base-path item `/web/<id>/...` takes it
//! from `?token=` once and keeps it in a cookie scoped to that item). The main run token is never
//! accepted here and never given to an app. The upstream is reached through the live connection's
//! `tunnel`: a stream to the app's port on the target. Responses are streamed with a cap.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use axum::Router;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use skyde_core::Host;
use tokio_util::sync::CancellationToken;

use crate::forward;
use crate::site::{self, Site};
use crate::tokens::{new_token, same};

/// A proxied app runs in an opaque origin: it cannot reach the page or the host.
const WEB_CSP: &str = "sandbox allow-scripts allow-forms allow-popups";
/// Seconds a base-path item's token cookie lives (a long presentation day).
pub const COOKIE_MAX_AGE: u32 = 8 * 3600;

#[derive(Default)]
struct Items {
    /// The app's port on the target, per open item.
    ports: HashMap<String, u16>,
    /// Items the app serves under `/web/<id>/` itself.
    base: HashSet<String>,
    /// The token of each item that has one (made on first use).
    token_of: HashMap<String, String>,
    /// The item of each token.
    id_of: HashMap<String, String>,
    /// The items that are sites (a document and the script added to it), not an app's port.
    sites: HashMap<String, Arc<Site>>,
}

/// The web listener's state: which items are open, their tokens, and what ends proxied requests.
pub struct WebProxy {
    /// The host whose live connection the tunnels use.
    pub host: Weak<Host>,
    port: OnceLock<u16>,
    items: Mutex<Items>,
    /// Cancelled at shutdown: it ends every proxied request still running.
    pub stop: CancellationToken,
}

/// The item a request is entitled to, and whether the app serves under its own `/web/<id>/`.
pub struct Entitled {
    /// The item's id.
    pub id: String,
    /// True for a base-path item.
    pub base: bool,
}

impl WebProxy {
    /// A proxy for the connection of `host`.
    #[must_use]
    pub fn new(host: Weak<Host>) -> Arc<Self> {
        Arc::new(Self {
            host,
            port: OnceLock::new(),
            items: Mutex::default(),
            stop: CancellationToken::new(),
        })
    }

    fn items(&self) -> std::sync::MutexGuard<'_, Items> {
        self.items.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The listener's port (0 before it starts).
    #[must_use]
    pub fn port(&self) -> u16 {
        self.port.get().copied().unwrap_or(0)
    }

    /// The listener's origin, for the page's CSP `frame-src` and the iframe URLs.
    #[must_use]
    pub fn origin(&self) -> String {
        format!("http://127.0.0.1:{}", self.port())
    }

    /// The item's token (made on first use).
    #[must_use]
    pub fn mint(&self, id: &str) -> String {
        let mut items = self.items();
        if let Some(token) = items.token_of.get(id) {
            return token.clone();
        }
        let token = new_token();
        items.token_of.insert(id.to_owned(), token.clone());
        items.id_of.insert(token.clone(), id.to_owned());
        token
    }

    /// Make the app on `port` of the target reachable as item `id`.
    pub fn open(&self, id: &str, port: u16, base: bool) {
        let mut items = self.items();
        items.ports.insert(id.to_owned(), port);
        if base {
            items.base.insert(id.to_owned());
        } else {
            items.base.remove(id);
        }
    }

    /// Show `site` as item `id` (replacing the item's previous site).
    pub fn open_site(&self, id: &str, site: Site) {
        self.items().sites.insert(id.to_owned(), Arc::new(site));
    }

    /// The site of an open item, if it is one.
    #[must_use]
    pub fn site_of(&self, id: &str) -> Option<Arc<Site>> {
        self.items().sites.get(id).cloned()
    }

    /// Close every item (the connection ended); tokens stay, so a reopened item keeps its token.
    pub fn close_all(&self) {
        let mut items = self.items();
        items.ports.clear();
        items.base.clear();
        items.sites.clear();
    }

    /// The app's port of an open item.
    #[must_use]
    pub fn port_of(&self, id: &str) -> Option<u16> {
        self.items().ports.get(id).copied()
    }

    /// The item this request is entitled to: only an item's own token opens that item.
    ///
    /// `/web/<item token>/<id>/...` names the token first; a base-path item is
    /// `/web/<id>/...`, authenticated by `?token=` (first request) or its cookie.
    #[must_use]
    pub fn entitled(&self, path: &str, query_token: &str, cookie_token: &str) -> Option<Entitled> {
        let parts: Vec<&str> = path.split('/').skip(2).collect();
        let first = parts.first().copied().unwrap_or("");
        let items = self.items();
        if let (Some(id), Some(second)) = (items.id_of.get(first), parts.get(1))
            && id == second
        {
            return Some(Entitled {
                id: id.clone(),
                base: false,
            });
        }
        let wanted = items.token_of.get(first)?;
        let offered = [query_token, cookie_token]
            .into_iter()
            .any(|v| same(v, wanted));
        (items.base.contains(first) && offered).then(|| Entitled {
            id: first.to_owned(),
            base: true,
        })
    }

    /// Start listening on `listener` (already bound to a loopback port) and serve until stopped.
    ///
    /// # Errors
    /// The listener cannot be used.
    pub fn serve(self: &Arc<Self>, listener: std::net::TcpListener) -> std::io::Result<()> {
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let _ = self.port.set(port);
        let listener = tokio::net::TcpListener::from_std(listener)?;
        let app = Router::new()
            .fallback(handle)
            .layer(middleware::from_fn(sandbox))
            .with_state(Arc::clone(self));
        let stop = self.stop.clone();
        tokio::spawn(async move {
            // the serve loop ends with the stop (or the listener's failure)
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(stop.cancelled_owned())
                .await;
        });
        Ok(())
    }
}

/// Sandbox every proxied response and send no Referer.
async fn sandbox(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(WEB_CSP),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    response
}

fn cookie_of(headers: &HeaderMap, name: &str) -> String {
    let jar = headers
        .get(header::COOKIE)
        .and_then(|c| c.to_str().ok())
        .unwrap_or("");
    let found = jar
        .split(';')
        .filter_map(|pair| pair.trim().split_once('='));
    found
        .into_iter()
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value.to_owned())
        .unwrap_or_default()
}

/// GET, POST or a WebSocket upgrade on one item: forwarded to the app's port. A base item keeps
/// its `/web/<id>/` prefix for the app.
async fn handle(State(proxy): State<Arc<WebProxy>>, request: Request) -> Response {
    // this listener answers one port, so the Host must name it too
    let port = proxy.port();
    let host = request
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    if ![format!("127.0.0.1:{port}"), format!("localhost:{port}")]
        .iter()
        .any(|ok| ok == host)
    {
        return (StatusCode::FORBIDDEN, "bad host").into_response();
    }
    let path = request.uri().path().to_owned();
    if !path.starts_with("/web/") {
        return StatusCode::NOT_FOUND.into_response();
    }
    let query: Vec<(String, String)> =
        serde_urlencoded::from_str(request.uri().query().unwrap_or("")).unwrap_or_default();
    let query_token = query
        .iter()
        .find(|(k, _)| k == "token")
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    let first = path.split('/').nth(2).unwrap_or("");
    let cookie = cookie_of(request.headers(), &format!("skydeweb-{first}"));
    let Some(item) = proxy.entitled(&path, &query_token, &cookie) else {
        return (StatusCode::FORBIDDEN, "bad token").into_response();
    };
    if let Some(shown) = proxy.site_of(&item.id).filter(|_| !item.base) {
        let rest: Vec<&str> = path.split('/').skip(4).collect();
        return site::serve(&shown, &rest.join("/")).await;
    }
    let Some(app_port) = proxy.port_of(&item.id) else {
        return (
            StatusCode::NOT_FOUND,
            "no such web item: open it from the page",
        )
            .into_response();
    };
    let rest: Vec<&str> = path.split('/').skip(2).collect();
    let app_path = if item.base {
        [vec!["web"], rest].concat()
    } else {
        rest.into_iter().skip(2).collect()
    };
    let kept: Vec<(String, String)> = query.into_iter().filter(|(k, _)| k != "token").collect();
    let mut target = format!("/{}", app_path.join("/"));
    if !kept.is_empty() {
        target = format!(
            "{target}?{}",
            serde_urlencoded::to_string(&kept).unwrap_or_default()
        );
    }
    let mut response = forward::forward(&proxy, request, app_port, &target).await;
    if item.base && !query_token.is_empty() && same(&query_token, &proxy.mint(&item.id)) {
        let cookie = format!(
            "skydeweb-{id}={query_token}; Path=/web/{id}/; HttpOnly; SameSite=Strict; Max-Age={COOKIE_MAX_AGE}",
            id = item.id
        );
        if let Ok(value) = HeaderValue::from_str(&cookie) {
            response.headers_mut().append(header::SET_COOKIE, value);
        }
    }
    response
}

/// Bind the web listener's port on loopback.
///
/// # Errors
/// No port can be bound.
pub fn bind() -> std::io::Result<std::net::TcpListener> {
    std::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proxy_with_items() -> Arc<WebProxy> {
        let proxy = WebProxy::new(Weak::new());
        proxy.open("w1", 8000, false);
        proxy.open("b1", 8001, true);
        proxy
    }

    #[test]
    fn a_token_item_needs_its_own_token_and_its_own_id() {
        let proxy = proxy_with_items();
        let token = proxy.mint("w1");
        assert_eq!(proxy.mint("w1"), token);
        let entitled = proxy
            .entitled(&format!("/web/{token}/w1/x"), "", "")
            .unwrap();
        assert_eq!((entitled.id.as_str(), entitled.base), ("w1", false));
        assert!(
            proxy
                .entitled(&format!("/web/{token}/other/x"), "", "")
                .is_none()
        );
        assert!(proxy.entitled("/web/bad/w1/", "", "").is_none());
        // a token item is never reached as a base item by its token in the query
        assert!(proxy.entitled("/web/w1/x", &token, "").is_none());
    }

    #[test]
    fn a_base_item_takes_its_token_from_the_query_or_its_cookie_only() {
        let proxy = proxy_with_items();
        let token = proxy.mint("b1");
        assert!(proxy.entitled("/web/b1/page", &token, "").unwrap().base);
        assert!(proxy.entitled("/web/b1/page", "", &token).is_some());
        assert!(proxy.entitled("/web/b1/page", "wrong", "").is_none());
        assert!(proxy.entitled("/web/b1/page", "", "").is_none());
        let other = proxy.mint("w1");
        assert!(
            proxy.entitled("/web/b1/page", &other, "").is_none(),
            "another item's token"
        );
    }

    #[test]
    fn closing_the_items_keeps_the_tokens() {
        let proxy = proxy_with_items();
        let token = proxy.mint("w1");
        proxy.close_all();
        assert_eq!(proxy.port_of("w1"), None);
        assert_eq!(proxy.mint("w1"), token);
    }

    /// GET `path` from the proxy's listener on a plain socket: (status line, body).
    async fn get(proxy: &WebProxy, path: &str) -> (String, String) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let port = proxy.port();
        let mut socket = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        let request = format!("GET {path} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\n\r\n");
        socket.write_all(request.as_bytes()).await.unwrap();
        let mut text = String::new();
        socket.read_to_string(&mut text).await.unwrap();
        let (head, body) = text.split_once("\r\n\r\n").unwrap();
        (head.lines().next().unwrap().to_owned(), body.to_owned())
    }

    #[tokio::test]
    async fn a_script_added_to_a_site_reaches_that_sites_documents_only() {
        let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for (folder, name) in [(&one, "one"), (&two, "two")] {
            std::fs::write(folder.path().join("a.html"), format!("<head></head>{name}")).unwrap();
        }
        let proxy = WebProxy::new(Weak::new());
        proxy.serve(bind().unwrap()).unwrap();
        for (id, folder, script) in [("s1", &one, "first()"), ("s2", &two, "")] {
            let upstream = site::Upstream::Folder(folder.path().to_path_buf());
            let script = script.to_owned();
            proxy.open_site(id, Site { upstream, script });
        }
        let token = proxy.mint("s1");
        let (status, body) = get(&proxy, &format!("/web/{token}/s1/a.html")).await;
        assert_eq!(status, "HTTP/1.0 200 OK");
        assert_eq!(body, "<head><script>first()</script></head>one");
        let other = proxy.mint("s2");
        assert_eq!(
            get(&proxy, &format!("/web/{other}/s2/a.html")).await.1,
            "<head></head>two"
        );
        // a site is reached with its own token and id only
        assert!(
            get(&proxy, &format!("/web/{token}/s2/a.html"))
                .await
                .0
                .contains("403")
        );
        assert!(get(&proxy, "/web/bad/s1/a.html").await.0.contains("403"));
    }

    #[test]
    fn a_cookie_is_read_by_its_name() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::COOKIE,
            HeaderValue::from_static("a=1; skydeweb-b1=tok; c=2"),
        );
        assert_eq!(cookie_of(&headers, "skydeweb-b1"), "tok");
        assert_eq!(cookie_of(&headers, "skydeweb-x"), "");
    }
}
