//! Watched files: the set a page asked to be told about, per root, and what was last reported.
//!
//! The workspace root is watched by the file system's own notifications (`notify`); the target
//! root is polled every two seconds through the connected host, never opening a connection for
//! the check. Each check compares the files' hashes with the last ones seen and reports every
//! difference as `file_changed`; a file seen for the first time only gets its baseline.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use notify::{RecursiveMode, Watcher};
use serde_json::json;
use skyde_core::Host;
use skyde_core::error::{Error, Result};
use skyde_core::protocol::events::FileChanged;
use skyde_core::protocol::{Root, Target};
use tokio::sync::{Mutex, OwnedMutexGuard};
use tokio::task::JoinHandle;

use crate::local::{self, SeenCache, real_path};
use crate::remote;
use crate::state::{self, root_name};
use crate::types::WATCH_MAX;

/// Seconds between two polls of the target root.
const TARGET_POLL: Duration = Duration::from_secs(2);
/// How long notifications are collected before a check, so a save's several events cost one.
const SETTLE: Duration = Duration::from_millis(50);

/// What one root's watch knows: where its files are and the hash last seen for each.
pub struct State {
    target: Option<Target>,
    paths: Vec<String>,
    last: HashMap<String, Option<String>>,
    seen: SeenCache,
}

impl State {
    /// Record `hash` as the file's current version: a save by this host is not a change.
    pub fn saved(&mut self, path: &str, hash: &str) {
        if self.paths.iter().any(|p| p == path) {
            self.last.insert(path.to_owned(), Some(hash.to_owned()));
        }
    }
}

struct Watch {
    state: Arc<Mutex<State>>,
    task: JoinHandle<()>,
}

#[derive(Default)]
struct Slots {
    workspace: Option<Watch>,
    target: Option<Watch>,
}

impl Slots {
    fn slot(&mut self, root: Root) -> &mut Option<Watch> {
        match root {
            Root::Workspace => &mut self.workspace,
            Root::Target => &mut self.target,
        }
    }
}

/// The watches of both roots.
#[derive(Default)]
pub struct Watches {
    slots: Mutex<Slots>,
}

impl Watches {
    /// Replace the watched set of `root` by `paths` (an empty list stops watching it); a file
    /// kept in the set keeps what was last reported for it. A new file with a page hash in
    /// `hashes` starts from that version, so the first check reports a file that changed after
    /// the page read it; without one it starts from what the file is now.
    ///
    /// # Errors
    /// The set is over the cap, or the baseline check failed.
    pub async fn set(
        &self,
        host: &Arc<Host>,
        root: Root,
        target: Option<Target>,
        paths: Vec<String>,
        mut hashes: HashMap<String, String>,
    ) -> Result<()> {
        if paths.len() > WATCH_MAX {
            return Err(Error::refused(format!(
                "at most {WATCH_MAX} files can be watched, got {}",
                paths.len()
            )));
        }
        // the stop and the registration below must not interleave with another call
        let mut slots = self.slots.lock().await;
        let old = slots.slot(root).take();
        let (mut last, mut seen) = (HashMap::new(), SeenCache::new());
        if let Some(old) = old {
            old.task.abort();
            let mut old = old.state.lock().await;
            last = std::mem::take(&mut old.last);
            seen = std::mem::take(&mut old.seen);
        }
        if paths.is_empty() {
            return Ok(());
        }
        last.retain(|path, _| paths.contains(path));
        for path in &paths {
            if let (false, Some(hash)) = (last.contains_key(path), hashes.remove(path)) {
                last.insert(path.clone(), Some(hash));
            }
        }
        let state = Arc::new(Mutex::new(State {
            target,
            paths,
            last,
            seen,
        }));
        let wake = Arc::new(tokio::sync::Notify::new());
        let watcher = (root == Root::Workspace)
            .then(|| start_notifier(host, &state, &wake))
            .transpose()?;
        check(host, root, &mut *state.lock().await).await?;
        let task = tokio::spawn(poll(
            Arc::clone(host),
            root,
            Arc::clone(&state),
            wake,
            watcher,
        ));
        *slots.slot(root) = Some(Watch { state, task });
        Ok(())
    }

    /// End every watch (the connection ended).
    pub async fn stop_all(&self) {
        let mut slots = self.slots.lock().await;
        for root in [Root::Workspace, Root::Target] {
            if let Some(old) = slots.slot(root).take() {
                old.task.abort();
            }
        }
    }

    /// End the watch of `root`.
    pub async fn stop(&self, root: Root) {
        if let Some(old) = self.slots.lock().await.slot(root).take() {
            old.task.abort();
        }
    }

    /// Hold the state of `root`'s watch (when there is one) while a file is written, so a check
    /// cannot see the new bytes before the write recorded them as its own.
    pub async fn hold(&self, root: Root) -> Option<OwnedMutexGuard<State>> {
        let state = Arc::clone(&self.slots.lock().await.slot(root).as_ref()?.state);
        Some(state.lock_owned().await)
    }
}

/// Watch the workspace folder; every event on a watched file (or its folder) wakes the poller.
fn start_notifier(
    host: &Host,
    state: &Arc<Mutex<State>>,
    wake: &Arc<tokio::sync::Notify>,
) -> Result<notify::RecommendedWatcher> {
    let folder = state::root_folder(host)?;
    let watched: Vec<PathBuf> = state
        .try_lock()
        .map(|s| s.paths.iter().map(|p| real_path(&folder.join(p))).collect())
        .unwrap_or_default();
    let wake = Arc::clone(wake);
    let mut notifier = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let Ok(event) = event else { return };
        let touches = |path: &PathBuf| watched.iter().any(|w| w.starts_with(path));
        if !event.kind.is_access() && event.paths.iter().any(touches) {
            wake.notify_one();
        }
    })
    .map_err(|e| Error::refused(format!("cannot watch the workspace: {e}")))?;
    notifier
        .watch(&folder, RecursiveMode::Recursive)
        .map_err(|e| Error::refused(format!("cannot watch the workspace: {e}")))?;
    Ok(notifier)
}

