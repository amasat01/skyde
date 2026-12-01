//! The host: the shared state every op and route sees, and its start-up and shutdown.

use std::collections::BTreeSet;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use base64::Engine;
use futures::future::BoxFuture;
use serde_json::{Map, Value};
use tokio::sync::mpsc;
use tokio::task::JoinSet;

use crate::error::Result;
use crate::pages::{Frame, Page, Pages};
use crate::protocol::Event;
use crate::router::{OpCall, Registry, run_op};
use crate::shared::{
    Bus, Connection, Connector, Opened, Plugins, PrivateSites, Sharing, Workspace,
};
use crate::state::SessionState;

/// What the host is started with.
#[derive(Debug, Clone)]
pub struct Config {
    /// The folder of the page (`frontend/`).
    pub frontend: PathBuf,
    /// The per-run token every guarded request must carry.
    pub token: String,
    /// The app's own state folder (trust list, plugin caches, share files).
    pub state_dir: PathBuf,
    /// The deck or folder the host opens at start (`skyde-host <deck>`); read by the files part.
    pub deck: Option<PathBuf>,
    /// The folder plugins are discovered in (`--plugins`); read by the platform part.
    pub plugins: PathBuf,
    /// The address the share listener binds (`--share-bind`) instead of the LAN one; read by the
    /// app part.
    pub share_bind: Option<IpAddr>,
    /// Whether the Mac's appearance settings are read and sent to pages (`--appearance off` turns
    /// it off); read by the app part.
    pub appearance: bool,
    /// Whether the app opens its window on the page (`--no-browser` keeps it headless, as tests
    /// run it); read by the app part.
    pub open_window: bool,
    /// The app's own Python (`--python`, else `python3` from PATH): the plugins' local service
    /// halves run with it, and a deck may always name it; read by the platform part.
    pub python: String,
}

impl Config {
    /// A fresh per-run token: 16 random bytes, URL-safe base64 without padding.
    ///
    /// # Errors
    /// The system's random source failed.
    pub fn new_token() -> std::io::Result<String> {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(std::io::Error::other)?;
        Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
    }
}

/// The running host. Parts keep an `Arc<Host>` and reach the pages and the session through it.
pub struct Host {
    /// The start-up configuration.
    pub config: Config,
    /// The connected pages.
    pub pages: Pages,
    /// The session state snapshot.
    pub state: SessionState,
    /// The page server's own address, set when it starts serving; a proxied `{web}` item may not
    /// point at its port.
    pub address: OnceLock<SocketAddr>,
    /// The origin of the web listener (proxied `{web}` items), set by the part that starts it;
    /// the pages' CSP allows frames from it only.
    pub web_origin: OnceLock<String>,
    /// Opens transports (set once by the connections part).
    pub connector: OnceLock<Arc<dyn Connector>>,
    /// The session's live connection (kept by the kernels part).
    pub connection: Mutex<Option<Connection>>,
    /// What is open on this Mac (kept by the files part).
    pub opened: Mutex<Opened>,
    /// The bus's writing side (set once by the platform part).
    pub bus: OnceLock<Arc<dyn Bus>>,
    /// The workspace's facts for the kernel (set once by the files part).
    pub workspace: OnceLock<Arc<dyn Workspace>>,
    /// The plugin registry's answers about files (set once by the platform part).
    pub plugins: OnceLock<Arc<dyn Plugins>>,
    /// The interpreters of this Mac a deck may name: every path a local `pythons` listing found
    /// (added by the connections part, read by the platform part's `host/pythons`).
    pub pythons: Mutex<BTreeSet<String>>,
    /// The hosts the user allowed on their private network (set once by the platform part).
    pub private_sites: OnceLock<Arc<dyn PrivateSites>>,
    /// Sharing with other devices (set once by the app part).
    pub sharing: OnceLock<Arc<dyn Sharing>>,
    registry: Registry,
    ops: Mutex<JoinSet<()>>,
}

impl Host {
    /// A host with the parts' contributions in `registry`, its start hooks run.
    #[must_use]
    pub fn new(config: Config, registry: Registry) -> Arc<Self> {
        // the app's own interpreter is always one a deck may name
        let allowed = BTreeSet::from([config.python.clone()]);
        let host = Arc::new(Self {
            config,
            pages: Pages::default(),
            state: SessionState::default(),
            address: OnceLock::new(),
            web_origin: OnceLock::new(),
            connector: OnceLock::new(),
            connection: Mutex::default(),
            opened: Mutex::default(),
            bus: OnceLock::new(),
            workspace: OnceLock::new(),
            plugins: OnceLock::new(),
            pythons: Mutex::new(allowed),
            private_sites: OnceLock::new(),
            sharing: OnceLock::new(),
            registry,
            ops: Mutex::default(),
        });
        for hook in &host.registry.on_start {
            hook(&host);
        }
        host
    }

