//! The events the host sends to pages (docs/PROTOCOL.md, "WebSocket", host to page).
//!
//! One struct per event; the `ev` key is added by [`Host::send`](crate::Host::send) from the
//! type's [`Event::NAME`](super::Event::NAME), so it is not a field. A field the protocol says
//! is `null` when empty is an `Option` that serializes as `null`; a field the protocol says is
//! sent "only when" it applies is an `Option` that is left out when `None`.
//!
//! The `bus` event has two forms on the wire. [`Bus`] is the JSON text frame (scalar and table
//! values). An array value travels as a binary frame (a little-endian `u32` header length, a JSON
//! header, then the raw array bytes), which is not a JSON event and has no type here.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{BusType, Root, Target};

/// Whether the host is connected to its target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Conn {
    /// No connection.
    Disconnected,
    /// A connection is being made.
    Connecting,
    /// Connected.
    Connected,
    /// The transport dropped and the host is retrying.
    Reconnecting,
}

/// What the python kernel is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KernelStatus {
    /// There is no kernel.
    None,
    /// The kernel is starting.
    Starting,
    /// The kernel waits for code.
    Idle,
    /// The kernel runs a cell.
    Busy,
    /// The kernel's channel failed or its heartbeat stopped; `execute` is refused until a restart.
    Dead,
}

/// The connection and kernel state; sent alone as the `state` event and inside `hello`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct State {
    /// The connection.
    pub conn: Conn,
    /// The python kernel.
    pub kernel: KernelStatus,
    /// The connected target, `null` when disconnected.
    pub target: Option<Target>,
    /// A warning or the reason of the last failure; empty when there is none.
    pub detail: String,
    /// The absolute working folder, `null` when disconnected.
    pub cwd: Option<String>,
}
event_name!(State, "state");

/// One output file of the kernel's outputs folder that was pulled to this Mac.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Media {
    /// The file's name.
    pub name: String,
    /// Where the page fetches it: `/media/<session>/<name>?v=<mtime>`.
    pub url: String,
    /// Image or video.
    pub kind: MediaKind,
    /// Size in bytes.
    pub size: u64,
    /// Modification time in seconds.
    pub mtime: f64,
}
event_name!(Media, "media");

/// The kinds of output file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaKind {
    /// A picture.
    Image,
    /// A film.
    Video,
}

/// The first event of every WebSocket: everything a page needs to catch up.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    /// The current state; its fields are those of the `state` event, without `ev`.
    pub state: State,
    /// Ids of the cells still running.
    pub pending: Vec<String>,
    /// The last 50 `media` events.
    pub media: Vec<Media>,
    /// The newest event addressed to a plugin of each kind (the current `share` event, `{on:
    /// false}` once a share stopped); nothing before the first share. Open plugin payloads.
    pub plugin_events: Vec<Value>,
}
event_name!(Hello, "hello");

/// A login question the user must answer with `auth_reply`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuthPrompt {
    /// The prompt's id.
    pub id: u64,
    /// What is being asked for.
    pub title: String,
    /// The lines to answer.
    pub prompts: Vec<AuthLine>,
}
event_name!(AuthPrompt, "auth_prompt");

/// An [`AuthPrompt`] the host no longer waits for (its login was disconnected or replaced): the
/// page stops asking it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuthCancel {
    /// The withdrawn prompt's id.
    pub id: u64,
}
event_name!(AuthCancel, "auth_cancel");

/// One line of an [`AuthPrompt`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuthLine {
    /// The question text.
    pub text: String,
    /// Whether the answer is shown as typed (not a password).
    pub echo: bool,
}

/// The Jupyter message types an `output` event carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputKind {
    /// Text on stdout or stderr.
    Stream,
    /// A rich display.
    DisplayData,
    /// The value of the cell's last expression.
    ExecuteResult,
    /// An exception.
    Error,
    /// Erase the cell's earlier output.
    ClearOutput,
    /// Replace an earlier display.
    UpdateDisplayData,
}

