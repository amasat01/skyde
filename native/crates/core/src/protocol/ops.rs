//! The ops a page sends over the WebSocket (docs/PROTOCOL.md, "WebSocket", page to host).
//!
//! One struct per op; the `op` key itself is the type's [`Op::NAME`](super::Op::NAME). A field
//! that the protocol calls optional is an `Option` and may be absent.

use std::collections::HashMap;

use serde::Deserialize;
use serde_json::Value;

use super::{BusType, Root, Target};

/// (Re)connect to a target and start its kernel.
#[derive(Debug, Deserialize)]
pub struct Connect {
    /// Where to connect.
    pub target: Target,
}
op_name!(Connect, "connect");

/// The user's answer to an `auth_prompt` event.
#[derive(Debug, Deserialize)]
pub struct AuthReply {
    /// The prompt's id.
    pub id: u64,
    /// One answer per prompt line; an empty list cancels the login.
    #[serde(default)]
    pub answers: Vec<String>,
}
op_name!(AuthReply, "auth_reply");

/// Run a cell's code on a kernel.
#[derive(Debug, Deserialize)]
pub struct Execute {
    /// The cell's id; its `output` and `done` events carry it.
    pub cell: String,
    /// The source text to run.
    pub code: String,
    /// Seconds after which the run is cut off with status `timeout`.
    #[serde(default)]
    pub timeout: Option<f64>,
    /// A kernelspec name or language other than python: that kernel runs the code.
    #[serde(default)]
    pub lang: Option<String>,
}
op_name!(Execute, "execute");

/// Interrupt the running cell.
#[derive(Debug, Deserialize)]
pub struct Interrupt {
    /// Which kernel; absent means the python kernel.
    #[serde(default)]
    pub lang: Option<String>,
}
op_name!(Interrupt, "interrupt");

/// Restart a kernel.
#[derive(Debug, Deserialize)]
pub struct Restart {
    /// Which kernel; absent means the python kernel.
    #[serde(default)]
    pub lang: Option<String>,
}
op_name!(Restart, "restart");

/// Ask the python kernel for its environment and variables; answered by a `kernel_inspect`
/// event.
#[derive(Debug, Deserialize)]
pub struct KernelInspect {}
op_name!(KernelInspect, "kernel_inspect");

/// Stop the kernel and keep the connection.
#[derive(Debug, Deserialize)]
pub struct Shutdown {}
op_name!(Shutdown, "shutdown");

/// Close the connection; the kernel keeps running.
#[derive(Debug, Deserialize)]
pub struct Disconnect {}
op_name!(Disconnect, "disconnect");

/// Choose which folder the kernel works in.
#[derive(Debug, Deserialize)]
pub struct SetKernelCwd {
    /// `target` (the target folder) or `workspace` (the open workspace); the workspace refuses
    /// any other choice by name.
    pub cwd: String,
}
op_name!(SetKernelCwd, "set_kernel_cwd");

/// Send silent setup code to the kernel.
#[derive(Debug, Deserialize)]
pub struct Setup {
    /// The code to run, without execution history or output.
    pub code: String,
}
op_name!(Setup, "setup");

/// Open a `{web}` item of the deck, or a site, through the host's proxy.
#[derive(Debug, Deserialize)]
pub struct WebOpen {
    /// The item's id.
    pub id: String,
    /// The port of the app on the target (none for a site).
    #[serde(default)]
    pub port: u16,
    /// Whether the app is served under the `/web/<id>/` prefix itself.
    #[serde(default)]
    pub base: Option<bool>,
    /// A site to show instead of an app: an http(s) URL, a `file:` URL of a document in a folder
    /// of the workspace or of the host's state, or `about:blank`.
    #[serde(default)]
    pub site: Option<String>,
    /// With `site`: a script added to the site's HTML documents.
    #[serde(default)]
    pub script: Option<String>,
}
op_name!(WebOpen, "web_open");

/// A value a page sets in the kernel: a number, a boolean or a string.
#[derive(Debug, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum Scalar {
    /// A true or false.
    Bool(bool),
    /// A whole number.
    Int(i64),
    /// A number with a fraction.
    Float(f64),
    /// A piece of text.
    Text(String),
}

/// Set a variable in the kernel's namespace.
#[derive(Debug, Deserialize)]
pub struct SetVar {
    /// The variable's name (an identifier).
    pub name: String,
    /// Its new value.
    pub value: Scalar,
}
op_name!(SetVar, "set_var");

/// Find the Pythons on a host.
#[derive(Debug, Deserialize)]
pub struct ListPythons {
    /// The host to search (its `python` is ignored).
    pub target: Target,
}
op_name!(ListPythons, "list_pythons");

