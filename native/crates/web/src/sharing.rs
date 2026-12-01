//! Sharing a presentation with phones and other devices on the LAN: the `Sharing` fact.
//!
//! At most one share runs. It is an HTTPS listener inside the host (see `share_server`) with a
//! fresh random token per role; the links carry the token in the URL fragment, which a browser
//! never sends to a server or in a Referer. The listener takes slide payloads from the feeding
//! plugin (which sanitises them first) and gives back only `next|prev|goto N`, passed on as
//! `remote_nav` events to the plugin that started the share. Kernel outputs, errors, folders and
//! host names never go through here.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use futures::future::BoxFuture;
use rustls::ServerConfig;
use serde_json::{Value, json};
use skyde_core::Host;
use skyde_core::error::{Error, Result};
use skyde_core::shared::Sharing;
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::share_server::ShareServer;
use crate::tls_listener::{Peer, TlsListener};
use crate::tokens::new_token;
use crate::{cert, pages};

/// Seconds a share link works.
const TTL: Duration = Duration::from_hours(12);

/// The roles a mode offers links for.
fn roles_of(mode: &str) -> Result<&'static [&'static str]> {
    match mode {
        "remote" => Ok(&["remote"]),
        "audience" => Ok(&["audience"]),
        "both" => Ok(&["remote", "audience"]),
        other => Err(Error::refused(format!(
            "unknown share mode {other:?}: remote, audience or both"
        ))),
    }
}

/// The address other devices on the LAN reach this machine on (no packet is sent); loopback when
/// there is none.
fn lan_ip() -> IpAddr {
    let probe = UdpSocket::bind("0.0.0.0:0").and_then(|socket| {
        // a UDP connect only picks a route; nothing is sent
        socket.connect("10.255.255.255:1")?;
        socket.local_addr()
    });
    probe.map_or_else(|_| IpAddr::from([127, 0, 0, 1]), |address| address.ip())
}

struct Running {
    server: Arc<ShareServer>,
    stop: CancellationToken,
}

#[derive(Default)]
struct State {
    /// The plugin that started the newest share: its page half receives the share events.
    owner: Option<String>,
    /// The `share` event the pages show (links, fingerprint) while sharing.
    info: Option<Value>,
    running: Option<Running>,
}

/// The share listener and its state.
pub struct SharingImpl {
    host: Weak<Host>,
    bind: Option<IpAddr>,
    frontend: PathBuf,
    cert_dir: PathBuf,
    port: AtomicU16,
    state: Mutex<State>,
    me: Weak<Self>,
}

