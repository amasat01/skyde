//! The session's lifecycle: connect, disconnect, the reconnect of a lost connection, restart
//! and shutdown of the kernel.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Map, Value};
use skyde_core::Host;
use skyde_core::error::{Error, Result};
use skyde_core::protocol::Target;
use skyde_core::shared::Connection;
use skyde_core::transport::Transport;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use super::{Connected, Live, RETRY_DELAYS, Session, other_language};
use crate::media;
use crate::{agent, launch};

impl Session {
    /// (Re)connect to `target`: open its transport, check the host, run the connect hooks and
    /// start or adopt the kernel. `outputs` is the target's `outputs` option (the outputs folder
    /// on the host). A connection that is up is ended first.
    ///
    /// # Errors
    /// The session name is bad, the host cannot be reached or does not have what a kernel
    /// needs; the state is `disconnected` with the reason.
    pub async fn connect(
        self: &Arc<Self>,
        host: &Arc<Host>,
        mut target: Target,
        outputs: Option<String>,
    ) -> Result<Connected> {
        let name = target.session.clone().filter(|name| !name.is_empty());
        let name = name.unwrap_or_else(|| "default".to_owned());
        if !media::is_session_name(&name) {
            return Err(Error::refused(
                "session name must be 1-32 characters of A-Z a-z 0-9 _ -",
            ));
        }
        let attempt = self.withdraw_attempt(host);
        let _lifecycle = self.lifecycle.lock().await;
        self.stop_running(host);
        let python = target.python.clone().filter(|python| !python.is_empty());
        target.python = Some(python.unwrap_or_else(|| "python3".to_owned()));
        target.session = Some(name.clone());
        {
            let mut inner = self.lock();
            let previous = inner.wanted.as_ref().and_then(|(t, _)| t.session.clone());
            if previous.as_deref() != Some(name.as_str()) {
                inner.media.clear();
            }
            inner.wanted = Some((target.clone(), outputs.clone()));
        }
        let mut patch = Map::new();
        patch.insert("conn".into(), "connecting".into());
        patch.insert("kernel".into(), "none".into());
        patch.insert("detail".into(), "".into());
        patch.insert("cwd".into(), Value::Null);
        patch.insert("target".into(), serde_json::to_value(&target)?);
        host.set_state(patch);
        match self.attach(host, &target, outputs.as_deref()).await {
            Ok(()) => Ok(Connected::Up),
            Err(_) if self.lock().attempt != attempt => Ok(Connected::Withdrawn),
            Err(error) => {
                Self::set_state(host, Some("disconnected"), Some("none"), &error.to_string());
                Err(error)
            }
        }
    }

    /// Close the connection; the kernel keeps running on the host.
    pub async fn disconnect(self: &Arc<Self>, host: &Arc<Host>) {
        self.withdraw_attempt(host);
        let _lifecycle = self.lifecycle.lock().await;
        self.end_connection(host).await;
    }

    /// Withdraw the connect in progress, if any, and return the number of the new attempt. A
    /// connect holds the lifecycle lock while its login waits for the user, so this runs before
    /// the lock is taken: the waiting login fails and the lock is given up.
    fn withdraw_attempt(&self, host: &Host) -> u64 {
        let (attempt, wanted) = {
            let mut inner = self.lock();
            inner.attempt += 1;
            let wanted = inner.wanted.as_ref().map(|(target, _)| target.clone());
            (inner.attempt, wanted)
        };
        if let (Some(target), Some(connector)) = (wanted, host.connector.get()) {
            connector.cancel_logins(&target);
        }
        attempt
    }

    /// End the connection: running cells are aborted, the hooks and tasks end, the state is
    /// `disconnected`.
    async fn end_connection(self: &Arc<Self>, host: &Arc<Host>) {
        self.stop_running(host);
        self.drop_connection(host, None).await;
        let mut patch = Map::new();
        patch.insert("conn".into(), "disconnected".into());
        patch.insert("kernel".into(), "none".into());
        patch.insert("detail".into(), "".into());
        patch.insert("cwd".into(), Value::Null);
        host.set_state(patch);
    }

