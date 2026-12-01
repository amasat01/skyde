//! One plugin's service half: a child process spoken to in JSON-RPC 2.0, one JSON object per
//! line on its stdin and stdout.
//!
//! The service starts at the first call, is marked failed (with its exit code and the tail of
//! its stderr) when it dies, starts again at the next call and stops with the host. Its
//! notifications `bus/declare`, `bus/publish` and `bus/subscribe` act on the bus under the
//! plugin's own name, and the host answers a subscription with `bus/message` notifications. The
//! service may send requests to the host (`host/...`, see `hostreq`). Placement `local` runs it
//! on this Mac, placement `target` on the connected host after the user trusted its folder.

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};
use skyde_core::Host;
use skyde_core::error::Error;
use skyde_core::protocol::Target;
use skyde_core::protocol::events::Untrusted;
use skyde_core::shell::quote;
use skyde_core::transport::{Child, ChildControl, RUN_TIMEOUT};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader};
use tokio::sync::{Notify, oneshot};
use tokio::task::JoinHandle;

use crate::bus::{Mode, Reader};
use crate::plugins::Plugin;
use crate::pyrepr::repr;
use crate::trust::folder_digest;
use crate::{Platform, hostreq};

/// The contract major this host speaks.
const CONTRACT: u64 = 1;
/// What the host offers a service.
const CAPABILITIES: [&str; 2] = ["tools", "bus"];
/// Stderr lines kept for the failure message.
const STDERR_TAIL: usize = 20;
/// Seconds a starting service has to answer `initialize`.
const HANDSHAKE_TIMEOUT: f64 = 10.0;
/// Seconds a call has to be answered when the manifest names none for its method.
const CALL_TIMEOUT: f64 = 30.0;
/// Seconds between `shutdown` and the terminate signal, and again before the kill (the plugin
/// contract, docs/PLUGINS.md).
const SHUTDOWN_GRACE: f64 = 2.0;
/// On the host, relative to its home: `<id>/<digest>/` holds a copy of a target service.
const TARGET_HOME: &str = ".skyde/plugins";
/// Written last into a copied service folder: a folder without it is copied again.
const COPIED: &str = ".complete";

/// A service could not start, died or answered with an error; the message names the plugin.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ServiceError {
    /// The message the page reads.
    pub(crate) message: String,
    /// The HTTP status the service asked for in its error's `data.status`.
    pub(crate) status: Option<u16>,
    /// Set when a target service waits for the user's trust: what the page asks.
    pub(crate) untrusted: Option<Box<Untrusted>>,
}

impl ServiceError {
    /// An error with no status.
    pub(crate) fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            status: None,
            untrusted: None,
        }
    }
}

impl std::fmt::Display for ServiceError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(&self.message)
    }
}

type Answer = Result<Value, ServiceError>;
type Writer = Arc<tokio::sync::Mutex<skyde_core::transport::Writer>>;

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // a poisoned lock only means another task panicked mid-update: the data is still valid
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the pump tasks need of the host: the host itself and the platform's shared state.
#[derive(Clone)]
pub(crate) struct Context {
    pub(crate) host: Arc<Host>,
    pub(crate) platform: Arc<Platform>,
}

/// What a running process leaves behind for the next one to know.
#[derive(Default)]
pub(crate) struct State {
    /// The service's stdin while it runs.
    stdin: Option<Writer>,
    /// How the last process died; cleared by the next start.
    failure: Option<String>,
    /// The host ended the process: its end is not a failure.
    stopping: bool,
    next_id: u64,
    pending: HashMap<u64, oneshot::Sender<Answer>>,
    stderr: VecDeque<String>,
    /// The bus reader of a subscribed service, and the task that forwards what it takes.
    reader: Option<(Arc<Reader>, JoinHandle<()>)>,
}

/// A running process: its pump task and the way to ask it to end.
struct Live {
    pump: JoinHandle<()>,
    end: Arc<Notify>,
}

