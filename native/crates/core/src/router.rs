//! The op router: what each part registers before the server starts, and how one op runs.
//!
//! A part (ssh, kernel, files, platform, app) adds its ops, its HTTP routes, its fields of the
//! `hello` snapshot and its start, page, connect, disconnect, opened and shutdown hooks to a [`Registry`]. The core never names a
//! part: an op whose name nobody registered is answered with an `error` event.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use axum::Router;
use futures::future::BoxFuture;
use serde_json::{Map, Value, json};

use crate::error::{Error, Result};
use crate::host::Host;
use crate::pages::Page;
use crate::protocol::Op;
use crate::shared::{ConnectHook, DisconnectHook, OpenedHook};

/// One op message from a page, with the page that sent it and the host it runs on.
#[derive(Clone)]
pub struct OpCall {
    /// The message as the page sent it (its `op` field included).
    pub message: Value,
    /// The page that sent it (connection-scoped answers go to it only).
    pub page: Arc<Page>,
    /// The host.
    pub host: Arc<Host>,
}

impl OpCall {
    /// The message as its protocol type.
    ///
    /// # Errors
    /// The message does not have the fields the protocol states for `T`.
    pub fn parse<T: Op>(&self) -> Result<T> {
        Ok(T::deserialize(&self.message)?)
    }
}

/// The handler of one op: it runs as its own task, and its error becomes an `error` event.
pub type OpHandler = Arc<dyn Fn(OpCall) -> BoxFuture<'static, Result<()>> + Send + Sync>;
/// A field of the `hello` snapshot, read when a page connects.
pub type HelloField = Arc<dyn Fn(&Host) -> Value + Send + Sync>;
/// Called when a page connects (after its `hello` is queued) or leaves.
pub type PageHook = Arc<dyn Fn(&Arc<Host>, &Arc<Page>) + Send + Sync>;
/// Called once when the host is made, before it serves: a part puts its shared facts on the host.
pub type StartHook = Arc<dyn Fn(&Arc<Host>) + Send + Sync>;
/// Called once at shutdown, after the running ops are cancelled, in registration order.
pub type ShutdownHook = Arc<dyn Fn(Arc<Host>) -> BoxFuture<'static, ()> + Send + Sync>;

/// Everything the parts contribute to the server.
#[derive(Default)]
pub struct Registry {
    pub(crate) ops: HashMap<&'static str, OpHandler>,
    pub(crate) ordered: HashSet<&'static str>,
    pub(crate) routes: Router<Arc<Host>>,
    pub(crate) hello: Vec<(&'static str, HelloField)>,
    pub(crate) on_open: Vec<PageHook>,
    pub(crate) on_close: Vec<PageHook>,
    pub(crate) on_start: Vec<StartHook>,
    pub(crate) on_shutdown: Vec<ShutdownHook>,
    pub(crate) on_connect: Vec<ConnectHook>,
    pub(crate) on_disconnect: Vec<DisconnectHook>,
    pub(crate) on_opened: Vec<OpenedHook>,
}

impl Registry {
    /// Handle op `T` with `handler`, which receives the parsed message and the call.
    ///
    /// # Panics
    /// When `T` already has a handler: two parts claiming one op is a wiring defect.
    pub fn op<T, F, Fut>(&mut self, handler: F) -> &mut Self
    where
        T: Op + Send + 'static,
        F: Fn(T, OpCall) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<()>> + Send + 'static,
    {
        let handler = Arc::new(handler);
        let run: OpHandler = Arc::new(move |call: OpCall| {
            let handler = Arc::clone(&handler);
            Box::pin(async move { handler(call.parse::<T>()?, call).await })
        });
        let previous = self.ops.insert(T::NAME, run);
        assert!(previous.is_none(), "op {} registered twice", T::NAME);
        self
    }

    /// Handle op `T` like [`Registry::op`], but one page's `T` calls run one after another in
    /// the order the page sent them (keystrokes must reach a terminal in order); the page's other
    /// ops are not held back by them.
    ///
    /// # Panics
    /// When `T` already has a handler.
    pub fn ordered_op<T, F, Fut>(&mut self, handler: F) -> &mut Self
    where
        T: Op + Send + 'static,
        F: Fn(T, OpCall) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<()>> + Send + 'static,
    {
        self.ordered.insert(T::NAME);
        self.op(handler)
    }