/// List a folder.
#[derive(Debug, Deserialize)]
pub struct ListDir {
    /// The host; not needed for the workspace root.
    #[serde(default)]
    pub target: Option<Target>,
    /// The folder; empty or absent means the target's working folder, else home.
    #[serde(default)]
    pub path: Option<String>,
    /// A page-chosen label the answer echoes.
    #[serde(default)]
    pub tag: Option<String>,
    /// Which tree to list.
    #[serde(default)]
    pub root: Root,
}
op_name!(ListDir, "list_dir");

/// Read a text file.
#[derive(Debug, Deserialize)]
pub struct ReadFile {
    /// The host; not needed for the workspace root.
    #[serde(default)]
    pub target: Option<Target>,
    /// The file; relative paths are against the target's working folder.
    pub path: String,
    /// A page-chosen label the answer echoes.
    #[serde(default)]
    pub tag: Option<String>,
    /// Which tree the file is in.
    #[serde(default)]
    pub root: Root,
}
op_name!(ReadFile, "read_file");

/// Write a text file.
#[derive(Debug, Deserialize)]
pub struct WriteFile {
    /// Which tree to write in.
    #[serde(default)]
    pub root: Root,
    /// The file to write.
    pub path: String,
    /// The new content, written as UTF-8.
    pub text: String,
    /// The hash the page read the file at; `null` means the file must not exist yet.
    #[serde(default)]
    pub base: Option<String>,
    /// The host, for the target root.
    #[serde(default)]
    pub target: Option<Target>,
}
op_name!(WriteFile, "write_file");

/// List the previous versions kept of a workspace file; answered by a `versions` event.
#[derive(Debug, Deserialize)]
pub struct ListVersions {
    /// The file, relative to the workspace folder.
    pub path: String,
}
op_name!(ListVersions, "list_versions");

/// Read one previous version of a workspace file; answered by a `version` event.
#[derive(Debug, Deserialize)]
pub struct ReadVersion {
    /// The file, relative to the workspace folder.
    pub path: String,
    /// The version's `id` from the `versions` event.
    pub id: String,
}
op_name!(ReadVersion, "read_version");

/// Watch files for changes; answered by `file_changed` events.
#[derive(Debug, Deserialize)]
pub struct WatchFiles {
    /// Which tree the files are in.
    #[serde(default)]
    pub root: Root,
    /// The files to watch, at most 20; an empty list stops watching.
    pub paths: Vec<String>,
    /// Per path, the hash of the version the page holds, so a file that already differs when the
    /// watch starts is reported; a path without one is baselined at what the file is then.
    #[serde(default)]
    pub hashes: HashMap<String, String>,
    /// The host, for the target root.
    #[serde(default)]
    pub target: Option<Target>,
}
op_name!(WatchFiles, "watch_files");

/// Search the files of a tree for a text.
#[derive(Debug, Deserialize)]
pub struct SearchFiles {
    /// Which tree to search.
    #[serde(default)]
    pub root: Root,
    /// The plain text to find; not empty.
    pub q: String,
    /// Whether the match is case-sensitive.
    #[serde(default)]
    pub case: Option<bool>,
    /// A page-chosen label the answer echoes.
    #[serde(default)]
    pub tag: Option<String>,
    /// The host, for the target root; the search runs in its working folder.
    #[serde(default)]
    pub target: Option<Target>,
}
op_name!(SearchFiles, "search_files");

/// Lint a Python file's text.
#[derive(Debug, Deserialize)]
pub struct LintFile {
    /// Which tree the file is in.
    #[serde(default)]
    pub root: Root,
    /// The file, a `.py` or `.pyi`.
    pub path: String,
    /// The file's text as the page holds it.
    pub text: String,
    /// A page-chosen label the answer echoes.
    #[serde(default)]
    pub tag: Option<String>,
    /// The host, for the target root.
    #[serde(default)]
    pub target: Option<Target>,
}
op_name!(LintFile, "lint_file");

/// Format a Python file's text; nothing is written.
#[derive(Debug, Deserialize)]
pub struct FormatFile {
    /// Which tree the file is in.
    #[serde(default)]
    pub root: Root,
    /// The file the text belongs to.
    pub path: String,
    /// The text to format.
    pub text: String,
    /// A page-chosen label the answer echoes.
    #[serde(default)]
    pub tag: Option<String>,
    /// The host, for the target root.
    #[serde(default)]
    pub target: Option<Target>,
}
op_name!(FormatFile, "format_file");

/// The changed files of a tree's git repository.
#[derive(Debug, Deserialize)]
pub struct GitStatus {
    /// The workspace or the target folder.
    #[serde(default)]
    pub root: Root,
    /// A page-chosen label the answer echoes.
    #[serde(default)]
    pub tag: Option<String>,
    /// The host, for the target root.
    #[serde(default)]
    pub target: Option<Target>,
}
op_name!(GitStatus, "git_status");