/// A piece of a cell's output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Output {
    /// The cell that produced it.
    pub cell: String,
    /// The Jupyter message type.
    #[serde(rename = "type")]
    pub kind: OutputKind,
    /// The Jupyter message content, passed through as it is.
    pub content: Value,
}
event_name!(Output, "output");

/// How a cell's run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DoneStatus {
    /// It finished.
    Ok,
    /// It raised.
    Error,
    /// The connection or kernel was stopped under it.
    Aborted,
    /// The kernel died under it.
    Lost,
    /// It ran past its timeout.
    Timeout,
}

/// A cell's run ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Done {
    /// The cell.
    pub cell: String,
    /// How it ended.
    pub status: DoneStatus,
    /// The execution count, `null` when the kernel gave none.
    pub count: Option<u64>,
    /// How long it ran, in milliseconds.
    pub ms: f64,
}
event_name!(Done, "done");

/// Processor load of the target.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cpu {
    /// Busy time over all cores in percent; 100 is every core busy.
    pub pct: f64,
    /// The number of cores.
    pub n: u32,
}

/// Memory of the target, in bytes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ram {
    /// Bytes in use.
    pub used: u64,
    /// Bytes installed.
    pub total: u64,
}

/// One graphics processor of the target.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Gpu {
    /// The device index.
    pub i: u32,
    /// The device's model name.
    pub name: String,
    /// Utilization in percent.
    pub util: f64,
    /// Video memory in use, in bytes.
    pub vram_used: u64,
    /// Video memory installed, in bytes.
    pub vram_total: u64,
}

/// One reading of the target's gauges.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Metrics {
    /// When the reading was taken, in seconds.
    pub t: f64,
    /// The processor.
    pub cpu: Cpu,
    /// The memory.
    pub ram: Ram,
    /// The graphics processors; empty without any.
    pub gpus: Vec<Gpu>,
}
event_name!(Metrics, "metrics");

/// The metrics stream broke; the gauges show `n/a` with this reason.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetricsError {
    /// What went wrong.
    pub reason: String,
}
event_name!(MetricsError, "metrics_error");

/// An op failed, or the host has a problem to tell the user.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ErrorEvent {
    /// The message.
    pub msg: String,
    /// The failing op, `null` when the problem belongs to no op.
    pub op: Option<String>,
    /// The `root` of the failing request, when it had one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    /// The `path` of the failing request, when it had one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The `tag` of the failing request, when it had one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// For a site on a private network the user has not allowed: `{host, address}`, so the page
    /// can ask the user instead of reading the message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub private_site: Option<PrivateSite>,
}
event_name!(ErrorEvent, "error");

/// A host on a private network that a request named, and the address it resolved to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrivateSite {
    /// The host name, lower case, no port.
    pub host: String,
    /// The private address.
    pub address: String,
}

/// Text from the terminal, in chunks of at most 64 KB; sent to every tab.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TermOutput {
    /// The text, as UTF-8.
    pub data: String,
}
event_name!(TermOutput, "term_output");

/// The terminal ended: closed, detached or the connection dropped.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TermExit {
    /// Why, when the terminal's reader failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
event_name!(TermExit, "term_exit");

/// The kernel's working-folder choice changed (the answer to `set_kernel_cwd`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KernelCwd {
    /// The target folder or the workspace.
    pub cwd: Root,
}
event_name!(KernelCwd, "kernel_cwd");

/// One Python found on a host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PythonItem {
    /// The interpreter's path.
    pub path: String,
    /// A short name for the environment.
    pub label: String,
    /// The Python version.
    pub version: String,
    /// Whether `ipykernel` can be imported.
    pub ipykernel: bool,
}

/// The Pythons found on a host, one per environment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pythons {
    /// The host's label.
    pub host: String,
    /// The Pythons.
    pub items: Vec<PythonItem>,
}
event_name!(Pythons, "pythons");