    /// Serve `routes` (paths under the guarded prefixes get the token and Origin rules).
    pub fn routes(&mut self, routes: Router<Arc<Host>>) -> &mut Self {
        self.routes = std::mem::take(&mut self.routes).merge(routes);
        self
    }

    /// Add `key` to every `hello`, with the value `field` reads when the page connects.
    pub fn hello(&mut self, key: &'static str, field: HelloField) -> &mut Self {
        self.hello.push((key, field));
        self
    }

    /// Call `hook` whenever a page connects.
    pub fn on_page_open(&mut self, hook: PageHook) -> &mut Self {
        self.on_open.push(hook);
        self
    }

    /// Call `hook` whenever a page leaves.
    pub fn on_page_close(&mut self, hook: PageHook) -> &mut Self {
        self.on_close.push(hook);
        self
    }

    /// Call `hook` after every connect (see [`ConnectHook`]).
    pub fn on_connect(&mut self, hook: ConnectHook) -> &mut Self {
        self.on_connect.push(hook);
        self
    }

    /// Call `hook` after every end of the session's connection (see [`DisconnectHook`]).
    pub fn on_disconnect(&mut self, hook: DisconnectHook) -> &mut Self {
        self.on_disconnect.push(hook);
        self
    }

    /// Call `hook` after every change of what is open (see [`OpenedHook`]).
    pub fn on_opened(&mut self, hook: OpenedHook) -> &mut Self {
        self.on_opened.push(hook);
        self
    }

    /// Call `hook` once when the host is made (see [`StartHook`]).
    pub fn on_start(&mut self, hook: StartHook) -> &mut Self {
        self.on_start.push(hook);
        self
    }

    /// Call `hook` at shutdown.
    pub fn on_shutdown(&mut self, hook: ShutdownHook) -> &mut Self {
        self.on_shutdown.push(hook);
        self
    }
}

/// Run one op message. A failure becomes an `error` event that carries the request's `root`,
/// `path` and `tag` when it had them (a page with several requests in flight knows which one
/// failed); a failed `execute` also emits `done`, so the cell never stays running in any page.
pub(crate) async fn run_op(handler: Option<OpHandler>, call: OpCall) {
    let message = call.message.clone();
    let host = Arc::clone(&call.host);
    let outcome = match handler {
        Some(handler) => handler(call).await,
        None => Err(Error::refused(match message["op"].as_str() {
            Some(op) => format!("unknown op '{op}'"),
            None => "the message has no op".to_owned(),
        })),
    };
    if let Err(error) = outcome {
        host.pages.emit(&error_event(&message, &error));
        if message["op"] == "execute" && message.get("cell").is_some_and(|cell| !cell.is_null()) {
            host.pages.emit(&json!({
                "ev": "done", "cell": message["cell"], "status": "error", "count": null, "ms": 0
            }));
        }
    }
}

fn error_event(message: &Value, error: &Error) -> Value {
    let mut event = Map::new();
    event.insert("ev".into(), "error".into());
    event.insert("msg".into(), error.to_string().into());
    event.insert(
        "op".into(),
        message.get("op").cloned().unwrap_or(Value::Null),
    );
    for key in ["root", "path", "tag"] {
        if let Some(value) = message.get(key) {
            event.insert(key.into(), value.clone());
        }
    }
    if let Error::PrivateSite { host, address } = error {
        event.insert(
            "private_site".into(),
            json!({"host": host, "address": address}),
        );
    }
    Value::Object(event)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_event_names_the_op_and_the_file_it_was_about() {
        let message = json!({"op": "read_file", "path": "a.py", "tag": "t", "target": {}});
        let event = error_event(
            &message,
            &Error::refused("file not found on the host: a.py"),
        );
        assert_eq!(
            event,
            json!({"ev": "error", "msg": "file not found on the host: a.py", "op": "read_file",
                   "path": "a.py", "tag": "t"})
        );
    }

    #[test]
    fn an_error_event_for_a_private_site_carries_its_host_and_address_apart_from_the_message() {
        let message = json!({"op": "web_open", "tag": "w", "site": "https://nas.example/"});
        let error = Error::PrivateSite {
            host: "nas.example".into(),
            address: "10.0.0.5".into(),
        };
        let event = error_event(&message, &error);
        assert_eq!(
            event["private_site"],
            json!({"host": "nas.example", "address": "10.0.0.5"})
        );
        assert_eq!(
            event["msg"],
            "nas.example is on a private network (10.0.0.5) and was not allowed"
        );
    }
}