/// The service half of one plugin.
pub(crate) struct Service {
    plugin: Plugin,
    state: Arc<Mutex<State>>,
    /// Held while the process starts or stops, so a call never meets a half-started service.
    live: tokio::sync::Mutex<Option<Live>>,
}

/// End a service that did not end after `shutdown`: the terminate signal, then the kill when it
/// is still running after the grace period; its exit status (-1 when a signal ended it).
async fn end_process(control: &mut dyn ChildControl) -> i32 {
    // the process may already be gone: waiting then gives its status
    let _ = control.terminate().await;
    let grace = Duration::from_secs_f64(SHUTDOWN_GRACE);
    if let Ok(code) = tokio::time::timeout(grace, control.wait()).await {
        return code.unwrap_or(-1);
    }
    let _ = control.kill().await;
    control.wait().await.unwrap_or(-1)
}

/// The input and output buffer of a linked half's in-memory stream, in bytes.
const LINKED_BUFFER: usize = 1 << 20;

/// A linked half started on an in-memory stream, seen as the pump sees a process: its output as
/// stdout, nothing on stderr, and a task as the thing that runs and ends.
fn start_linked(ctx: &Context, half: &str) -> Result<Child, ServiceError> {
    let (_, start) = ctx
        .platform
        .linked
        .iter()
        .find(|(carried, _)| *carried == half)
        .ok_or_else(|| {
            ServiceError::new(format!(
                "the service half {half} is not linked into this app"
            ))
        })?;
    let (host_end, half_end) = tokio::io::duplex(LINKED_BUFFER);
    let task = tokio::spawn(start(half_end));
    let (stdout, stdin) = tokio::io::split(host_end);
    Ok(Child {
        stdin: Box::new(stdin),
        stdout: Box::new(stdout),
        stderr: Box::new(tokio::io::empty()),
        control: Box::new(LinkedTask { task, ended: None }),
    })
}

/// The task of a linked half: it ends when the half stops serving (its input closed, or
/// `shutdown`); terminating or killing it aborts the task. `ended` keeps the status once known,
/// because the pump may wait more than once and a finished task is never polled again.
struct LinkedTask {
    task: JoinHandle<()>,
    ended: Option<i32>,
}

impl ChildControl for LinkedTask {
    fn wait(&mut self) -> futures::future::BoxFuture<'_, skyde_core::error::Result<i32>> {
        Box::pin(async move {
            if self.ended.is_none() {
                // an aborted or panicked half ended as a signal ends a process
                self.ended = Some(if (&mut self.task).await.is_ok() {
                    0
                } else {
                    -1
                });
            }
            Ok(self.ended.unwrap_or(-1))
        })
    }

    fn terminate(&mut self) -> futures::future::BoxFuture<'_, skyde_core::error::Result<()>> {
        self.task.abort();
        Box::pin(async { Ok(()) })
    }

    fn kill(&mut self) -> futures::future::BoxFuture<'_, skyde_core::error::Result<()>> {
        self.task.abort();
        Box::pin(async { Ok(()) })
    }

    fn pid(&self) -> Option<u32> {
        None
    }
}

/// Seconds as Python prints them in a message: whole numbers without a fraction.
fn seconds(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{value:.0}")
    } else {
        value.to_string()
    }
}

impl Service {
    /// A stopped service; nothing runs until the first call.
    pub(crate) fn new(plugin: Plugin) -> Self {
        Self {
            plugin,
            state: Arc::default(),
            live: tokio::sync::Mutex::new(None),
        }
    }

    fn name(&self) -> String {
        format!("plugin {}", self.plugin.id)
    }

    fn placement(&self) -> &str {
        self.plugin.manifest["service"]["placement"]
            .as_str()
            .unwrap_or("local")
    }