    /// Send `event` to every page.
    pub fn emit(&self, event: &Value) {
        self.pages.emit(event);
    }

    /// Send the typed `event` to every page, with its `ev` name.
    ///
    /// # Panics
    /// When `E` does not serialize to an object: every event type is a struct (a wiring defect).
    pub fn send<E: Event>(&self, event: &E) {
        self.pages.emit(&event_value(event));
    }

    /// Merge `patch` into the session state and announce the new state to every page.
    pub fn set_state(&self, patch: Map<String, Value>) {
        let event = self.state.patch(patch);
        self.pages.emit(&event);
    }

    /// The parts' HTTP routes.
    pub(crate) fn routes(&self) -> axum::Router<Arc<Host>> {
        self.registry.routes.clone()
    }

    /// A page connected: register it, queue its `hello` and run the page-open hooks.
    pub(crate) fn open_page(self: &Arc<Self>, editor: bool) -> Arc<Page> {
        let page = self.pages.open(editor);
        let mut hello = Map::new();
        hello.insert("ev".into(), "hello".into());
        hello.insert("state".into(), self.state.event());
        for (key, field) in &self.registry.hello {
            hello.insert((*key).into(), field(self));
        }
        page.put(Frame::Event(Value::Object(hello)));
        for hook in &self.registry.on_open {
            hook(self, &page);
        }
        page
    }

    /// A page left: unregister it, end its ordered-op queue once drained, and run the page-close
    /// hooks.
    pub(crate) fn close_page(self: &Arc<Self>, page: &Arc<Page>) {
        self.pages.close(page);
        page.ordered
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        for hook in &self.registry.on_close {
            hook(self, page);
        }
    }

    /// Start one op message from `page` as its own task, so a long `execute` never blocks an
    /// `interrupt`; an ordered op instead joins the page's queue, which runs them one at a time.
    pub(crate) fn start_op(self: &Arc<Self>, message: Value, page: &Arc<Page>) {
        let name = message["op"].as_str().unwrap_or_default();
        let handler = self.registry.ops.get(name).cloned();
        let ordered = self.registry.ordered.contains(name);
        let call = OpCall {
            message,
            page: Arc::clone(page),
            host: Arc::clone(self),
        };
        let mut ops = self.ops.lock().unwrap_or_else(PoisonError::into_inner);
        while ops.try_join_next().is_some() {} // forget the ops that finished
        if !ordered {
            ops.spawn(run_op(handler, call));
            return;
        }
        let mut queue = page.ordered.lock().unwrap_or_else(PoisonError::into_inner);
        let sender = queue.get_or_insert_with(|| {
            let (sender, mut receiver) = mpsc::unbounded_channel::<BoxFuture<'static, ()>>();
            // the queue's task lives with the other ops, so a shutdown cancels it with them
            ops.spawn(async move {
                while let Some(op) = receiver.recv().await {
                    op.await;
                }
            });
            sender
        });
        // the receiver lives until the page closes or the host shuts down: then the op is moot
        let _ = sender.send(Box::pin(run_op(handler, call)));
    }

    /// The session connected over `connection`: run the connect hooks in registration order.
    ///
    /// # Errors
    /// The first hook that failed; the connect fails with it.
    pub async fn connected(self: &Arc<Self>, connection: &Connection) -> Result<()> {
        for hook in &self.registry.on_connect {
            hook(Arc::clone(self), connection.clone()).await?;
        }
        Ok(())
    }

    /// The session's `connection` ended: run the disconnect hooks in registration order.
    pub async fn disconnected(self: &Arc<Self>, connection: &Connection) {
        for hook in &self.registry.on_disconnect {
            hook(Arc::clone(self), connection.clone()).await;
        }
    }

    /// What is open on this Mac changed: run the opened hooks in registration order.
    pub async fn opened_changed(self: &Arc<Self>) {
        for hook in &self.registry.on_opened {
            hook(Arc::clone(self)).await;
        }
    }

    /// Stop: cancel the running ops and wait for each to finish its cleanup (one may still be
    /// killing its command), then run the parts' shutdown hooks in order.
    pub async fn shutdown(self: &Arc<Self>) {
        let mut running =
            std::mem::take(&mut *self.ops.lock().unwrap_or_else(PoisonError::into_inner));
        running.shutdown().await;
        for hook in &self.registry.on_shutdown {
            hook(Arc::clone(self)).await;
        }
    }
}

/// `event` as the JSON object a page receives: its fields with `ev` set to its name.
///
/// # Panics
/// When `E` does not serialize to an object (every event type is a struct).
pub fn event_value<E: Event>(event: &E) -> Value {
    let Ok(Value::Object(mut fields)) = serde_json::to_value(event) else {
        panic!("event {} does not serialize to an object", E::NAME)
    };
    fields.insert("ev".into(), E::NAME.into());
    Value::Object(fields)
}
