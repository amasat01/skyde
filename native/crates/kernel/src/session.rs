//! The one kernel session of the host: the connection to a target, its kernels, the cells they
//! run and the state the pages see.
//!
//! Lifecycle ops (`connect`, `disconnect`, `restart`, `shutdown`) are serialised by `lifecycle`.
//! `inner` holds the live facts behind a plain lock that is never held across an await.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use base64::Engine;
use jupyter_protocol::ConnectionInfo;
use serde_json::{Map, Value, json};
use skyde_core::Host;
use skyde_core::error::{Error, Result};
use skyde_core::protocol::Target;
use skyde_core::shared::Connection;
use skyde_core::transport::Transport;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::inspect::{EXPRESSION, KEY};
use crate::launch::{self, Facts};
use crate::media::{self, MEDIA_KEEP};
use crate::quote::{py_scalar, py_str};
use crate::runs::{Effect, Runs};
use crate::wire::{Incoming, KernelLink, Raw, Sockets};

/// Seconds a new kernel gets to answer before the start is reported as failed (a cold import of
/// numpy or torch can take 10+ s).
const READY_TIMEOUT: Duration = Duration::from_secs(30);
/// Seconds between kernel heartbeat checks: quick enough to notice a dead kernel, cheap over SSH.
const HEARTBEAT_POLL: Duration = Duration::from_secs(5);
/// Seconds between attempts to bring a lost connection back (the last one repeats).
const RETRY_DELAYS: [u64; 5] = [1, 2, 4, 8, 10];
/// The comm target `skyde_publish` opens in the kernel.
const BUS_TARGET: &str = "skyde.bus";
/// The code that defines `skyde_publish` in the kernel.
const KERNEL_PUBLISH: &str = include_str!("kernel_publish.script");
/// The code that loads the deck's env file inside the kernel, so a value never passes through
/// the host, the page or any event.
const ENV_CODE: &str = include_str!("env_file.script");

mod lifecycle;

/// What exists while connected.
struct Live {
    transport: Arc<dyn Transport>,
    connection: Connection,
    facts: Facts,
    /// Connection-level tasks: the metrics agent and the media pull.
    tasks: Vec<JoinHandle<()>>,
}

/// One kernel of the session and the task that follows it.
struct Kernel {
    link: Arc<KernelLink>,
    tasks: Vec<JoinHandle<()>>,
}

#[derive(Default)]
struct Inner {
    runs: Runs,
    live: Option<Live>,
    /// The kernels by language; the python kernel is `python`.
    kernels: HashMap<String, Kernel>,
    media: HashMap<String, Value>,
    bus_comms: HashSet<String>,
    /// What the last connect asked for, to bring a lost connection back.
    wanted: Option<(Target, Option<String>)>,
    reconnect: Option<JoinHandle<()>>,
    /// Raised by every connect and disconnect before it waits for the lifecycle lock: a connect
    /// whose number changed while it ran was withdrawn by a later one.
    attempt: u64,
}

/// How a connect ended without an error.
#[derive(Debug, PartialEq, Eq)]
pub enum Connected {
    /// The connection is up.
    Up,
    /// A later disconnect or connect withdrew the attempt while it waited (for a login, say);
    /// that later op owns the state.
    Withdrawn,
}

impl Drop for Inner {
    fn drop(&mut self) {
        for kernel in self.kernels.values() {
            kernel.tasks.iter().for_each(JoinHandle::abort);
        }
    }
}

/// The session.
pub struct Session {
    cache: PathBuf,
    lifecycle: tokio::sync::Mutex<()>,
    inner: Mutex<Inner>,
}

/// The language key of a request: `python` for none.
fn language(lang: Option<&str>) -> String {
    lang.map_or_else(|| "python".to_owned(), str::to_lowercase)
}

/// `Some(lang)` for a language other than python, as [`Runs`] keys it.
fn other_language(lang: Option<&str>) -> Option<String> {
    Some(language(lang)).filter(|name| name != "python")
}