    /// Start the service if needed, send one request and return its result. The call is given
    /// the seconds the manifest's `service.timeouts` names for `method`, else 30.
    ///
    /// # Errors
    /// The service could not start, died, did not answer in time or answered with an error.
    pub(crate) async fn call(&self, ctx: &Context, method: &str, params: Value) -> Answer {
        self.ensure(ctx).await?;
        let timeout = self.plugin.manifest["service"]["timeouts"][method]
            .as_f64()
            .unwrap_or(CALL_TIMEOUT);
        request(&self.state, &self.name(), method, params, timeout).await
    }

    /// Start the process and complete the handshake unless it already runs.
    async fn ensure(&self, ctx: &Context) -> Result<(), ServiceError> {
        let mut live = self.live.lock().await;
        if live.is_some() && locked(&self.state).stdin.is_some() {
            return Ok(());
        }
        {
            let mut state = locked(&self.state);
            state.failure = None;
            state.stopping = false;
            state.stderr.clear();
        }
        let child = if let Some(half) = self.plugin.manifest["service"]["linked"].as_str() {
            start_linked(ctx, half)?
        } else if self.placement() == "target" {
            self.start_target(ctx).await?
        } else {
            self.start_local(ctx).await?
        };
        *live = Some(self.attach(ctx, child));
        let outcome = self.handshake(ctx).await;
        if outcome.is_err() {
            self.stop_running(&mut live).await;
        }
        outcome
    }

    /// The service as a child of this Mac, in the plugin's `service/` folder, started through
    /// this Mac's transport. A command that begins with `python` runs on the app's own Python
    /// (`Config::python`): the manifest names no interpreter.
    async fn start_local(&self, ctx: &Context) -> Result<Child, ServiceError> {
        let failed =
            |error: Error| ServiceError::new(format!("{}: cannot start: {error}", self.name()));
        let connector = ctx
            .host
            .connector
            .get()
            .ok_or_else(|| failed(Error::refused("no host connections are available")))?;
        let transport = connector.open(&Target::default()).await.map_err(failed)?;
        let folder = self.plugin.folder.join("service");
        let command = self.command_in(&folder.to_string_lossy(), &quote(&ctx.host.config.python));
        transport.spawn(&command).await.map_err(failed)
    }

    /// The shell line that runs the manifest's command in `folder`, its leading `python` replaced
    /// by `python` (a word the shell reads as it stands). `exec` makes the shell become the
    /// service, so ending the child ends the service.
    fn command_in(&self, folder: &str, python: &str) -> String {
        let argv: Vec<String> = self
            .argv()
            .iter()
            .enumerate()
            .map(|(at, word)| {
                if at == 0 && word == "python" {
                    python.to_owned()
                } else {
                    quote(word)
                }
            })
            .collect();
        format!("cd {} && exec {}", quote(folder), argv.join(" "))
    }

