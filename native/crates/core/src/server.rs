//! The HTTP and WebSocket server: loopback only, the per-run token, Host and Origin rules, the
//! page's CSP, the page files and the `/ws` socket.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade, close_code};
use axum::extract::{Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use futures::{SinkExt, StreamExt};
use serde_json::Value;
use subtle::ConstantTimeEq;
use tokio::net::TcpListener;
use tower_http::services::ServeDir;

use crate::host::Host;
use crate::pages::{Frame, Page};

/// How often the server pings each page's socket, so a dead page is noticed.
const HEARTBEAT: Duration = Duration::from_secs(20);

/// The page's Content-Security-Policy; `{web}` is the web listener's origin, the only frame
/// source besides https (the proxied `{web}` apps).
const CSP: &str = "default-src 'self'; script-src 'self'; img-src 'self' data: blob:; \
    media-src 'self' data: blob:; style-src 'self' 'unsafe-inline'; font-src 'self'; \
    connect-src 'self' ws://127.0.0.1:* ws://localhost:*; form-action 'none'; \
    frame-src https: {web}; frame-ancestors 'none'; base-uri 'none'";

/// The whole app: the parts' routes, `/ws`, the page files, behind the guard and the headers.
pub fn router(host: &Arc<Host>) -> Router {
    host.routes()
        .route("/ws", get(page_socket))
        .fallback_service(ServeDir::new(&host.config.frontend))
        // the last layer is the outermost: the headers wrap the guard, so a refusal carries them
        .layer(middleware::from_fn_with_state(Arc::clone(host), guard))
        .layer(middleware::from_fn_with_state(Arc::clone(host), secure))
        .with_state(Arc::clone(host))
}

/// Serve `host` on `listener` until `stop` resolves; then close every page's socket (1001)
/// and shut the host down.
///
/// # Errors
/// The listener failed.
pub async fn serve(
    host: Arc<Host>,
    listener: TcpListener,
    stop: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    let _ = host.address.set(listener.local_addr()?); // a host serves once
    let pages_host = Arc::clone(&host);
    let closing = async move {
        stop.await;
        for page in pages_host.pages.all() {
            page.close();
        }
    };
    axum::serve(listener, router(&host))
        .with_graceful_shutdown(closing)
        .await?;
    host.shutdown().await;
    Ok(())
}

/// True for the paths that need the token: the API, the page socket, files, media, the agent
/// endpoint and a plugin service's routes.
fn is_guarded(path: &str) -> bool {
    let plugin_api = path
        .strip_prefix("/plugins/")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(id, tail)| !id.is_empty() && tail.starts_with("api/"));
    path == "/ws"
        || path.starts_with("/api/")
        || path.starts_with("/files/")
        || path.starts_with("/media/")
        || path.starts_with("/mcp")
        || plugin_api
}

/// The token, a loopback Host and a same-origin Origin (when the browser sent one) on every
/// guarded request. Together these defeat other web pages and DNS rebinding.
async fn guard(State(host): State<Arc<Host>>, request: Request, next: Next) -> Response {
    let path = request.uri().path();
    if !is_guarded(path) {
        return next.run(request).await;
    }
    let query = Query::<HashMap<String, String>>::try_from_uri(request.uri())
        .map(|Query(query)| query)
        .unwrap_or_default();
    let headers = request.headers();
    let bearer = header_text(headers, header::AUTHORIZATION).trim_start_matches("Bearer ");
    let offered = query.get("token").map_or(bearer, String::as_str);
    if !bool::from(offered.as_bytes().ct_eq(host.config.token.as_bytes())) {
        if path == "/mcp" {
            // an agent client expects the HTTP authentication status
            return (
                StatusCode::UNAUTHORIZED,
                [(header::WWW_AUTHENTICATE, "Bearer")],
                "bad token",
            )
                .into_response();
        }
        return (StatusCode::FORBIDDEN, "bad token").into_response();
    }
    let host_header = header_text(headers, header::HOST);
    let loopback = matches!(
        host_header.split(':').next(),
        Some("127.0.0.1" | "localhost")
    );
    let origin_ok = headers
        .get(header::ORIGIN)
        .is_none_or(|origin| origin.as_bytes() == format!("http://{host_header}").as_bytes());
    if !loopback || !origin_ok {
        return (StatusCode::FORBIDDEN, "bad origin").into_response();
    }
    next.run(request).await
}

fn header_text(headers: &HeaderMap, name: header::HeaderName) -> &str {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
}

/// Every response gets the CSP and `Referrer-Policy: no-referrer` (the token travels in URLs,
/// so no Referer may carry it away). A response without its own `Cache-Control` gets
/// `no-cache`: the page files carry only `Last-Modified`, from which a browser may guess a
/// freshness of hours and, after an upgrade, run new modules beside stale ones; `no-cache` makes it
/// ask each time, which a 304 answers cheaply.
async fn secure(State(host): State<Arc<Host>>, request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let web = host.web_origin.get().map_or("", String::as_str);
    let csp = CSP.replace("{web}", web);
    let headers = response.headers_mut();
    if let Ok(csp) = HeaderValue::from_str(&csp) {
        headers.insert(header::CONTENT_SECURITY_POLICY, csp);
    }
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers
        .entry(header::CACHE_CONTROL)
        .or_insert(HeaderValue::from_static("no-cache"));
    response
}

/// `GET /ws?role=editor|presenter`: one page's socket.
async fn page_socket(
    State(host): State<Arc<Host>>,
    Query(query): Query<HashMap<String, String>>,
    upgrade: WebSocketUpgrade,
) -> Response {
    let editor = query.get("role").map(String::as_str) != Some("presenter");
    upgrade.on_upgrade(move |socket| serve_page(host, socket, editor))
}

/// Send the page its `hello`, then run each incoming op as its own task while the sender
/// drains the page's queue into the socket.
async fn serve_page(host: Arc<Host>, socket: WebSocket, editor: bool) {
    let page = host.open_page(editor);
    let (sink, mut incoming) = socket.split();
    let sender = tokio::spawn(send_frames(Arc::clone(&page), sink));
    while let Some(Ok(message)) = incoming.next().await {
        let Message::Text(text) = message else {
            continue;
        };
        // a frame that is not JSON is not from the page: drop it
        if let Ok(op @ Value::Object(_)) = serde_json::from_str::<Value>(&text) {
            host.start_op(op, &page);
        }
    }
    host.close_page(&page);
    sender.abort();
}

/// Drain `page`'s queue into the socket and ping it every [`HEARTBEAT`]. A page that fell too
/// far behind, or is closed by the host, gets its socket closed; it reconnects and gets a
/// fresh `hello`.
async fn send_frames(page: Arc<Page>, mut sink: futures::stream::SplitSink<WebSocket, Message>) {
    let mut heartbeat = tokio::time::interval(HEARTBEAT);
    loop {
        let batch = tokio::select! {
            batch = page.next_batch() => batch,
            _ = heartbeat.tick() => {
                if sink.send(Message::Ping(Vec::new().into())).await.is_err() { return; }
                continue;
            }
        };
        let Some(frames) = batch else {
            let going_away = CloseFrame {
                code: close_code::AWAY,
                reason: "".into(),
            };
            // the page may already be gone: there is nobody left to tell
            let _ = sink.send(Message::Close(Some(going_away))).await;
            return;
        };
        for frame in frames {
            let message = match frame {
                Frame::Event(event) => Message::Text(event.to_string().into()),
                Frame::Binary(bytes) => Message::Binary(bytes.into()),
            };
            if sink.send(message).await.is_err() {
                return;
            }
        }
    }
}