impl SharingImpl {
    /// Sharing for `host`, listening on `bind` (`None`: the LAN address), wearing the stylesheets
    /// of `frontend`, keeping its certificate in `cert_dir`.
    #[must_use]
    pub fn new(
        host: Weak<Host>,
        bind: Option<IpAddr>,
        frontend: PathBuf,
        cert_dir: PathBuf,
    ) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            host,
            bind,
            frontend,
            cert_dir,
            port: AtomicU16::new(0),
            state: Mutex::default(),
            me: me.clone(),
        })
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn emit(&self, event: &Value) {
        if let Some(host) = self.host.upgrade() {
            host.emit(event);
        }
    }

    /// The share listener's port while sharing (0 otherwise): no `{web}` item may proxy to it.
    #[must_use]
    pub fn port(&self) -> u16 {
        self.port.load(Ordering::Relaxed)
    }

    /// The newest `share` event, for a page that connects now; `None` before any share.
    #[must_use]
    pub fn latest(&self) -> Option<Value> {
        let state = self.state();
        match (&state.info, &state.owner) {
            (Some(info), _) => Some(info.clone()),
            (None, Some(owner)) => Some(json!({"ev": "share", "to": owner, "on": false})),
            (None, None) => None,
        }
    }

    /// The TLS settings for `cert`.
    fn tls(cert: cert::Cert) -> Result<Arc<ServerConfig>> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
            .and_then(|builder| {
                builder
                    .with_no_client_auth()
                    .with_single_cert(cert.chain, cert.key)
            })
            .map_err(|e| Error::refused(format!("sharing did not start: {e}")))?;
        Ok(Arc::new(config))
    }

    async fn launch(&self, owner: &str, mode: &str, styles: &[PathBuf]) -> Result<()> {
        let roles = roles_of(mode)?;
        let ip = self.bind.unwrap_or_else(lan_ip);
        let cert = cert::load_or_make(&self.cert_dir, ip)?;
        let fingerprint = cert.fingerprint.clone();
        let tcp = TcpListener::bind(SocketAddr::new(ip, 0)).await?;
        let port = tcp.local_addr()?.port();
        let tokens: HashMap<String, String> = roles
            .iter()
            .map(|r| ((*r).to_owned(), new_token()))
            .collect();
        let (commands, mut forwarded) = mpsc::unbounded_channel();
        let stop = CancellationToken::new();
        let server = ShareServer::new(
            tokens.clone(),
            pages::load(&self.frontend, styles)?,
            commands,
            stop.clone(),
        );
        server.answer_host(format!("{ip}:{port}"));
        let listener = TlsListener::start(tcp, Self::tls(cert)?, stop.clone())?;
        let app = server
            .router()
            .into_make_service_with_connect_info::<Peer>();
        let ending = stop.clone();
        tokio::spawn(async move {
            // the serve loop ends with the stop; a listener error ends the share the same way
            let serving =
                axum::serve(listener, app).with_graceful_shutdown(ending.cancelled_owned());
            let _ = serving.await;
        });
        let (navigating, nav_stop, me) = (owner.to_owned(), stop.clone(), self.me.clone());
        tokio::spawn(async move {
            // one deadline for the whole share: a command must not push it back
            let lifetime = tokio::time::sleep(TTL);
            tokio::pin!(lifetime);
            loop {
                tokio::select! {
                    () = nav_stop.cancelled() => return,
                    () = &mut lifetime => {
                        // tokens are short-lived: the share ends with them
                        if let Some(sharing) = me.upgrade() { sharing.end(); }
                        return;
                    }
                    line = forwarded.recv() => {
                        let Some(cmd) = line else { return };
                        if let Some(sharing) = me.upgrade() {
                            sharing.emit(&json!({"ev": "remote_nav", "to": navigating, "cmd": cmd}));
                        }
                    }
                }
            }
        });
        let url = |path: &str, role: &str| {
            tokens
                .get(role)
                .map(|t| format!("https://{ip}:{port}/{path}#{t}"))
        };
        self.port.store(port, Ordering::Relaxed);
        let info = json!({
            "ev": "share", "to": owner, "on": true, "mode": mode, "fp": fingerprint,
            "remote": url("r", "remote"), "audience": url("v", "audience"),
        });
        {
            let mut state = self.state();
            state.info = Some(info.clone());
            state.running = Some(Running { server, stop });
        }
        self.emit(&info);
        Ok(())
    }

    /// End the share, whoever runs it: close its sockets and tell the pages when it was on.
    pub(crate) fn end(&self) {
        let (running, had) = {
            let mut state = self.state();
            (state.running.take(), state.info.take())
        };
        if let Some(running) = running {
            running.stop.cancel();
        }
        self.port.store(0, Ordering::Relaxed);
        if let (Some(_), Some(latest)) = (had, self.latest()) {
            self.emit(&latest);
        }
    }
}

