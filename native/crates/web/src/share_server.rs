//! The share listener: the phone remote (`/r`) and the audience viewer (`/v`) over HTTPS.
//!
//! It serves a fixed set of pages and one WebSocket (`/ws`). A client proves its role with the
//! token in its first message; slide payloads fed by the host go to every client of the matching
//! role (the audience never gets the speaker notes), and only `next`, `prev` and `goto N` come
//! back from a remote. State lives on the instance, so nothing leaks across restarts.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use crate::pages::Page;
use crate::tls_listener::Peer;
use crate::tokens::{Rate, same};

/// Live sockets of the remote role.
const REMOTE_CAP: usize = 3;
/// Live sockets of the audience role.
const AUDIENCE_CAP: usize = 30;
/// Seconds a new socket has to send its token.
const AUTH_WAIT: Duration = Duration::from_secs(5);
/// Seconds without any frame before a socket is dropped (pages send a heartbeat every 20 s).
const IDLE_TIMEOUT: Duration = Duration::from_secs(60);
/// A remote may send at most this many commands per [`CMD_WINDOW`].
const CMD_BURST: usize = 8;
/// The window of [`CMD_BURST`].
const CMD_WINDOW: Duration = Duration::from_secs(2);
/// Bytes of one inbound message.
const MAX_MSG: usize = 1024;
/// Sockets that have not sent their token yet (all roles).
const PRE_AUTH: usize = 40;
/// Sockets that have not sent their token yet, per address, so a few LAN hosts cannot use up the pool.
const PRE_AUTH_IP: usize = 8;
/// Close code: the token is wrong or was revoked.
const CLOSE_FORBIDDEN: u16 = 4403;
/// Close code: too many sockets.
const CLOSE_TOO_MANY: u16 = 4429;
/// Close code: the message is too big.
const CLOSE_TOO_BIG: u16 = 1009;
const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
    img-src data:; connect-src 'self' wss:; base-uri 'none'; form-action 'none'; \
    frame-ancestors 'none'";

#[derive(Default)]
struct Counts {
    by_role: HashMap<String, usize>,
    pre_auth: usize,
    pre_auth_by_ip: HashMap<IpAddr, usize>,
}

/// What a client of the share listener may see of its role: the notes only go to a remote.
fn view(role: &str, slide: &Value) -> Value {
    let mut shown = slide.clone();
    if let (false, Some(fields)) = (role == "remote", shown.as_object_mut()) {
        fields.remove("notes");
    }
    shown
}

/// The one inbound command of a remote socket as a feed line (`next`, `prev`, `goto N`), or
/// `None` for anything else.
fn command(message: &Value) -> Option<String> {
    match message["cmd"].as_str()? {
        c @ ("next" | "prev") => Some(c.to_owned()),
        "goto" => {
            let n = message["n"].as_u64().filter(|n| *n <= 9999)?;
            Some(format!("goto {n}"))
        }
        _ => None,
    }
}

/// The running share listener's state, shared by its handlers.
pub struct ShareServer {
    tokens: Mutex<HashMap<String, String>>,
    pages: HashMap<&'static str, Page>,
    host_header: OnceLock<String>,
    rate: Mutex<Rate>,
    last_slide: Mutex<Option<Value>>,
    slides: broadcast::Sender<Value>,
    revoked: broadcast::Sender<String>,
    counts: Mutex<Counts>,
    commands: mpsc::UnboundedSender<String>,
    stop: CancellationToken,
}

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl ShareServer {
    /// A server for `tokens` (role to token) serving `pages`; the commands remotes send go to
    /// `commands`; cancelling `stop` ends every client socket.
    #[must_use]
    pub fn new(
        tokens: HashMap<String, String>,
        pages: HashMap<&'static str, Page>,
        commands: mpsc::UnboundedSender<String>,
        stop: CancellationToken,
    ) -> Arc<Self> {
        Arc::new(Self {
            tokens: Mutex::new(tokens),
            pages,
            host_header: OnceLock::new(),
            rate: Mutex::new(Rate::new(90, Duration::from_secs(60), 256)),
            last_slide: Mutex::new(None),
            slides: broadcast::channel(16).0,
            revoked: broadcast::channel(16).0,
            counts: Mutex::default(),
            commands,
            stop,
        })
    }

    /// The `Host` header value this server answers: its own `address:port`.
    pub fn answer_host(&self, host: String) {
        let _ = self.host_header.set(host);
    }

    /// The role whose token equals `token`, compared in constant time.
    fn role_of(&self, token: &str) -> Option<String> {
        let tokens = locked(&self.tokens);
        let found = tokens
            .iter()
            .find(|(_, wanted)| !wanted.is_empty() && same(token, wanted));
        found.map(|(role, _)| role.clone())
    }

    /// Hand every client the slide state `payload` (each through its role's view) and keep it for
    /// clients that connect later.
    pub fn feed(&self, payload: Value) {
        *locked(&self.last_slide) = Some(payload.clone());
        // no client connected yet: the payload waits in `last_slide`
        let _ = self.slides.send(payload);
    }

    /// Forget the token of `role` and make every socket of that role close itself.
    pub fn revoke(&self, role: &str) {
        locked(&self.tokens).remove(role);
        // no socket of the role: nobody to tell
        let _ = self.revoked.send(role.to_owned());
    }

    /// The routes: the fixed pages and `/ws`, behind the Host and rate guard.
    pub fn router(self: &Arc<Self>) -> Router {
        let mut router = Router::new();
        for path in self.pages.keys() {
            router = router.route(path, get(serve_page));
        }
        router
            .route("/ws", get(socket))
            .layer(middleware::from_fn_with_state(Arc::clone(self), guard))
            .with_state(Arc::clone(self))
    }
}