    /// Abort a reconnect in progress and end every running cell as `aborted`.
    fn stop_running(self: &Arc<Self>, host: &Arc<Host>) {
        let (reconnect, effects) = {
            let mut inner = self.lock();
            (inner.reconnect.take(), inner.runs.end_all("aborted"))
        };
        if let Some(task) = reconnect {
            task.abort();
        }
        self.apply(host, effects);
    }

    /// Stop everything of the connection: `host.connection` becomes `next` (the connection that
    /// replaces this one, or `None` for a true end) and then the disconnect hooks run, so a hook
    /// can tell a replacement from an end; terminals end while the transport still answers.
    /// Then come the kernel clients, the tasks and the transport.
    pub(super) async fn drop_connection(&self, host: &Arc<Host>, next: Option<&Connection>) {
        let live = {
            let mut inner = self.lock();
            inner.bus_comms.clear();
            inner.live.take()
        };
        *host
            .connection
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = next.cloned();
        if let Some(live) = &live {
            host.disconnected(&live.connection).await;
        }
        self.stop_clients().await;
        if let Some(live) = live {
            live.tasks.iter().for_each(JoinHandle::abort);
            // a connection that is already dead cannot be closed more
            let _ = live.transport.close().await;
        }
    }

    /// Bring everything up on a fresh transport. The host is checked first; only then is the
    /// connection that was up replaced, so the disconnect hooks see the new one as live. On any
    /// failure the connection is dropped.
    async fn attach(
        self: &Arc<Self>,
        host: &Arc<Host>,
        target: &Target,
        outputs: Option<&str>,
    ) -> Result<()> {
        let connector = host
            .connector
            .get()
            .ok_or_else(|| Error::refused("no host connections are available"))?;
        let transport = connector.open(target).await?;
        let checked = Self::check_host(host, target, outputs, &transport).await;
        let (facts, connection) = match checked {
            Ok(found) => found,
            Err(error) => {
                self.drop_connection(host, None).await;
                let _ = transport.close().await;
                return Err(error);
            }
        };
        self.drop_connection(host, Some(&connection)).await;
        let up = self.bring_up(host, &transport, facts, connection).await;
        if up.is_err() {
            self.drop_connection(host, None).await;
            let _ = transport.close().await;
        }
        up
    }

    /// Check what a kernel needs on the host and resolve its folders: the facts and the
    /// connection (its target's working folder resolved).
    async fn check_host(
        host: &Host,
        target: &Target,
        outputs: Option<&str>,
        transport: &Arc<dyn Transport>,
    ) -> Result<(launch::Facts, Connection)> {
        // before the agent's install makes the new folder, or both would exist
        if let Some(old) = launch::adopt_legacy_home(&**transport).await? {
            host.emit(&serde_json::json!({
                "ev": "error", "op": null,
                "msg": format!(
                    "{old} on the host is left over from an earlier release; ~/.skyde is used and \
                     the old folder can be deleted"
                ),
            }));
        }
        let python = target.python.as_deref().unwrap_or("python3");
        let interpreter = launch::prepare_host(&**transport, python).await?;
        agent::install(&**transport).await?;
        let session = target.session.as_deref().unwrap_or("default");
        let word = skyde_core::shell::quote(&interpreter);
        let facts = launch::resolve_folders(&**transport, target, session, word, outputs).await?;
        // the connection names the interpreter itself, not the environment folder it was given as
        let mut connected = target.clone();
        connected.cwd = Some(facts.cwd.clone());
        connected.python = Some(interpreter);
        Ok((
            facts,
            Connection {
                target: connected,
                transport: Arc::clone(transport),
            },
        ))
    }

