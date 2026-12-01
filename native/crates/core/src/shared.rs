//! The facts more than one part reads, each owned by one part and reached through the host.
//!
//! | Fact | Set by | Read by |
//! |---|---|---|
//! | [`Connector`]: opening a transport for a target | connections | kernels, files |
//! | [`Connection`]: the session's live transport | kernels | files, app |
//! | [`Opened`]: the open folder and deck | files | kernels, platform, app |
//! | [`Bus`]: publishing values to the bus | platform | kernels |
//! | [`Workspace`]: the kernel's setup code and folder choice | files | kernels |
//! | [`Plugins`]: which plugin reads a file, and whether it may open as a document | platform | files |
//! | [`PrivateSites`]: the hosts the user allowed on their private network | platform | web |
//!
//! [`Link`] is how any part reaches a target's host for one piece of work.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use futures::future::BoxFuture;
use serde_json::Value;

use crate::error::{Error, Result};
use crate::protocol::Target;
use crate::transport::Transport;

/// Opens a transport for a target: this Mac, or an SSH host (asking the page for passwords and
/// codes through `auth_prompt` when the login needs them).
pub trait Connector: Send + Sync {
    /// A new, open transport for `target`.
    fn open<'a>(&'a self, target: &'a Target) -> BoxFuture<'a, Result<Arc<dyn Transport>>>;

    /// End the opens of `target` that wait for the user (a login prompt): each fails at once.
    fn cancel_logins(&self, target: &Target);
}

/// The session's live connection: the target it was opened for and its transport.
#[derive(Clone)]
pub struct Connection {
    /// The target as connected (its `cwd` resolved).
    pub target: Target,
    /// The open transport.
    pub transport: Arc<dyn Transport>,
}

/// What is open on this Mac: a workspace folder, or a plain deck in its folder, or nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Opened {
    /// The open folder (the workspace, or the plain deck's folder).
    pub root: Option<PathBuf>,
    /// True when `root` is a workspace (it has the workspace file).
    pub workspace: bool,
    /// The deck the page edits.
    pub document: Option<PathBuf>,
}

/// The bus's writing side, for parts that publish (the kernel's bus comm).
pub trait Bus: Send + Sync {
    /// Declare `topic` of `kind` written by `writer`.
    ///
    /// # Errors
    /// The topic belongs to another writer or the kind is not a bus type.
    fn declare(&self, writer: &str, topic: &str, kind: &str) -> Result<()>;
    /// Publish `value` on `topic` as `writer`. A scalar or a table is its JSON value; an array
    /// is `{dtype, shape, data}` with `data` its little-endian bytes in base64 (docs/PROTOCOL.md).
    ///
    /// # Errors
    /// The topic was not declared by `writer`, or the value does not fit its type.
    fn publish(&self, writer: &str, topic: &str, value: Value) -> Result<()>;
}

/// Sharing a presentation with phones and other devices on the LAN, for the plugin that feeds it
/// (set by the app part, asked through the platform part's `host/share_*` service requests).
pub trait Sharing: Send + Sync {
    /// (Re)start sharing in `mode` (`remote`, `audience` or `both`) for the plugin `owner`; the
    /// shared pages wear `styles`, the plugin's stylesheets on this Mac, in order.
    ///
    /// # Errors
    /// The mode is unknown or the share listener cannot start.
    fn start<'a>(
        &'a self,
        owner: &'a str,
        mode: &'a str,
        styles: Vec<std::path::PathBuf>,
    ) -> BoxFuture<'a, Result<()>>;

    /// Hand the shared pages one slide state, already sanitised by the feeding plugin.
    ///
    /// # Errors
    /// Nothing is being shared.
    fn feed(&self, payload: Value) -> Result<()>;

    /// Invalidate the link of `role` (`remote` or `audience`) at once.
    ///
    /// # Errors
    /// The role is unknown.
    fn revoke(&self, role: &str) -> Result<()>;

    /// Stop the share the plugin `owner` started: its own `share_stop`, or its service ended, so
    /// nothing feeds the share any more. Nothing happens when `owner` shares nothing.
    fn stop<'a>(&'a self, owner: &'a str) -> BoxFuture<'a, ()>;
}

/// Called after the session connected, before the kernel starts (the workspace mirror runs
/// here); a failure fails the connect.
pub type ConnectHook =
    Arc<dyn Fn(Arc<crate::Host>, Connection) -> BoxFuture<'static, Result<()>> + Send + Sync>;

/// Called after the session's connection ended (a `disconnect`, a lost host or a new connect
/// replacing it): terminals end, watches stop, the metrics agent stops.
pub type DisconnectHook =
    Arc<dyn Fn(Arc<crate::Host>, Connection) -> BoxFuture<'static, ()> + Send + Sync>;