impl Session {
    /// A session that caches pulled media under `cache`.
    #[must_use]
    pub fn new(cache: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            cache,
            lifecycle: tokio::sync::Mutex::new(()),
            inner: Mutex::default(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        // a poisoned lock only means a panic elsewhere mid-update: the facts are still valid
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The ids of the cells running now (sent in `hello`).
    #[must_use]
    pub fn pending(&self) -> Value {
        json!(self.lock().runs.pending())
    }

    /// The newest media events, oldest first (sent in `hello`).
    #[must_use]
    pub fn recent_media(&self) -> Value {
        let inner = self.lock();
        let mut events: Vec<&Value> = inner.media.values().collect();
        events.sort_by(|a, b| {
            a["mtime"]
                .as_f64()
                .partial_cmp(&b["mtime"].as_f64())
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let from = events.len().saturating_sub(MEDIA_KEEP);
        json!(events[from..])
    }

    /// The cache folder of pulled media.
    #[must_use]
    pub fn cache(&self) -> &PathBuf {
        &self.cache
    }

    /// Update the connection and kernel state and tell every page.
    fn set_state(host: &Host, conn: Option<&str>, kernel: Option<&str>, detail: &str) {
        let mut patch = Map::new();
        if let Some(conn) = conn {
            patch.insert("conn".into(), conn.into());
        }
        if let Some(kernel) = kernel {
            patch.insert("kernel".into(), kernel.into());
        }
        patch.insert("detail".into(), detail.into());
        host.set_state(patch);
    }

    /// Apply what [`Runs`] decided.
    fn apply(self: &Arc<Self>, host: &Arc<Host>, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::Event(event) => host.emit(&event),
                Effect::Idle if host.state.get("kernel") == "busy" => {
                    Self::set_state(host, None, Some("idle"), "");
                }
                Effect::Idle => {}
                Effect::Interrupt(lang) => {
                    let link = self.link(lang.as_deref());
                    tokio::spawn(async move {
                        if let Ok(link) = link {
                            // a kernel that cannot be reached is found out by its heartbeat
                            let _ = link.interrupt().await;
                        }
                    });
                }
            }
        }
    }

    /// The kernel of `lang` (python for none).
    fn link(&self, lang: Option<&str>) -> Result<Arc<KernelLink>> {
        let key = language(lang);
        let inner = self.lock();
        inner
            .kernels
            .get(&key)
            .map(|kernel| Arc::clone(&kernel.link))
            .ok_or_else(|| {
                if key == "python" {
                    Error::refused("no kernel: connect first (or restart)")
                } else {
                    Error::refused(format!("the {key} kernel is not running"))
                }
            })
    }

    /// The python kernel, refused by name when it is dead or not there.
    fn need_kernel(&self, host: &Host) -> Result<Arc<KernelLink>> {
        if host.state.get("kernel") == "dead" {
            return Err(Error::refused("the kernel died: restart it"));
        }
        self.link(None)
    }

    /// The kernel is dead: its running cells are lost.
    fn dead(self: &Arc<Self>, host: &Arc<Host>, message: &str) {
        if matches!(host.state.get("kernel").as_str(), Some("none" | "dead")) {
            return;
        }
        let effects = self.lock().runs.end_all("lost");
        self.apply(host, effects);
        Self::set_state(host, None, Some("dead"), message);
        host.emit(&json!({"ev": "error", "msg": message, "op": null}));
    }

    /// The host's transport and facts, refused by name when not connected.
    fn live(&self) -> Result<(Arc<dyn Transport>, Facts)> {
        let inner = self.lock();
        let live = inner
            .live
            .as_ref()
            .ok_or_else(|| Error::refused("not connected"))?;
        Ok((Arc::clone(&live.transport), live.facts.clone()))
    }
}

impl Session {
    /// Run a cell's code on the kernel of `lang`; its outputs and `done` follow as events. After
    /// `timeout` seconds the cell is interrupted and ends with status `timeout`.
    ///
    /// # Errors
    /// No kernel is running, or the request could not be sent.
    pub async fn execute(
        self: &Arc<Self>,
        host: &Arc<Host>,
        cell: &str,
        code: &str,
        timeout: Option<f64>,
        lang: Option<&str>,
    ) -> Result<()> {
        if let Some(other) = other_language(lang) {
            self.language_kernel(host, &other).await?;
        }
        let lang_key = other_language(lang);
        let link = if lang_key.is_some() {
            self.link(lang)?
        } else {
            self.need_kernel(host)?
        };
        let (session, timer_host) = (Arc::clone(self), Arc::clone(host));
        let register = |msg_id: &str| {
            let timer = timeout.filter(|seconds| *seconds > 0.0).map(|seconds| {
                let (session, host, id) = (
                    Arc::clone(&session),
                    Arc::clone(&timer_host),
                    msg_id.to_owned(),
                );
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_secs_f64(seconds)).await;
                    let effects = session.lock().runs.timed_out(&id);
                    session.apply(&host, effects);
                })
            });
            self.lock()
                .runs
                .start_cell(msg_id, cell, lang_key.as_deref(), timer);
        };
        link.execute(code, false, None, register).await?;
        Self::set_state(host, None, Some("busy"), "");
        Ok(())
    }

    /// Interrupt the cell of `lang`'s kernel. An interrupt asked while the cell still waits
    /// behind the host's silent setup is held until the cell begins, so it reaches the cell.
    ///
    /// # Errors
    /// No such kernel is running.
    pub fn interrupt(self: &Arc<Self>, host: &Arc<Host>, lang: Option<&str>) -> Result<()> {
        self.link(lang)?;
        let effects = self.lock().runs.interrupt(other_language(lang).as_deref());
        self.apply(host, effects);
        Ok(())
    }

    /// Run `code` on the python kernel silently: no history, no cell, no output. A failure
    /// arrives as `error {op: setup}`.
    ///
    /// # Errors
    /// No kernel is running, or the request could not be sent.
    pub async fn setup(self: &Arc<Self>, host: &Host, code: &str) -> Result<()> {
        let link = self.need_kernel(host)?;
        link.execute(code, true, None, |id| self.lock().runs.add_setup(id))
            .await?;
        Ok(())
    }

    /// Set a variable of the python kernel (a control's value) silently. The value is written
    /// as a Python literal, so a typed value can never become code.
    ///
    /// # Errors
    /// The name is not an identifier, the value is not a number, boolean or text, or no kernel
    /// is running.
    pub async fn set_var(self: &Arc<Self>, host: &Host, name: &str, value: &Value) -> Result<()> {
        let identifier = name
            .chars()
            .next()
            .is_some_and(|c| c.is_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_alphanumeric() || c == '_');
        let literal = py_scalar(value);
        let (true, Some(literal)) = (identifier, literal) else {
            return Err(Error::refused(
                "a control needs an identifier name and a number, true/false or text value",
            ));
        };
        self.setup(host, &format!("{name} = {literal}")).await
    }

    /// Ask the python kernel for its environment and variables; `kernel_inspect` follows. The
    /// request is silent and queues behind whatever the kernel runs.
    ///
    /// # Errors
    /// No kernel is running, or the request could not be sent.
    pub async fn inspect(self: &Arc<Self>, host: &Host) -> Result<()> {
        let link = self.need_kernel(host)?;
        link.execute("", true, Some((KEY, EXPRESSION)), |id| {
            self.lock().runs.add_inspect(id);
        })
        .await?;
        Ok(())
    }

    /// Give a live python kernel the environment of what is open now again.
    pub async fn resend_setup(self: &Arc<Self>, host: &Arc<Host>) {
        if host.state.get("kernel") == "dead" || self.link(None).is_err() {
            return;
        }
        let code = self.kernel_setup(host);
        // a kernel that cannot take it is found out by its heartbeat
        let _ = self.setup(host, &code).await;
    }

    /// The silent code run at every connect and restart: the workspace's folders when one is
    /// open (else a change to the working folder), then `skyde_publish`.
    fn kernel_setup(&self, host: &Host) -> String {
        let (target, cwd) = match self.lock().live.as_ref() {
            Some(live) => (live.connection.target.clone(), live.facts.cwd.clone()),
            None => (Target::default(), String::new()),
        };
        let folders = match host.workspace.get() {
            Some(workspace) => workspace.kernel_setup(&target),
            None => format!("import os; os.chdir({})", py_str(&cwd)),
        };
        format!("{folders}\n{KERNEL_PUBLISH}")
    }
}