    async fn bring_up(
        self: &Arc<Self>,
        host: &Arc<Host>,
        transport: &Arc<dyn Transport>,
        facts: launch::Facts,
        connection: Connection,
    ) -> Result<()> {
        self.lock().live = Some(Live {
            transport: Arc::clone(transport),
            connection: connection.clone(),
            facts: facts.clone(),
            tasks: Vec::new(),
        });
        host.connected(&connection).await?;
        let mut patch = Map::new();
        patch.insert("kernel".into(), "starting".into());
        patch.insert("cwd".into(), facts.cwd.clone().into());
        patch.insert("detail".into(), "".into());
        host.set_state(patch);
        self.start_client(host, false).await?;
        self.start_connection_tasks(host);
        let kernel = if self.lock().runs.pending().is_empty() {
            "idle"
        } else {
            "busy"
        };
        Self::set_state(host, Some("connected"), Some(kernel), &facts.warning);
        Ok(())
    }

    /// Start the metrics agent and the media pull of the connection, and watch for the host
    /// dropping it.
    fn start_connection_tasks(self: &Arc<Self>, host: &Arc<Host>) {
        let Ok((transport, facts)) = self.live() else {
            return;
        };
        let (announce, announced) = mpsc::unbounded_channel();
        let agent = agent::start(host, &transport, &facts.python, &facts.outputs, announce);
        let pull = tokio::spawn(Arc::clone(self).pull(
            Arc::clone(host),
            Arc::clone(&transport),
            facts,
            announced,
        ));
        let (session, lost_host) = (Arc::clone(self), Arc::clone(host));
        let lost = tokio::spawn(async move {
            transport.lost().await;
            session.connection_lost(&lost_host);
        });
        if let Some(live) = self.lock().live.as_mut() {
            live.tasks.extend([agent, pull, lost]);
        }
    }

    /// The task that fetches each announced file into the cache and announces it to the pages.
    async fn pull(
        self: Arc<Self>,
        host: Arc<Host>,
        transport: Arc<dyn Transport>,
        facts: launch::Facts,
        mut announced: mpsc::UnboundedReceiver<Value>,
    ) {
        let root = self.cache.join(&facts.session);
        let _ = tokio::fs::create_dir_all(&root).await;
        while let Some(file) = announced.recv().await {
            let Some((name, size, mtime)) = media::announced(&file) else {
                continue;
            };
            let unchanged = self.lock().media.get(&name).is_some_and(|last| {
                last["size"].as_u64() == Some(size) && last["mtime"].as_f64() == Some(mtime)
            });
            if unchanged {
                continue;
            }
            let from = format!("{}/{name}", facts.outputs);
            if let Err(error) = transport.get(&from, &root.join(&name), mtime).await {
                host.emit(&serde_json::json!({"ev": "error", "msg": format!("media {name}: {error}"), "op": null}));
                continue;
            }
            let event = media::media_event(&facts.session, &name, size, mtime);
            self.lock().media.insert(name, event.clone());
            host.emit(&event);
        }
    }

    /// The host stopped answering: bring the connection back with growing delays. Running cells
    /// are marked `lost`: they may still finish on the host, but their output can no longer be
    /// followed.
    pub(super) fn connection_lost(self: &Arc<Self>, host: &Arc<Host>) {
        let task = tokio::spawn(Arc::clone(self).reconnect(Arc::clone(host)));
        self.lock().reconnect = Some(task);
    }