/// Compare the watched files with what was last seen and emit `file_changed` per difference.
async fn check(host: &Arc<Host>, root: Root, state: &mut State) -> Result<()> {
    let current = match root {
        Root::Workspace => {
            let folder = state::root_folder(host)?;
            let (paths, mut seen) = (state.paths.clone(), std::mem::take(&mut state.seen));
            let (found, seen) = tokio::task::spawn_blocking(move || {
                let found = local::hashes(&folder, &paths, &mut seen);
                (found, seen)
            })
            .await
            .map_err(|e| Error::refused(e.to_string()))?;
            state.seen = seen;
            found?
        }
        Root::Target => match target_hashes(host, state).await? {
            Some(found) => found,
            None => return Ok(()),
        },
    };
    for (path, digest) in state.paths.clone().into_iter().zip(current) {
        if state
            .last
            .get(&path)
            .is_some_and(|previous| *previous != digest)
        {
            host.send(&FileChanged {
                root,
                path: path.clone(),
                hash: digest.clone(),
            });
        }
        state.last.insert(path, digest);
    }
    Ok(())
}

/// The target files' hashes; `None` (skip this check) while the session is not connected to the
/// host, so no connection is opened and no prompt relayed every few seconds.
async fn target_hashes(host: &Host, state: &State) -> Result<Option<Vec<Option<String>>>> {
    let Some(target) = &state.target else {
        return Ok(None);
    };
    let live = host
        .connection
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    if !skyde_core::shared::connected_to(live.as_ref(), target) {
        return Ok(None);
    }
    match live {
        Some(connection) => remote::hashes(&*connection.transport, target, &state.paths)
            .await
            .map(Some),
        None => Ok(None),
    }
}

/// The poller: check on every notification (workspace) or every two seconds (target). A failing
/// check is reported once, then again only after a check succeeded.
async fn poll(
    host: Arc<Host>,
    root: Root,
    state: Arc<Mutex<State>>,
    wake: Arc<tokio::sync::Notify>,
    // held so the notifications keep coming for as long as this task runs
    _watcher: Option<notify::RecommendedWatcher>,
) {
    let mut failed = false;
    loop {
        if root == Root::Workspace {
            wake.notified().await;
            tokio::time::sleep(SETTLE).await;
        } else {
            tokio::time::sleep(TARGET_POLL).await;
        }
        let outcome = check(&host, root, &mut *state.lock().await).await;
        match outcome {
            Ok(()) => failed = false,
            Err(error) if !failed => {
                failed = true;
                host.emit(&json!({
                    "ev": "error",
                    "msg": format!("watch {}: {error}", root_name(root)),
                    "op": "watch_files",
                }));
            }
            Err(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use sha2::{Digest, Sha256};
    use skyde_core::pages::Frame;

    use super::*;
    use crate::layout::create_workspace;
    use crate::state::Files;
    use crate::testing::host;

    fn digest(text: &str) -> String {
        format!("{:x}", Sha256::digest(text.as_bytes()))
    }

    /// Open a workspace holding `notes.txt` (with `old`), then a page; the file becomes `new`
    /// and the watch starts with `page_hash` for it. Returns the `file_changed` events the page
    /// receives within a second.
    async fn changes_after_watch(page_hash: Option<String>) -> Vec<serde_json::Value> {
        let dir = tempfile::tempdir().unwrap();
        let host = host(&dir.path().join("state"));
        let workspace = create_workspace(dir.path().join("talk").to_str().unwrap())
            .await
            .unwrap();
        let notes = workspace.path("notes.txt");
        let files = Files::new(&host.config);
        files.set_workspace(&host, Some(Arc::new(workspace)));
        std::fs::write(&notes, "old").unwrap();
        let page = host.pages.open(true);
        // the page read "old"; the file changes before the host starts the watch
        std::fs::write(&notes, "new").unwrap();
        let hashes = page_hash
            .map(|hash| HashMap::from([("notes.txt".to_owned(), hash)]))
            .unwrap_or_default();
        files
            .watches
            .set(
                &host,
                Root::Workspace,
                None,
                vec!["notes.txt".to_owned()],
                hashes,
            )
            .await
            .unwrap();
        let mut events = Vec::new();
        while let Ok(Some(batch)) =
            tokio::time::timeout(Duration::from_secs(1), page.next_batch()).await
        {
            events.extend(batch.into_iter().filter_map(|frame| match frame {
                Frame::Event(event) if event["ev"] == "file_changed" => Some(event),
                _ => None,
            }));
        }
        events
    }

    #[tokio::test]
    async fn a_file_that_changed_after_the_page_read_it_is_reported_when_the_watch_starts() {
        let events = changes_after_watch(Some(digest("old"))).await;
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["path"], "notes.txt");
        assert_eq!(events[0]["hash"], digest("new"));
    }

    #[tokio::test]
    async fn a_file_the_page_holds_current_is_not_reported() {
        assert_eq!(changes_after_watch(Some(digest("new"))).await.len(), 0);
    }

    #[tokio::test]
    async fn a_path_without_a_page_hash_is_baselined_at_what_the_file_is() {
        assert_eq!(changes_after_watch(None).await.len(), 0);
    }
}