impl Session {
    /// Start a kernel client on `info` (ports forwarded to this Mac), following it.
    async fn open_kernel(
        self: &Arc<Self>,
        host: &Arc<Host>,
        key: &str,
        info: Value,
        fresh_tmux: Option<&str>,
        beat: bool,
    ) -> Result<()> {
        let (transport, _) = self.live()?;
        let mut info: ConnectionInfo = serde_json::from_value(info)
            .map_err(|e| Error::transport(format!("unreadable kernel file: {e}")))?;
        for port in [
            &mut info.shell_port,
            &mut info.iopub_port,
            &mut info.stdin_port,
            &mut info.control_port,
            &mut info.hb_port,
        ] {
            *port = transport.forward(*port).await?;
        }
        let mut sockets = Sockets::connect(&info).await?;
        if let Some(tmux) = fresh_tmux {
            let alive = format!("tmux has-session -t {}", launch::tmux_target(tmux));
            let running = || {
                let (transport, alive) = (Arc::clone(&transport), alive.clone());
                async move {
                    // a host that does not answer is not proof that the kernel ended
                    transport
                        .run(&alive, None, skyde_core::transport::RUN_TIMEOUT)
                        .await
                        .map_or(true, |output| output.status == 0)
                }
            };
            sockets.wait_ready(READY_TIMEOUT, running).await?;
        }
        let (incoming, inbox) = mpsc::unbounded_channel();
        let link = Arc::new(sockets.follow(incoming));
        let mut tasks = vec![tokio::spawn(
            Arc::clone(self).consume(Arc::clone(host), inbox),
        )];
        if beat {
            tasks.push(tokio::spawn(
                Arc::clone(self).heartbeat(Arc::clone(host), Arc::clone(&link)),
            ));
        }
        self.lock()
            .kernels
            .insert(key.to_owned(), Kernel { link, tasks });
        Ok(())
    }