    async fn reconnect(self: Arc<Self>, host: Arc<Host>) {
        let effects = self.lock().runs.end_all("lost");
        self.apply(&host, effects);
        Self::set_state(&host, Some("reconnecting"), Some("none"), "");
        self.drop_connection(&host, None).await;
        let wanted = self.lock().wanted.clone();
        let Some((target, outputs)) = wanted else {
            return;
        };
        for attempt in 0.. {
            let wait = RETRY_DELAYS[attempt.min(RETRY_DELAYS.len() - 1)];
            tokio::time::sleep(Duration::from_secs(wait)).await;
            let Err(error) = self.attach(&host, &target, outputs.as_deref()).await else {
                return;
            };
            if matches!(error, Error::Transport { fatal: true, .. }) {
                Self::set_state(
                    &host,
                    Some("disconnected"),
                    Some("none"),
                    &error.to_string(),
                );
                host.emit(
                    &serde_json::json!({"ev": "error", "msg": error.to_string(), "op": "connect"}),
                );
                return;
            }
            Self::set_state(
                &host,
                Some("reconnecting"),
                Some("none"),
                &error.to_string(),
            );
        }
    }

    /// Restart the kernel of `lang`, or the python kernel and with it every other language's.
    /// Another language's kernel starts again on its next cell. On failure the kernel state is
    /// `none`.
    ///
    /// # Errors
    /// Not connected, or the new kernel cannot start.
    pub async fn restart(self: &Arc<Self>, host: &Arc<Host>, lang: Option<&str>) -> Result<()> {
        let _lifecycle = self.lifecycle.lock().await;
        let (transport, facts) = self.live()?;
        if let Some(other) = other_language(lang) {
            let kernel = self.lock().kernels.remove(&other);
            if let Some(kernel) = kernel {
                kernel.tasks.iter().for_each(JoinHandle::abort);
                launch::kill_tmux(&*transport, &format!("{}-{other}", facts.tmux)).await;
            }
            return Ok(());
        }
        let restarted = async {
            self.stop_language_kernels(true).await;
            self.stop_clients().await;
            let effects = self.lock().runs.end_all("aborted");
            self.apply(host, effects);
            Self::set_state(host, None, Some("starting"), "");
            self.start_client(host, true).await?;
            Self::set_state(host, None, Some("idle"), "");
            Ok::<(), Error>(())
        };
        restarted.await.inspect_err(|error| {
            Self::set_state(host, None, Some("none"), &error.to_string());
        })
    }

    /// Stop the kernel (end its tmux session); the connection stays up.
    ///
    /// # Errors
    /// Not connected.
    pub async fn shutdown_kernel(self: &Arc<Self>, host: &Arc<Host>) -> Result<()> {
        let _lifecycle = self.lifecycle.lock().await;
        let (transport, facts) = self.live()?;
        self.end_kernel(host, &*transport, &facts).await;
        Self::set_state(host, None, Some("none"), "");
        Ok(())
    }

    /// Stop every kernel of the session on `transport` and end its tmux session `facts.tmux`;
    /// the running cells end `aborted`.
    async fn end_kernel(
        self: &Arc<Self>,
        host: &Arc<Host>,
        transport: &dyn Transport,
        facts: &launch::Facts,
    ) {
        self.stop_language_kernels(true).await;
        self.stop_clients().await;
        let effects = self.lock().runs.end_all("aborted");
        self.apply(host, effects);
        launch::kill_tmux(transport, &facts.tmux).await;
    }

    /// The host is stopping (the app quits): shut the kernel down and end its tmux session, then
    /// end the connection, without touching the page state. Quitting the app never leaves its
    /// kernel running on the target.
    pub async fn close(self: &Arc<Self>, host: &Arc<Host>) {
        let reconnect = self.lock().reconnect.take();
        if let Some(task) = reconnect {
            task.abort();
        }
        // not connected: no kernel of this host is running, so there is none to shut down
        if let Ok((transport, facts)) = self.live() {
            let _lifecycle = self.lifecycle.lock().await;
            self.end_kernel(host, &*transport, &facts).await;
        }
        self.drop_connection(host, None).await;
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use std::path::Path;
    use std::sync::Mutex;
    use std::time::Duration;

    use futures::future::BoxFuture;
    use futures::stream::BoxStream;
    use skyde_core::transport::{Child, Progress, Pty, Reader, RunOutput, Writer};
    use skyde_core::{Config, Registry};

    use super::*;

    /// A transport that only closes: the hooks under test never use it.
    struct Closing;

    fn refused<'a, T: Send + 'a>() -> BoxFuture<'a, Result<T>> {
        Box::pin(async { Err(Error::refused("not a real transport")) })
    }