/// Called after what is open on this Mac changed (a workspace or deck opened, its mirror up):
/// the kernel is given the new environment.
pub type OpenedHook = Arc<dyn Fn(Arc<crate::Host>) -> BoxFuture<'static, ()> + Send + Sync>;

/// The open workspace's facts a kernel needs; the files part keeps the workspace and its manifest.
pub trait Workspace: Send + Sync {
    /// The silent code that gives a kernel on `target` its environment, import path and working
    /// folder, for what is open now (a workspace, a plain deck or nothing).
    fn kernel_setup(&self, target: &Target) -> String;

    /// Save the kernel's working-folder choice (`target` or `workspace`) in the workspace's
    /// manifest.
    ///
    /// # Errors
    /// No workspace is open, or `choice` is neither of the two.
    fn set_kernel_cwd<'a>(&'a self, choice: &'a str) -> BoxFuture<'a, Result<()>>;

    /// The target folder last chosen for `host` (`local` for this Mac) in the open workspace.
    fn target_folder(&self, host: &str) -> Option<String>;

    /// Remember `path` as the target folder chosen for `host` (`local` for this Mac); nothing is
    /// written when it is the one remembered, or when no workspace is open.
    ///
    /// # Errors
    /// The workspace's manifest could not be written.
    fn record_target<'a>(&'a self, host: &'a str, path: &'a str) -> BoxFuture<'a, Result<()>>;

    /// Write `data` to `path` under the open folder, as a page's save does (in a workspace: under
    /// its saving lock, pushed to the host mirror, announced with `file_saved`); `base` is the
    /// hash the writer read the file at (`None`: it must not exist yet). Answers the new hash.
    ///
    /// # Errors
    /// No folder is open, the path leaves it, or the file changed since `base`.
    fn write_file<'a>(
        &'a self,
        path: &'a str,
        data: Vec<u8>,
        base: Option<String>,
    ) -> BoxFuture<'a, Result<String>>;
}

/// True when `connection` is to the host `target` names.
#[must_use]
pub fn connected_to(connection: Option<&Connection>, target: &Target) -> bool {
    let name = |t: &Target| t.host.clone().unwrap_or_default();
    connection.is_some_and(|c| c.target.kind == target.kind && name(&c.target) == name(target))
}

/// A transport for one piece of work on a target's host: the session's live one when it is
/// connected to that host, else a temporary one (the connector relays any login prompt) that
/// [`Link::release`] closes.
pub struct Link {
    transport: Arc<dyn Transport>,
    temporary: bool,
}

impl Link {
    /// The link for `target`.
    ///
    /// # Errors
    /// No connector is set, or the host cannot be reached.
    pub async fn open(host: &crate::Host, target: &Target) -> Result<Self> {
        let live = host
            .connection
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(connection) = live.filter(|c| connected_to(Some(c), target)) {
            return Ok(Self {
                transport: connection.transport,
                temporary: false,
            });
        }
        let connector = host
            .connector
            .get()
            .ok_or_else(|| Error::refused("no host connections are available"))?;
        Ok(Self {
            transport: connector.open(target).await?,
            temporary: true,
        })
    }

    /// The transport.
    #[must_use]
    pub fn transport(&self) -> &dyn Transport {
        &*self.transport
    }

    /// Give the link back: a temporary transport is closed.
    pub async fn release(self) {
        if self.temporary {
            // the work's own result is the answer; a failed close leaves nothing to act on
            let _ = self.transport.close().await;
        }
    }
}

/// The plugin registry's answers about files, for the parts that open documents.
pub trait Plugins: Send + Sync {
    /// The id of the plugin whose `files` glob matches the name of `path`, if any.
    fn owner(&self, path: &str) -> Option<String>;

    /// Whether `path` may open as a document: as its owner's kind when `named` is `None`, or as
    /// the kind `named` (`<plugin>.<kind>`).
    ///
    /// # Errors
    /// No plugin reads the file, its kind opens only when named, or `named` is not a kind of a
    /// plugin; each refusal names the way out.
    fn check_open(&self, path: &str, named: Option<&str>) -> Result<()>;

    /// The answer of plugin `plugin`'s service to `<plugin>/<method>` with `params`.
    ///
    /// # Errors
    /// The plugin has no service, or the service failed or refused the call.
    fn call<'a>(
        &'a self,
        plugin: &'a str,
        method: &'a str,
        params: Value,
    ) -> BoxFuture<'a, Result<Value>>;
}

/// The site hosts the user allowed on their private network: a web theme or site on a host in
/// the private ranges is read only when its host name is in this set.
pub trait PrivateSites: Send + Sync {
    /// The allowed host names (lower case, no port), now.
    fn allowed(&self) -> BTreeSet<String>;
}