    /// The task that handles what one kernel sends.
    async fn consume(
        self: Arc<Self>,
        host: Arc<Host>,
        mut inbox: mpsc::UnboundedReceiver<Incoming>,
    ) {
        while let Some(incoming) = inbox.recv().await {
            match incoming {
                Incoming::IoPub(raw) => self.on_iopub(&host, &raw),
                Incoming::Shell(raw) => {
                    let effects = self.lock().runs.on_shell(
                        &raw.msg_type,
                        raw.parent.as_deref(),
                        &raw.content,
                    );
                    self.apply(&host, effects);
                }
                Incoming::Failed(error) => {
                    self.dead(&host, &format!("kernel channel failed: {error}"));
                    return;
                }
            }
        }
    }

    /// An iopub message: bus comms first (a `skyde_publish` can come from a thread or a cell of an
    /// earlier run), then the outputs and statuses of known cells.
    fn on_iopub(self: &Arc<Self>, host: &Arc<Host>, raw: &Raw) {
        if matches!(raw.msg_type.as_str(), "comm_open" | "comm_msg") {
            self.bus_comm(host, raw);
            return;
        }
        let effects = self
            .lock()
            .runs
            .on_iopub(&raw.msg_type, raw.parent.as_deref(), &raw.content);
        self.apply(host, effects);
    }