    impl Transport for Closing {
        fn run<'a>(
            &'a self,
            _: &'a str,
            _: Option<&'a str>,
            _: Duration,
        ) -> BoxFuture<'a, Result<RunOutput>> {
            refused()
        }
        fn spawn<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Result<Child>> {
            refused()
        }
        fn stream_lines<'a>(
            &'a self,
            _: &'a str,
        ) -> BoxFuture<'a, Result<BoxStream<'static, String>>> {
            refused()
        }
        fn forward(&self, _: u16) -> BoxFuture<'_, Result<u16>> {
            refused()
        }
        fn tunnel(&self, _: u16) -> BoxFuture<'_, Result<(Reader, Writer)>> {
            refused()
        }
        fn get<'a>(&'a self, _: &'a str, _: &'a Path, _: f64) -> BoxFuture<'a, Result<()>> {
            refused()
        }
        fn send<'a>(
            &'a self,
            _: &'a Path,
            _: &'a str,
            _: Option<Progress<'a>>,
        ) -> BoxFuture<'a, Result<()>> {
            refused()
        }
        fn pty<'a>(&'a self, _: &'a str, _: u16, _: u16) -> BoxFuture<'a, Result<Box<dyn Pty>>> {
            refused()
        }
        fn close(&self) -> BoxFuture<'_, Result<()>> {
            Box::pin(async { Ok(()) })
        }

        fn lost(&self) -> BoxFuture<'_, ()> {
            Box::pin(std::future::pending())
        }
    }

    fn connection(folder: &str) -> Connection {
        let target = Target {
            cwd: Some(folder.into()),
            ..Target::default()
        };
        Connection {
            target,
            transport: Arc::new(Closing),
        }
    }

    /// The folder of the live connection each disconnect hook saw, `-` for none.
    fn hooked_host() -> (Arc<Host>, Arc<Mutex<Vec<String>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        let mut registry = Registry::default();
        registry.on_disconnect(Arc::new(move |host, ended| {
            let live = host
                .connection
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|c| c.target.cwd.clone());
            log.lock().unwrap().push(format!(
                "{} -> {}",
                ended.target.cwd.unwrap(),
                live.unwrap_or("-".into())
            ));
            Box::pin(async {})
        }));
        let config = Config {
            frontend: std::env::temp_dir(),
            token: "t".into(),
            state_dir: std::env::temp_dir(),
            deck: None,
            plugins: std::env::temp_dir(),
            share_bind: None,
            appearance: false,
            open_window: false,
            python: "python3".into(),
        };
        (Host::new(config, registry), seen)
    }

    fn live(session: &Session, connection: &Connection) {
        session.lock().live = Some(Live {
            transport: Arc::clone(&connection.transport),
            connection: connection.clone(),
            facts: launch::Facts {
                session: "s".into(),
                tmux: "skyde-s".into(),
                dir: ".skyde/s".into(),
                python: "python3".into(),
                outputs: "/o".into(),
                cwd: "/a".into(),
                env_file: None,
                warning: String::new(),
            },
            tasks: Vec::new(),
        });
    }

    #[tokio::test]
    async fn the_live_connection_is_set_before_the_disconnect_hooks_run() {
        let (host, seen) = hooked_host();
        let session = Session::new(std::env::temp_dir());
        let (old, new) = (connection("/a"), connection("/b"));
        live(&session, &old);
        session.drop_connection(&host, Some(&new)).await; // a connect replaces the connection
        live(&session, &new);
        session.drop_connection(&host, None).await; // a true end
        assert_eq!(*seen.lock().unwrap(), ["/a -> /b", "/b -> -"]);
        assert!(host.connection.lock().unwrap().is_none());
    }
}