/// A `{web}` item's proxy is ready.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Web {
    /// The item's id.
    pub id: String,
    /// The web listener's origin, e.g. `http://127.0.0.1:41234`.
    pub origin: String,
    /// This item's own token.
    pub token: String,
}
event_name!(Web, "web");

/// The workspace files whose host copy was replaced at connect.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mirror {
    /// Relative paths of files edited on the host and replaced by the Mac's version.
    pub replaced: Vec<String>,
}
event_name!(Mirror, "mirror");

/// A tool call from the agent that the editor page must answer with `POST
/// /api/page-request/<id>`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentRequest {
    /// The request's id.
    pub id: String,
    /// The plugin whose page tool this is; absent for the host's own `open_view`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
    /// The tool's (short) name.
    pub tool: String,
    /// The tool's arguments, open.
    pub args: Value,
}
event_name!(AgentRequest, "agent_request");

/// A plugin service's request for its page half, answered like [`AgentRequest`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageRequest {
    /// The request's id.
    pub id: String,
    /// The plugin.
    pub plugin: String,
    /// Which of the plugin's page handlers runs.
    pub kind: String,
    /// The handler's parameters, open.
    pub params: Value,
}
event_name!(PageRequest, "page_request");

/// What a service did with a call that was refused for lack of trust.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Untrusted {
    /// The plugin's id.
    pub plugin: String,
    /// The service's name.
    pub name: String,
    /// The service's version.
    pub version: String,
    /// The command the host would run.
    pub command: Value,
}

/// The two ways a service call ends.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ServiceOutcome {
    /// The service answered; its result is open (and may be `null`).
    Result {
        /// The service's answer.
        result: Value,
    },
    /// The call failed.
    Failed {
        /// The message.
        error: String,
        /// Set when the failure is a service the user has not trusted yet.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        untrusted: Option<Untrusted>,
    },
}

/// The answer to this page's `service_call`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ServiceResult {
    /// The call's id, as the page gave it.
    pub id: Value,
    /// The result or the error.
    #[serde(flatten)]
    pub outcome: ServiceOutcome,
}
event_name!(ServiceResult, "service_result");

/// A value on a bus topic, as a JSON text frame (scalar and table values).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bus {
    /// The topic.
    pub topic: String,
    /// The topic's sequence number.
    pub seq: u64,
    /// When the value was published, in milliseconds.
    pub t: u64,
    /// The value, open.
    pub value: Value,
    /// How many values this page's queue dropped before this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dropped: Option<u64>,
}
event_name!(Bus, "bus");

/// One topic of the bus overview; also sent alone as the `bus_topic` event to a page that
/// follows the overview.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BusTopic {
    /// The topic's name.
    pub topic: String,
    /// The plugin that declared it.
    pub writer: String,
    /// The shape of its values.
    #[serde(rename = "type")]
    pub kind: BusType,
    /// The newest sequence number.
    pub seq: u64,
    /// When the newest value was published, in milliseconds; `null` before the first.
    pub t: Option<u64>,
    /// At most 80 characters showing the newest value; `null` before the first.
    pub preview: Option<String>,
}
event_name!(BusTopic, "bus_topic");

/// Every bus topic by name, as answer to `bus_overview`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BusOverview {
    /// The host's clock in milliseconds; a topic's age is `now - t`.
    pub now: u64,
    /// The topics.
    pub topics: Vec<BusTopic>,
}
event_name!(BusOverview, "bus_overview");

/// Progress of an upload from this page to the host.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Upload {
    /// The file's name.
    pub name: String,
    /// Bytes sent so far.
    pub sent: u64,
    /// Bytes in all.
    pub total: u64,
}
event_name!(Upload, "upload");

/// One entry of a folder listing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DirEntry {
    /// The entry's name.
    pub name: String,
    /// Whether it is a folder.
    pub dir: bool,
}