impl Sharing for SharingImpl {
    fn start<'a>(
        &'a self,
        owner: &'a str,
        mode: &'a str,
        styles: Vec<PathBuf>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            self.end();
            self.state().owner = Some(owner.to_owned());
            if let Err(error) = self.launch(owner, mode, &styles).await {
                self.end();
                return Err(error);
            }
            Ok(())
        })
    }

    fn feed(&self, payload: Value) -> Result<()> {
        let state = self.state();
        let running = state
            .running
            .as_ref()
            .ok_or_else(|| Error::refused("nothing is being shared: start the share first"))?;
        running.server.feed(payload);
        Ok(())
    }

    fn revoke(&self, role: &str) -> Result<()> {
        if !matches!(role, "remote" | "audience") {
            return Err(Error::refused(format!(
                "unknown role {role:?}: remote or audience"
            )));
        }
        // the page learns the links only from the `share` event, so a share that has not been
        // announced has no link anyone could hold
        let changed = {
            let mut state = self.state();
            let State { running, info, .. } = &mut *state;
            let (Some(running), Some(info)) = (running.as_ref(), info.as_mut()) else {
                return Ok(());
            };
            running.server.revoke(role);
            info[role] = Value::Null;
            info.clone()
        };
        self.emit(&changed);
        Ok(())
    }

    fn stop<'a>(&'a self, owner: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let owns = {
                let state = self.state();
                state.running.is_some() && state.owner.as_deref() == Some(owner)
            };
            if owns {
                self.end();
            }
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use std::collections::VecDeque;

    use skyde_core::pages::{Frame, Page};
    use tokio::net::TcpStream;
    use tokio_rustls::client::TlsStream;

    use super::*;
    use crate::probe;

    /// A share listener on loopback with a host and one open page to read the events from.
    struct Show {
        sharing: Arc<SharingImpl>,
        // the share's events go through the host's pages: it lives as long as the share
        _host: Arc<Host>,
        page: Arc<Page>,
        events: VecDeque<Value>,
        cert_dir: PathBuf,
        _folder: tempfile::TempDir,
    }

    impl Show {
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            let (frontend, cert_dir) = (folder.path().join("frontend"), folder.path().join("cert"));
            probe::write_frontend(&frontend);
            let host = probe::host(folder.path());
            let page = host.pages.open(true);
            let loopback = Some(IpAddr::from([127, 0, 0, 1]));
            let sharing =
                SharingImpl::new(Arc::downgrade(&host), loopback, frontend, cert_dir.clone());
            Self {
                sharing,
                _host: host,
                page,
                events: VecDeque::new(),
                cert_dir,
                _folder: folder,
            }
        }

        /// Start a remote-mode share for `owner` and let its tasks begin, so that the lifetime
        /// is counted from now.
        async fn start(&self, owner: &str) {
            self.sharing.start(owner, "remote", vec![]).await.unwrap();
            for _ in 0..10 {
                tokio::task::yield_now().await;
            }
        }

        /// The next event the pages were sent.
        async fn event(&mut self) -> Value {
            while self.events.is_empty() {
                let batch = tokio::time::timeout(Duration::from_secs(10), self.page.next_batch())
                    .await
                    .expect("the page was sent no event in time")
                    .expect("the page was dropped");
                for frame in batch {
                    if let Frame::Event(event) = frame {
                        self.events.push_back(event);
                    }
                }
            }
            self.events.pop_front().unwrap()
        }

        /// The port and the token of the remote link of the running share.
        fn remote_link(&self) -> (u16, String) {
            let link = self.sharing.latest().unwrap()["remote"]
                .as_str()
                .unwrap()
                .to_owned();
            let (authority, rest) = link
                .strip_prefix("https://")
                .unwrap()
                .split_once('/')
                .unwrap();
            let port = authority.rsplit_once(':').unwrap().1.parse().unwrap();
            (port, rest.split_once('#').unwrap().1.to_owned())
        }

        /// A TLS connection to the share on `port`, trusting the share's own certificate.
        async fn tls(&self, port: u16) -> TlsStream<TcpStream> {
            let cert = cert::load_or_make(&self.cert_dir, IpAddr::from([127, 0, 0, 1])).unwrap();
            let mut roots = rustls::RootCertStore::empty();
            roots.add(cert.chain[0].clone()).unwrap();
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            let config = rustls::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_root_certificates(roots)
                .with_no_client_auth();
            let name =
                rustls::pki_types::ServerName::IpAddress(IpAddr::from([127, 0, 0, 1]).into());
            let tcp = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            tokio_rustls::TlsConnector::from(Arc::new(config))
                .connect(name, tcp)
                .await
                .unwrap()
        }

        /// A remote that joins with its token and sends `cmd` (kept open until dropped).
        async fn remote_sends(&self, cmd: &str) -> TlsStream<TcpStream> {
            let (port, token) = self.remote_link();
            let mut stream = self.tls(port).await;
            let status = probe::upgrade(&mut stream, &format!("127.0.0.1:{port}"), "").await;
            assert!(status.contains("101"), "{status}");
            probe::send_text(&mut stream, &json!({"token": token}).to_string()).await;
            probe::send_text(&mut stream, &json!({"cmd": cmd}).to_string()).await;
            stream
        }
    }

    /// Move the clock `by` ahead at once and let the tasks that were waiting for it run; the
    /// clock runs again afterwards, so the real sockets of a test are not starved.
    async fn skip(by: Duration) {
        tokio::time::pause();
        tokio::time::advance(by).await;
        tokio::time::resume();
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test]
    async fn a_share_ends_when_its_lifetime_of_twelve_hours_is_over() {
        let mut show = Show::new();
        show.start("feeder").await;
        assert_eq!(show.event().await["on"], true);
        let (port, _) = show.remote_link();

        skip(Duration::from_hours(12) - Duration::from_secs(1)).await;
        assert_eq!(
            show.sharing.port(),
            port,
            "the share still runs a second before"
        );

        skip(Duration::from_secs(2)).await;
        assert_eq!(
            show.event().await,
            json!({"ev": "share", "to": "feeder", "on": false})
        );
        assert_eq!(show.sharing.port(), 0);
        let refused = TcpStream::connect(("127.0.0.1", port)).await;
        assert!(refused.is_err(), "the share's socket is closed with it");
    }

    #[tokio::test]
    async fn a_remote_that_keeps_navigating_does_not_extend_the_lifetime() {
        let mut show = Show::new();
        show.start("feeder").await;
        assert_eq!(show.event().await["on"], true);

        skip(Duration::from_hours(6)).await;
        let _remote = show.remote_sends("next").await;
        assert_eq!(show.event().await["cmd"], "next");

        // 12 h after the start, 6 h after the command
        skip(Duration::from_hours(6) + Duration::from_secs(1)).await;
        assert_eq!(show.event().await["on"], false);
        assert_eq!(show.sharing.port(), 0);
    }

    #[tokio::test]
    async fn the_share_events_go_to_the_plugin_that_started_the_share() {
        let mut show = Show::new();
        assert_eq!(
            show.sharing.latest(),
            None,
            "before any share a page is told nothing"
        );

        show.start("feeder").await;
        assert_eq!(show.event().await["to"], "feeder");
        let _remote = show.remote_sends("next").await;
        assert_eq!(
            show.event().await,
            json!({"ev": "remote_nav", "to": "feeder", "cmd": "next"})
        );

        // a share another plugin starts is that plugin's: the old one is told it ended first
        show.start("second").await;
        assert_eq!(
            show.event().await,
            json!({"ev": "share", "to": "feeder", "on": false})
        );
        assert_eq!(show.event().await["to"], "second");
        let _remote = show.remote_sends("prev").await;
        assert_eq!(
            show.event().await,
            json!({"ev": "remote_nav", "to": "second", "cmd": "prev"})
        );

        // only the plugin that runs the share stops it
        show.sharing.stop("feeder").await;
        assert!(
            show.sharing
                .latest()
                .is_some_and(|share| share["on"] == true)
        );
        show.sharing.stop("second").await;
        let ended = json!({"ev": "share", "to": "second", "on": false});
        assert_eq!(show.event().await, ended);
        assert_eq!(show.sharing.latest(), Some(ended));
    }
}