    /// Publish what a kernel's `skyde.bus` comm carries; any other comm is ignored. A refused
    /// message is reported as an `error` event.
    fn bus_comm(&self, host: &Host, raw: &Raw) {
        let comm = raw.content["comm_id"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        if raw.msg_type == "comm_open" {
            if raw.content["target_name"] == BUS_TARGET {
                self.lock().bus_comms.insert(comm);
            }
            return;
        }
        let Some(bus) = host
            .bus
            .get()
            .filter(|_| self.lock().bus_comms.contains(&comm))
        else {
            return;
        };
        let data = &raw.content["data"];
        let topic = data["topic"].as_str().unwrap_or_default();
        let kind = data["type"].as_str().unwrap_or_default();
        let published = bus_value(kind, &data["value"], &raw.buffers).and_then(|value| {
            bus.declare("kernel", topic, kind)
                .and_then(|()| bus.publish("kernel", topic, value))
        });
        if let Err(error) = published {
            host.emit(
                &json!({"ev": "error", "msg": format!("skyde_publish: {error}"), "op": null}),
            );
        }
    }

    /// Heartbeat poll of the python kernel: two misses in a row mark it dead (one can be a busy
    /// kernel or a slow link). A lost host is not found here: the transport says so itself.
    async fn heartbeat(self: Arc<Self>, host: Arc<Host>, link: Arc<KernelLink>) {
        let mut misses = 0;
        loop {
            tokio::time::sleep(HEARTBEAT_POLL).await;
            misses = if link.alive().await { 0 } else { misses + 1 };
            if misses >= 2 {
                self.dead(&host, "the kernel stopped responding");
                return;
            }
        }
    }

    /// The kernel of another language, started on its first cell.
    async fn language_kernel(self: &Arc<Self>, host: &Arc<Host>, lang: &str) -> Result<()> {
        if self.lock().kernels.contains_key(lang) {
            return Ok(());
        }
        if !media::is_session_name(lang) {
            return Err(Error::refused(format!("bad language name '{lang}'")));
        }
        let (transport, facts) = self.live()?;
        let info = launch::start_language(&*transport, &facts, lang).await?;
        let tmux = format!("{}-{lang}", facts.tmux);
        self.open_kernel(host, lang, info, Some(&tmux), false).await
    }

    /// Stop the kernels of other languages (and end their tmux sessions with `kill`).
    async fn stop_language_kernels(&self, kill: bool) {
        let stopped: Vec<(String, Kernel)> = {
            let mut inner = self.lock();
            let names: Vec<String> = inner
                .kernels
                .keys()
                .filter(|k| *k != "python")
                .cloned()
                .collect();
            names
                .into_iter()
                .filter_map(|name| inner.kernels.remove(&name).map(|k| (name, k)))
                .collect()
        };
        let live = self.live().ok();
        for (lang, kernel) in stopped {
            kernel.tasks.iter().for_each(JoinHandle::abort);
            if let (true, Some((transport, facts))) = (kill, live.as_ref()) {
                launch::kill_tmux(&**transport, &format!("{}-{lang}", facts.tmux)).await;
            }
        }
    }

    /// Stop every kernel client (the kernels themselves keep running in tmux).
    async fn stop_clients(&self) {
        self.stop_language_kernels(false).await;
        let python = self.lock().kernels.remove("python");
        if let Some(kernel) = python {
            kernel.tasks.iter().for_each(JoinHandle::abort);
        }
    }

    /// Connect the python kernel (adopting a running one) and queue the silent setup ahead of any
    /// cell; the kernel runs requests in order.
    async fn start_client(self: &Arc<Self>, host: &Arc<Host>, fresh: bool) -> Result<()> {
        let (transport, facts) = self.live()?;
        let (info, started) = launch::kernel_info(&*transport, &facts, fresh).await?;
        self.open_kernel(
            host,
            "python",
            info,
            started.then_some(facts.tmux.as_str()),
            true,
        )
        .await?;
        let code = self.kernel_setup(host);
        self.setup(host, &code).await?;
        if let Some(file) = &facts.env_file {
            self.setup(host, &ENV_CODE.replace("{path}", &py_str(file)))
                .await?;
        }
        Ok(())
    }
}

/// The bus value of an `skyde_publish` message: an array's bytes travel as the comm's one buffer and
/// become the bus's base64 `data`; a scalar or a table is its JSON value.
fn bus_value(kind: &str, value: &Value, buffers: &[Vec<u8>]) -> Result<Value> {
    if kind != "array" {
        return Ok(value.clone());
    }
    let ([bytes], Some(described)) = (buffers, value.as_object()) else {
        return Err(Error::refused(
            "an array comes as {dtype, shape} with exactly one buffer",
        ));
    };
    let mut array = described.clone();
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    array.insert("data".into(), Value::String(data));
    Ok(Value::Object(array))
}