/// A folder listing: hidden entries skipped, folders first, then alphabetical.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Dir {
    /// Which tree was listed.
    pub root: Root,
    /// The host's label.
    pub host: String,
    /// The folder: absolute on the target root, relative to the workspace (empty for its top) on
    /// the workspace root.
    pub path: String,
    /// The workspace's absolute folder on this Mac (workspace root only), for upload and download.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// The folder above.
    pub parent: String,
    /// The first 500 entries.
    pub entries: Vec<DirEntry>,
    /// Whether the listing was cut at 500.
    pub truncated: bool,
    /// The request's tag, when it had one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
}
event_name!(Dir, "dir");

/// A text file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct File {
    /// Which tree it is in.
    pub root: Root,
    /// The host's label.
    pub host: String,
    /// The file's path.
    pub path: String,
    /// The text, cut at 256 KB.
    pub text: String,
    /// Bytes of the whole file.
    pub size: u64,
    /// SHA-256 of the whole file, in hex.
    pub hash: String,
    /// Whether `text` was cut.
    pub truncated: bool,
    /// The request's tag, when it had one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
}
event_name!(File, "file");

/// A `write_file` succeeded.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileSaved {
    /// Which tree.
    pub root: Root,
    /// The file.
    pub path: String,
    /// The file's hash now.
    pub hash: String,
}
event_name!(FileSaved, "file_saved");

/// One kept previous version of a file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VersionEntry {
    /// The version's name, which `read_version` takes.
    pub id: String,
    /// When the content was replaced, as ISO 8601 UTC text.
    pub time: String,
    /// Bytes of the version.
    pub size: u64,
    /// The first non-empty line, cut at 120 characters.
    pub preview: String,
}

/// The previous versions kept of a workspace file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Versions {
    /// The file.
    pub path: String,
    /// Its versions, newest first.
    pub versions: Vec<VersionEntry>,
}
event_name!(Versions, "versions");

/// The text of one previous version.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Version {
    /// The file.
    pub path: String,
    /// The version's `id`.
    pub id: String,
    /// The version's text.
    pub text: String,
}
event_name!(Version, "version");

/// A watched file differs from what was last reported.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileChanged {
    /// Which tree.
    pub root: Root,
    /// The file.
    pub path: String,
    /// Its hash now; `null` when the file is gone.
    pub hash: Option<String>,
}
event_name!(FileChanged, "file_changed");

/// The tool that produced a lint result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LintTool {
    /// The host's `ruff`.
    Ruff,
    /// A plain syntax check, because the host has no `ruff`.
    Syntax,
}

/// One finding of a lint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Diagnostic {
    /// The line, from 1.
    pub line: u32,
    /// The column, from 1.
    pub col: u32,
    /// What is wrong.
    pub message: String,
    /// The rule's code; `null` for a syntax error or without `ruff`.
    pub code: Option<String>,
}

/// The result of `lint_file`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lint {
    /// Which tree.
    pub root: Root,
    /// The file.
    pub path: String,
    /// The tool that ran.
    pub tool: LintTool,
    /// Whether the host has `ruff`.
    pub ruff: bool,
    /// The findings.
    pub diagnostics: Vec<Diagnostic>,
    /// The request's tag, when it had one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
}
event_name!(Lint, "lint");

/// The result of `format_file`; nothing is written.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Formatted {
    /// Which tree.
    pub root: Root,
    /// The file.
    pub path: String,
    /// The formatted text.
    pub text: String,
    /// The request's tag, when it had one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
}
event_name!(Formatted, "formatted");

/// What git says happened to a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileStatus {
    /// Changed.
    Modified,
    /// Newly staged.
    Added,
    /// Removed.
    Deleted,
    /// Renamed.
    Renamed,
    /// Copied.
    Copied,
    /// Not tracked.
    Untracked,
    /// In a merge conflict.
    Conflicted,
}

/// A changed file in a repository.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChangedFile {
    /// The path relative to the repository's top.
    pub path: String,
    /// What happened to it.
    pub status: FileStatus,
}