/// The diff of one changed file.
#[derive(Debug, Deserialize)]
pub struct GitDiff {
    /// The workspace or the target folder.
    #[serde(default)]
    pub root: Root,
    /// The changed file, relative to the repository.
    pub path: String,
    /// A page-chosen label the answer echoes.
    #[serde(default)]
    pub tag: Option<String>,
    /// The host, for the target root.
    #[serde(default)]
    pub target: Option<Target>,
}
op_name!(GitDiff, "git_diff");

/// Throw away the changes of one file.
#[derive(Debug, Deserialize)]
pub struct GitDiscard {
    /// The workspace or the target folder.
    #[serde(default)]
    pub root: Root,
    /// The file whose changes go.
    pub path: String,
    /// The host, for the target root.
    #[serde(default)]
    pub target: Option<Target>,
}
op_name!(GitDiscard, "git_discard");

/// Commit the staged changes.
#[derive(Debug, Deserialize)]
pub struct GitCommit {
    /// The workspace or the target folder.
    #[serde(default)]
    pub root: Root,
    /// The commit message; the host refuses an empty or absent one by name.
    #[serde(default)]
    pub message: Option<String>,
    /// The host, for the target root.
    #[serde(default)]
    pub target: Option<Target>,
}
op_name!(GitCommit, "git_commit");

/// Call a plugin's service; the answer is a `service_result` event to this page only.
#[derive(Debug, Deserialize)]
pub struct ServiceCall {
    /// The page's id for the call, any JSON value (the page numbers its calls); the answer
    /// carries it back as given.
    pub id: Value,
    /// `<plugin id>/<name>`.
    pub method: String,
    /// The plugin's own parameters.
    #[serde(default)]
    pub params: Option<Value>,
}
op_name!(ServiceCall, "service_call");

/// A plugin page declares a bus topic it will publish.
#[derive(Debug, Deserialize)]
pub struct BusDeclare {
    /// The plugin that owns the topic.
    pub plugin: String,
    /// The topic's name.
    pub topic: String,
    /// The shape of the topic's values.
    #[serde(rename = "type")]
    pub kind: BusType,
}
op_name!(BusDeclare, "bus_declare");

/// A plugin page publishes a value on its topic.
#[derive(Debug, Deserialize)]
pub struct BusPublish {
    /// The plugin that owns the topic.
    pub plugin: String,
    /// The topic's name.
    pub topic: String,
    /// The value; an array is `{dtype, shape, data}` with base64 `data`.
    pub value: Value,
}
op_name!(BusPublish, "bus_publish");

/// How often a page wants a topic's values.
#[derive(Debug, PartialEq, Eq)]
pub enum BusMode {
    /// One slot, overwritten until the page takes it: a slow page sees only the newest value.
    Latest,
    /// A bounded queue of the values since the page last took one; events count what it dropped.
    SinceLastRender,
}

impl<'de> Deserialize<'de> for BusMode {
    /// `latest` or `since_last_render`; any other mode is refused by name, with the two it may be.
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mode = String::deserialize(deserializer)?;
        match mode.as_str() {
            "latest" => Ok(Self::Latest),
            "since_last_render" => Ok(Self::SinceLastRender),
            _ => Err(serde::de::Error::custom(format!(
                "mode '{mode}' is none of latest, since_last_render"
            ))),
        }
    }
}

/// Subscribe this page to a bus topic; the page receives `bus` events.
#[derive(Debug, Deserialize)]
pub struct BusSubscribe {
    /// The topic's name.
    pub topic: String,
    /// How values are delivered.
    pub mode: BusMode,
}
op_name!(BusSubscribe, "bus_subscribe");

/// Unsubscribe this page from a bus topic.
#[derive(Debug, Deserialize)]
pub struct BusUnsubscribe {
    /// The topic's name.
    pub topic: String,
}
op_name!(BusUnsubscribe, "bus_unsubscribe");

/// Ask for every topic's overview; answered by a `bus_overview` event to this page only.
#[derive(Debug, Deserialize)]
pub struct BusOverview {
    /// Whether the page also wants a `bus_topic` event for each later change.
    #[serde(default)]
    pub follow: Option<bool>,
}
op_name!(BusOverview, "bus_overview");

/// Open the terminal.
#[derive(Debug, Deserialize)]
pub struct TermOpen {
    /// Width in character cells.
    pub cols: u16,
    /// Height in character cells.
    pub rows: u16,
}
op_name!(TermOpen, "term_open");

/// Type into the terminal.
#[derive(Debug, Deserialize)]
pub struct TermInput {
    /// The text typed, as UTF-8.
    pub data: String,
}
op_name!(TermInput, "term_input");

/// Resize the terminal.
#[derive(Debug, Deserialize)]
pub struct TermResize {
    /// Width in character cells.
    pub cols: u16,
    /// Height in character cells.
    pub rows: u16,
}
op_name!(TermResize, "term_resize");