    fn argv(&self) -> Vec<String> {
        self.plugin.manifest["service"]["command"]
            .as_array()
            .map_or_else(Vec::new, |argv| {
                argv.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
    }

    /// The service on the connected host: the trust check, a copy of its folder, then the start.
    /// The copy lives in `TARGET_HOME/<id>/<digest>/` and is reused while the folder is unchanged.
    async fn start_target(&self, ctx: &Context) -> Result<Child, ServiceError> {
        let connection = locked_connection(&ctx.host);
        let Some(connection) = connection else {
            return Err(ServiceError::new(format!(
                "{}: placement target needs a connected host",
                self.name()
            )));
        };
        let source = self.plugin.folder.join("service");
        let digest = tokio::task::spawn_blocking({
            let source = source.clone();
            move || folder_digest(&source)
        })
        .await
        .map_err(|error| ServiceError::new(error.to_string()))?
        .map_err(|error| ServiceError::new(format!("{}: {error}", self.name())))?;
        self.require_trust(ctx, &digest)?;
        let folder = format!("{TARGET_HOME}/{}/{}", self.plugin.id, &digest[..16]);
        let python = connection
            .target
            .python
            .clone()
            .unwrap_or_else(|| "python3".into());
        let failed = |error: Error| {
            ServiceError::new(format!(
                "{}: cannot start on the host: {error}",
                self.name()
            ))
        };
        let marker = quote(&format!("{folder}/{COPIED}"));
        let transport = &connection.transport;
        let present = transport
            .run(&format!("test -f {marker}"), None, RUN_TIMEOUT)
            .await;
        if present.map_err(failed)?.status != 0 {
            for file in service_files(&source) {
                let relative = file
                    .strip_prefix(&source)
                    .unwrap_or(&file)
                    .to_string_lossy();
                transport
                    .send(&file, &format!("{folder}/{relative}"), None)
                    .await
                    .map_err(failed)?;
            }
            transport
                .run(&format!("touch {marker}"), None, RUN_TIMEOUT)
                .await
                .map_err(failed)?;
        }
        // the host's own Python word as the target names it (`~/env/bin/python` expands there)
        transport
            .spawn(&self.command_in(&folder, &python))
            .await
            .map_err(failed)
    }

    /// Refuse unless this workspace trusts the plugin's version and service folder.
    fn require_trust(&self, ctx: &Context, digest: &str) -> Result<(), ServiceError> {
        if ctx.platform.trust.has(
            &workspace_of(&ctx.host),
            &self.plugin.trust_name(),
            "",
            digest,
        ) {
            return Ok(());
        }
        let manifest = &self.plugin.manifest;
        Err(ServiceError {
            message: format!(
                "{}: its service would run code on the connected host; it needs the user's trust first",
                self.name()
            ),
            status: None,
            untrusted: Some(Box::new(Untrusted {
                plugin: self.plugin.id.clone(),
                name: manifest["name"].as_str().unwrap_or_default().to_owned(),
                version: manifest["version"].as_str().unwrap_or_default().to_owned(),
                command: Value::String(self.argv().join(" ")),
            })),
        })
    }

    /// Start the tasks that read the process's output and wait for its end.
    fn attach(&self, ctx: &Context, child: Child) -> Live {
        let Child {
            stdin,
            stdout,
            stderr,
            mut control,
        } = child;
        locked(&self.state).stdin = Some(Arc::new(tokio::sync::Mutex::new(stdin)));
        let end = Arc::new(Notify::new());
        let pump = tokio::spawn({
            let (state, ctx, plugin, end) = (
                Arc::clone(&self.state),
                ctx.clone(),
                self.plugin.clone(),
                Arc::clone(&end),
            );
            async move {
                let errors = tokio::spawn(read_stderr(Arc::clone(&state), stderr));
                // the end request is taken while the service still writes: one that keeps its
                // stdout open after `shutdown` must not hold the stop until the process is killed
                let asked_to_end = tokio::select! {
                    () = read_stdout(&state, &ctx, &plugin, stdout) => false,
                    () = end.notified() => true,
                };
                let code = if asked_to_end {
                    end_process(&mut *control).await
                } else {
                    tokio::select! {
                        code = control.wait() => code.unwrap_or(-1),
                        () = end.notified() => end_process(&mut *control).await,
                    }
                };
                // the stderr task ends with the process's pipe; its panic leaves a shorter tail
                let _ = errors.await;
                ended(&state, &plugin, code);
                // a share this service started has nothing left to feed it
                if let Some(sharing) = ctx.host.sharing.get() {
                    sharing.stop(&plugin.id).await;
                }
            }
        });
        Live { pump, end }
    }

    /// Send `initialize`; refuse the plugin when the service answers another contract major.
    async fn handshake(&self, ctx: &Context) -> Result<(), ServiceError> {
        let on_target = self.placement() == "target";
        let state_folder = if on_target {
            String::new()
        } else {
            self.state_folder(&ctx.host)
        };
        let params = json!({
            "contract": CONTRACT, "capabilities": CAPABILITIES,
            "workspace": workspace_of(&ctx.host), "state": state_folder,
        });
        let answer = request(
            &self.state,
            &self.name(),
            "initialize",
            params,
            HANDSHAKE_TIMEOUT,
        )
        .await?;
        let theirs = answer.get("contract").cloned().unwrap_or(Value::Null);
        if theirs == json!(CONTRACT) {
            return Ok(());
        }
        Err(ServiceError::new(format!(
            "{}: its service speaks contract {}, the host speaks {CONTRACT}",
            self.name(),
            repr(&theirs)
        )))
    }

    /// The cache folder a local service is given: `<state dir>/plugins/<id>`.
    fn state_folder(&self, host: &Host) -> String {
        let folder = host.config.state_dir.join("plugins").join(&self.plugin.id);
        folder.to_string_lossy().into_owned()
    }

    /// End the process: `shutdown`, then the terminate signal after the grace period, then the
    /// kill after another.
    pub(crate) async fn stop(&self) {
        let mut live = self.live.lock().await;
        self.stop_running(&mut live).await;
    }

    async fn stop_running(&self, live: &mut Option<Live>) {
        let Some(running) = live.take() else { return };
        locked(&self.state).stopping = true;
        // a service that is already gone cannot answer: the end below is the same
        let _ = request(
            &self.state,
            &self.name(),
            "shutdown",
            json!({}),
            SHUTDOWN_GRACE,
        )
        .await;
        // closing stdin also ends a service that ignores `shutdown`
        let stdin = locked(&self.state).stdin.take();
        drop(stdin);
        let Live { mut pump, end } = running;
        if tokio::time::timeout(Duration::from_secs_f64(SHUTDOWN_GRACE), &mut pump)
            .await
            .is_err()
        {
            end.notify_one();
            // the pump ends with the process; a panic in it leaves nothing more to wait for
            let _ = pump.await;
        }
    }

    /// The service's bus reader, made at its first subscription.
    fn bus_reader(state: &Arc<Mutex<State>>, ctx: &Context, plugin: &str) -> Arc<Reader> {
        let mut guard = locked(state);
        if let Some((reader, _)) = &guard.reader {
            return Arc::clone(reader);
        }
        let reader = ctx.platform.bus.reader();
        let forward = tokio::spawn(forward_messages(
            Arc::clone(state),
            Arc::clone(&reader),
            plugin.to_owned(),
        ));
        guard.reader = Some((Arc::clone(&reader), forward));
        reader
    }
}

fn locked_connection(host: &Host) -> Option<skyde_core::shared::Connection> {
    host.connection
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// The workspace folder a service is told, and the trust list names ("" without one).
pub(crate) fn workspace_of(host: &Host) -> String {
    let opened = host.opened.lock().unwrap_or_else(PoisonError::into_inner);
    opened
        .root
        .as_ref()
        .map(|root| root.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Every file of a service folder, without bytecode caches.
fn service_files(folder: &Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    let mut open = vec![folder.to_path_buf()];
    while let Some(next) = open.pop() {
        for entry in std::fs::read_dir(&next).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() && entry.file_name() != "__pycache__" {
                open.push(path);
            } else if path.is_file() {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// Write one JSON line to the service's stdin.
async fn write(state: &Mutex<State>, name: &str, message: &Value) -> Result<(), ServiceError> {
    let stdin = locked(state).stdin.clone();
    let Some(stdin) = stdin else {
        return Err(ServiceError::new(format!(
            "{name}: its service is not running"
        )));
    };
    let mut line = message.to_string().into_bytes();
    line.push(b'\n');
    let mut stdin = stdin.lock().await;
    let sent = async {
        stdin.write_all(&line).await?;
        stdin.flush().await
    };
    sent.await
        .map_err(|_| ServiceError::new(format!("{name}: its service closed its input")))
}

/// One request and its answer.
///
/// # Errors
/// An error answer, a timeout or the service's death.
async fn request(
    state: &Mutex<State>,
    name: &str,
    method: &str,
    params: Value,
    timeout: f64,
) -> Answer {
    let (sender, answered) = oneshot::channel();
    let number = {
        let mut guard = locked(state);
        guard.next_id += 1;
        let number = guard.next_id;
        guard.pending.insert(number, sender);
        number
    };
    let message = json!({"jsonrpc": "2.0", "id": number, "method": method, "params": params});
    let outcome = match write(state, name, &message).await {
        Ok(()) => tokio::time::timeout(Duration::from_secs_f64(timeout), answered).await,
        Err(error) => {
            locked(state).pending.remove(&number);
            return Err(error);
        }
    };
    locked(state).pending.remove(&number);
    match outcome {
        Ok(Ok(answer)) => answer,
        Ok(Err(_)) | Err(_) => Err(ServiceError::new(format!(
            "{name}: {method} was not answered within {} s",
            seconds(timeout)
        ))),
    }
}

/// Keep the last lines of the service's stderr for its failure message.
async fn read_stderr(state: Arc<Mutex<State>>, stderr: impl AsyncRead + Unpin) {
    let mut lines = BufReader::new(stderr).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let mut guard = locked(&state);
        if guard.stderr.len() == STDERR_TAIL {
            guard.stderr.pop_front();
        }
        guard.stderr.push_back(line.trim_end().to_owned());
    }
}

/// Route each stdout line until the pipe closes.
async fn read_stdout(
    state: &Arc<Mutex<State>>,
    ctx: &Context,
    plugin: &Plugin,
    stdout: impl AsyncRead + Unpin,
) {
    let mut reader = BufReader::new(stdout);
    let mut line = Vec::new();
    loop {
        line.clear();
        if !matches!(reader.read_until(b'\n', &mut line).await, Ok(1..)) {
            return;
        }
        let Ok(message) = serde_json::from_slice::<Value>(&line) else {
            eprintln!("plugin {} wrote a line that is not JSON", plugin.id);
            continue;
        };
        route(state, ctx, plugin, message);
    }
}

/// An answer to one of our requests, a notification, or a request of the service to the host.
fn route(state: &Arc<Mutex<State>>, ctx: &Context, plugin: &Plugin, message: Value) {
    let Some(members) = message.as_object() else {
        return;
    };
    let name = format!("plugin {}", plugin.id);
    match (members.get("id"), members.get("method")) {
        (Some(id), None) => {
            let sender = id.as_u64().and_then(|id| locked(state).pending.remove(&id));
            if let Some(sender) = sender {
                // the asker may have timed out: its answer is then not wanted
                let _ = sender.send(answer_of(&name, members));
            }
        }
        (None, method) => notified(
            state,
            ctx,
            plugin,
            method.and_then(Value::as_str),
            &members["params"],
        ),
        (Some(_), Some(_)) => {
            tokio::spawn(hostreq::serve(
                Arc::clone(state),
                ctx.clone(),
                plugin.clone(),
                message,
            ));
        }
    }
}

fn answer_of(name: &str, members: &serde_json::Map<String, Value>) -> Answer {
    let Some(error) = members.get("error").filter(|error| !error.is_null()) else {
        return Ok(members.get("result").cloned().unwrap_or(Value::Null));
    };
    let reason = error["message"].as_str().unwrap_or("an error");
    Err(ServiceError {
        message: format!("{name}: {reason}"),
        status: error["data"]["status"]
            .as_u64()
            .and_then(|code| u16::try_from(code).ok()),
        untrusted: None,
    })
}

/// Act on a bus notification; a refused one is logged with its reason (it has no reply).
fn notified(
    state: &Arc<Mutex<State>>,
    ctx: &Context,
    plugin: &Plugin,
    method: Option<&str>,
    params: &Value,
) {
    let text = |key: &str| params[key].as_str().unwrap_or_default();
    let done = match method {
        Some("bus/declare") => ctx
            .platform
            .bus
            .declare(&plugin.id, text("topic"), text("type")),
        Some("bus/publish") => ctx
            .platform
            .bus
            .publish(&plugin.id, text("topic"), &params["value"])
            .map(drop),
        Some("bus/subscribe") => Mode::parse(text("mode")).and_then(|mode| {
            Service::bus_reader(state, ctx, &plugin.id).subscribe(text("topic"), mode)
        }),
        other => {
            eprintln!("plugin {} sent unknown notification {other:?}", plugin.id);
            Ok(())
        }
    };
    if let Err(error) = done {
        eprintln!("plugin {}: {error}", plugin.id);
    }
}

/// Send the service each message its reader takes, as a `bus/message` notification.
async fn forward_messages(state: Arc<Mutex<State>>, reader: Arc<Reader>, plugin: String) {
    loop {
        reader.woken().await;
        for message in reader.take() {
            let mut params = message.to_json();
            params["dropped"] = message.dropped.into();
            let note = json!({"jsonrpc": "2.0", "method": "bus/message", "params": params});
            // a service that has gone cannot be told: its reader closes with its process
            let _ = write(&state, &format!("plugin {plugin}"), &note).await;
        }
    }
}

/// The process is gone: fail what waits; mark the service failed unless the host stopped it.
fn ended(state: &Arc<Mutex<State>>, plugin: &Plugin, code: i32) {
    let mut guard = locked(state);
    guard.stdin = None;
    if let Some((reader, forward)) = guard.reader.take() {
        reader.close();
        forward.abort();
    }
    let name = format!("plugin {}", plugin.id);
    let error = if guard.stopping {
        ServiceError::new(format!("{name}: its service was stopped"))
    } else {
        let tail = guard.stderr.iter().cloned().collect::<Vec<_>>().join("\n");
        let mut failure = format!("{name}: its service exited with code {code}");
        if !tail.is_empty() {
            failure.push_str(
                "; stderr:
",
            );
            failure.push_str(&tail);
        }
        guard.failure = Some(failure.clone());
        ServiceError::new(failure)
    };
    for (_, sender) in guard.pending.drain() {
        // an asker that gave up has dropped its receiver
        let _ = sender.send(Err(error.clone()));
    }
}

/// Write the reply to a service's request.
pub(crate) async fn reply(state: &Mutex<State>, plugin: &str, message: &Value) {
    // a service that has gone cannot be answered
    let _ = write(state, &format!("plugin {plugin}"), message).await;
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn members(message: &Value) -> serde_json::Map<String, Value> {
        message.as_object().cloned().unwrap_or_default()
    }

    #[test]
    fn an_answer_carries_its_result_or_names_the_plugin_in_its_error() {
        let ok = members(&json!({"jsonrpc": "2.0", "id": 1, "result": {"pong": 1}}));
        assert_eq!(answer_of("plugin p", &ok), Ok(json!({"pong": 1})));
        let nothing = members(&json!({"id": 1}));
        assert_eq!(answer_of("plugin p", &nothing), Ok(Value::Null));
        let refused = members(
            &json!({"id": 1, "error": {"code": -32000, "message": "no way", "data": {"status": 409}}}),
        );
        let error = answer_of("plugin p", &refused).unwrap_err();
        assert_eq!(
            (error.message.as_str(), error.status),
            ("plugin p: no way", Some(409))
        );
        let bare = answer_of("plugin p", &members(&json!({"id": 1, "error": {}}))).unwrap_err();
        assert_eq!(bare.message, "plugin p: an error");
    }

    #[test]
    fn a_wait_is_printed_as_python_prints_it() {
        assert_eq!(
            (seconds(30.0), seconds(0.3), seconds(10.0)),
            ("30".into(), "0.3".into(), "10".into())
        );
    }
}