/// Every page is answered by path from the preloaded bytes.
async fn serve_page(State(server): State<Arc<ShareServer>>, request: Request) -> Response {
    let Some(page) = server.pages.get(request.uri().path()) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mut response = page.body.clone().into_response();
    let kind = format!("{}; charset=utf-8", page.content_type);
    if let Ok(value) = HeaderValue::from_str(&kind) {
        response.headers_mut().insert(header::CONTENT_TYPE, value);
    }
    response
}

/// Refuse requests whose Host is not this server's own address (DNS rebinding), rate-limit each
/// address, and add the strict security headers to every response.
async fn guard(
    State(server): State<Arc<ShareServer>>,
    ConnectInfo(peer): ConnectInfo<Peer>,
    request: Request,
    next: Next,
) -> Response {
    let host = request
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok());
    let mut response = if host != server.host_header.get().map(String::as_str) {
        StatusCode::MISDIRECTED_REQUEST.into_response()
    } else if !locked(&server.rate).hit(peer.0.ip(), Instant::now()) {
        StatusCode::TOO_MANY_REQUESTS.into_response()
    } else {
        next.run(request).await
    };
    let headers = response.headers_mut();
    for (name, value) in [
        ("content-security-policy", CSP),
        ("x-content-type-options", "nosniff"),
        ("referrer-policy", "no-referrer"),
        ("cache-control", "no-store"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}

/// `GET /ws`: one client socket.
async fn socket(
    State(server): State<Arc<ShareServer>>,
    ConnectInfo(peer): ConnectInfo<Peer>,
    upgrade: WebSocketUpgrade,
) -> Response {
    // frames are read whole: a close after unread bytes would reset the connection
    upgrade
        .max_message_size(MAX_MSG * 64)
        .on_upgrade(move |ws| client(server, ws, peer.0.ip()))
}

/// Seconds a closing socket waits for the client's close frame before it is dropped.
const CLOSE_WAIT: Duration = Duration::from_secs(2);

/// Close the socket with `code` and wait for the client's answer, so the close frame is read
/// before the connection goes (a reset would show the client an abnormal end).
async fn close(ws: &mut WebSocket, code: u16) {
    // the client may already be gone: there is nobody left to tell
    if ws
        .send(Message::Close(Some(CloseFrame {
            code,
            reason: "".into(),
        })))
        .await
        .is_err()
    {
        return;
    }
    let _ = tokio::time::timeout(CLOSE_WAIT, async {
        while let Some(Ok(message)) = ws.recv().await {
            if matches!(message, Message::Close(_)) {
                break;
            }
        }
    })
    .await;
}

/// Wait for the first message: the token, within [`AUTH_WAIT`]. Sockets still waiting are
/// counted overall and per address, so strangers cannot hold the pool.
async fn authenticate(server: &ShareServer, ws: &mut WebSocket, ip: IpAddr) -> Option<String> {
    {
        let mut counts = locked(&server.counts);
        counts.pre_auth += 1;
        *counts.pre_auth_by_ip.entry(ip).or_default() += 1;
    }
    let first = tokio::time::timeout(AUTH_WAIT, ws.recv()).await;
    {
        let mut counts = locked(&server.counts);
        counts.pre_auth -= 1;
        let left = counts.pre_auth_by_ip.entry(ip).or_default();
        *left = left.saturating_sub(1);
        if *left == 0 {
            counts.pre_auth_by_ip.remove(&ip);
        }
    }
    // no valid token frame in time (timeout, closed socket, bad JSON): stays unauthenticated
    let Ok(Some(Ok(Message::Text(text)))) = first else {
        return None;
    };
    let message: Value = serde_json::from_str(&text).ok()?;
    server.role_of(message["token"].as_str().unwrap_or_default())
}

async fn client(server: Arc<ShareServer>, mut ws: WebSocket, ip: IpAddr) {
    // subscribed before authenticating: a revoke that arrives meanwhile is not missed
    let revoked = server.revoked.subscribe();
    let (over_all, over_ip) = {
        let counts = locked(&server.counts);
        (
            counts.pre_auth >= PRE_AUTH,
            counts
                .pre_auth_by_ip
                .get(&ip)
                .is_some_and(|n| *n >= PRE_AUTH_IP),
        )
    };
    if over_all || over_ip {
        close(&mut ws, CLOSE_TOO_MANY).await;
        return;
    }
    let Some(role) = authenticate(&server, &mut ws, ip).await else {
        close(&mut ws, CLOSE_FORBIDDEN).await;
        return;
    };
    let cap = if role == "remote" {
        REMOTE_CAP
    } else {
        AUDIENCE_CAP
    };
    let admitted = {
        let mut counts = locked(&server.counts);
        let live = counts.by_role.entry(role.clone()).or_default();
        let room = *live < cap;
        *live += usize::from(room);
        room
    };
    if !admitted {
        close(&mut ws, CLOSE_TOO_MANY).await;
        return;
    }
    relay(&server, &mut ws, &role, revoked).await;
    if let Some(live) = locked(&server.counts).by_role.get_mut(&role) {
        *live = live.saturating_sub(1);
    }
}

/// Send the client the slides and read its messages until it is idle, revoked, closed or
/// misbehaves. A remote may send commands, at most [`CMD_BURST`] per [`CMD_WINDOW`]; the audience
/// is view-only.
async fn relay(
    server: &ShareServer,
    ws: &mut WebSocket,
    role: &str,
    mut revoked: broadcast::Receiver<String>,
) {
    let mut slides = server.slides.subscribe();
    let mut recent: std::collections::VecDeque<Instant> = std::collections::VecDeque::new();
    let kept_role = locked(&server.tokens).contains_key(role);
    if !kept_role {
        close(ws, CLOSE_FORBIDDEN).await;
        return;
    }
    let last = locked(&server.last_slide).clone();
    if let Some(slide) = last
        && ws
            .send(Message::text(view(role, &slide).to_string()))
            .await
            .is_err()
    {
        return;
    }
    loop {
        tokio::select! {
            () = server.stop.cancelled() => return,
            ended = revoked.recv() => {
                if ended.as_deref() == Ok(role) {
                    close(ws, CLOSE_FORBIDDEN).await;
                    return;
                }
            }
            slide = slides.recv() => {
                let slide = match slide {
                    Ok(slide) => slide,
                    Err(broadcast::error::RecvError::Lagged(_)) => locked(&server.last_slide).clone().unwrap_or(Value::Null),
                    Err(broadcast::error::RecvError::Closed) => return,
                };
                if ws.send(Message::text(view(role, &slide).to_string())).await.is_err() {
                    return;
                }
            }
            message = tokio::time::timeout(IDLE_TIMEOUT, ws.recv()) => {
                let Ok(Some(Ok(message))) = message else { return };
                match message {
                    Message::Ping(_) | Message::Pong(_) => {}
                    Message::Text(text) => {
                        if !on_text(server, ws, role, &text, &mut recent).await {
                            return;
                        }
                    }
                    _ => return,
                }
            }
        }
    }
}

/// One text message of a client; false when the socket must end.
async fn on_text(
    server: &ShareServer,
    ws: &mut WebSocket,
    role: &str,
    text: &str,
    recent: &mut std::collections::VecDeque<Instant>,
) -> bool {
    if text.len() > MAX_MSG {
        close(ws, CLOSE_TOO_BIG).await;
        return false;
    }
    if role != "remote" {
        return ws
            .send(Message::text(json!({"refused": "view-only"}).to_string()))
            .await
            .is_ok();
    }
    let Some(line) = serde_json::from_str::<Value>(text)
        .ok()
        .and_then(|m| command(&m))
    else {
        return true;
    };
    let now = Instant::now();
    let allowed = recent.len() < CMD_BURST
        || recent
            .front()
            .is_some_and(|t| now.duration_since(*t) > CMD_WINDOW);
    if allowed {
        if recent.len() == CMD_BURST {
            recent.pop_front();
        }
        recent.push_back(now);
        // the share has ended: the command has nowhere to go
        let _ = server.commands.send(line);
        true
    } else {
        ws.send(Message::text(json!({"refused": "rate limit"}).to_string()))
            .await
            .is_ok()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use super::*;

    #[test]
    fn only_next_prev_and_a_bounded_goto_are_commands() {
        assert_eq!(command(&json!({"cmd": "next"})).as_deref(), Some("next"));
        assert_eq!(
            command(&json!({"cmd": "goto", "n": 12})).as_deref(),
            Some("goto 12")
        );
        for bad in [
            json!({"cmd": "goto", "n": 10000}),
            json!({"cmd": "goto", "n": -1}),
            json!({"cmd": "goto", "n": "3"}),
            json!({"cmd": "goto", "n": 1.5}),
            json!({"cmd": "quit"}),
            json!("next"),
        ] {
            assert_eq!(command(&bad), None, "{bad}");
        }
    }

    #[test]
    fn the_audience_never_sees_the_notes_and_a_remote_does() {
        let slide = json!({"i": 1, "notes": "secret", "html": "x"});
        assert_eq!(view("audience", &slide), json!({"i": 1, "html": "x"}));
        assert_eq!(view("remote", &slide), slide);
    }

    #[tokio::test]
    async fn a_token_picks_its_role_and_a_revoked_one_picks_none() {
        let (sender, _) = mpsc::unbounded_channel();
        let tokens = HashMap::from([
            ("remote".to_owned(), "aaa".to_owned()),
            ("audience".to_owned(), "bbb".to_owned()),
        ]);
        let server = ShareServer::new(tokens, HashMap::new(), sender, CancellationToken::new());
        assert_eq!(server.role_of("bbb").as_deref(), Some("audience"));
        assert_eq!(server.role_of("ccc"), None);
        server.revoke("audience");
        assert_eq!(server.role_of("bbb"), None);
        assert_eq!(server.role_of("aaa").as_deref(), Some("remote"));
    }

    /// Serve `server` on plain TCP, taking each connection's peer address from its `x-peer`
    /// header (the real listener's TLS stream cannot be given another address). The address.
    async fn serve_plain(server: &Arc<ShareServer>) -> std::net::SocketAddr {
        async fn named_peer(mut request: Request, next: Next) -> Response {
            let peer = request.headers()["x-peer"]
                .to_str()
                .unwrap()
                .parse()
                .unwrap();
            request.extensions_mut().insert(ConnectInfo(Peer(peer)));
            next.run(request).await
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        server.answer_host(address.to_string());
        let app = server.router().layer(middleware::from_fn(named_peer));
        tokio::spawn(async move { axum::serve(listener, app).await });
        address
    }

    /// Open a socket to `address` that claims to come from `10.0.0.<host>`.
    async fn connect_from(address: std::net::SocketAddr, host: u8) -> tokio::net::TcpStream {
        let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
        let extra = format!("x-peer: 10.0.0.{host}:5000\r\n");
        let status = crate::probe::upgrade(&mut stream, &address.to_string(), &extra).await;
        assert!(status.contains("101"), "{status}");
        stream
    }

    #[tokio::test]
    async fn the_global_pre_auth_cap_holds_across_addresses() {
        let (sender, _) = mpsc::unbounded_channel();
        let tokens = HashMap::from([("remote".to_owned(), "aaa".to_owned())]);
        let server = ShareServer::new(tokens, HashMap::new(), sender, CancellationToken::new());
        let address = serve_plain(&server).await;

        // 40 sockets that never send their token: five addresses at the per-address cap of 8
        let mut waiting = Vec::new();
        for host in 1..=5 {
            for _ in 0..8 {
                waiting.push(connect_from(address, host).await);
            }
        }
        let counted = tokio::time::timeout(Duration::from_secs(4), async {
            while locked(&server.counts).pre_auth < 40 {
                tokio::task::yield_now().await;
            }
        });
        counted
            .await
            .expect("all 40 sockets are counted as waiting");

        // a sixth address has no socket of its own yet, and is refused for the pool alone
        let mut stranger = connect_from(address, 6).await;
        assert_eq!(
            crate::probe::close_code(&mut stranger).await,
            CLOSE_TOO_MANY
        );
        assert_eq!(locked(&server.counts).pre_auth, 40);
    }
}