/// The changed files of a repository.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitStatus {
    /// Which tree.
    pub root: Root,
    /// The branch; `null` without a repository.
    pub branch: Option<String>,
    /// The changed files, untracked ones one by one.
    pub files: Vec<ChangedFile>,
    /// `null`, or `<folder>: not a git repository`.
    pub error: Option<String>,
    /// `workspace` when the target folder lies in the workspace's repository on this Mac.
    pub same_as: Option<Root>,
    /// The request's tag, when it had one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
}
event_name!(GitStatus, "git_status");

/// The diff of one changed file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GitDiff {
    /// Which tree.
    pub root: Root,
    /// The file.
    pub path: String,
    /// The unified diff, cut at 512 KB.
    pub diff: String,
    /// Whether the diff was cut.
    pub truncated: bool,
    /// The request's tag, when it had one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
}
event_name!(GitDiff, "git_diff");

/// One line that matched a search.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Match {
    /// The file, relative to the root.
    pub path: String,
    /// The line, from 1.
    pub line: u32,
    /// The line's text, cut at 200 characters.
    pub text: String,
}

/// The result of `search_files`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Search {
    /// Which tree.
    pub root: Root,
    /// The text searched for.
    pub q: String,
    /// The matches, at most 200.
    pub matches: Vec<Match>,
    /// Whether the search stopped at 200 matches.
    pub truncated: bool,
    /// The request's tag, when it had one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
}
event_name!(Search, "search");

/// A variable in the kernel's namespace.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Variable {
    /// The variable's name.
    pub name: String,
    /// Its type's name.
    #[serde(rename = "type")]
    pub kind: String,
    /// A short text of its value, at most about 60 characters.
    pub repr: String,
}

/// What the kernel reports about itself when it could answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InspectReport {
    /// The interpreter's name.
    pub python: String,
    /// The interpreter's path.
    pub executable: String,
    /// The kernel's working folder.
    pub cwd: String,
    /// The kernel's `SKYDE_WORKSPACE`; `null` without a workspace.
    pub workspace: Option<String>,
    /// The kernel's `SKYDE_TARGET`; `null` without a workspace.
    pub target: Option<String>,
    /// The first 12 import path entries, in order.
    pub path: Vec<String>,
    /// How many variables the user's namespace has.
    pub count: u64,
    /// At most 100 of them, by name.
    pub variables: Vec<Variable>,
}

/// The kernel's environment and variables (the answer to `kernel_inspect`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KernelInspect {
    /// Set, with no report, by a kernel that cannot answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The report; absent when `error` is set.
    #[serde(flatten)]
    pub report: Option<InspectReport>,
}
event_name!(KernelInspect, "kernel_inspect");

/// Which share links a share offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShareMode {
    /// A phone remote only.
    Remote,
    /// A viewing audience only.
    Audience,
    /// Both.
    Both,
}

/// The share state, addressed to the plugin that started it; `{on: false}` when sharing stopped.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Share {
    /// The plugin that started the share.
    pub to: String,
    /// Whether sharing is on.
    pub on: bool,
    /// Which links are offered, while on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ShareMode>,
    /// The certificate's SHA-256 fingerprint, while on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fp: Option<String>,
    /// The https link of the phone remote, with its token in the fragment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
    /// The https link of the audience, with its token in the fragment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audience: Option<String>,
}
event_name!(Share, "share");

/// The Mac's Liquid Glass choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Glass {
    /// Clear glass.
    Clear,
    /// Tinted glass.
    Tinted,
}

/// The Mac's appearance settings; each is `null` when the Mac does not say.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Appearance {
    /// The Liquid Glass choice.
    pub glass: Option<Glass>,
    /// Whether Reduce transparency is on.
    pub reduce_transparency: Option<bool>,
    /// The accent colour as `#RRGGBB`; blue when unset.
    pub accent: Option<String>,
}
event_name!(Appearance, "appearance");

/// A phone remote's navigation command, addressed to the plugin that started the share.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoteNav {
    /// The plugin that started the share.
    pub to: String,
    /// `next`, `prev` or `goto <n>`.
    pub cmd: String,
}
event_name!(RemoteNav, "remote_nav");
