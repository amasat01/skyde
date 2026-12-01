//! What the files part keeps: the start-up deck, the open workspace and its mirror, the watches
//! and the download links, and the open folder they read.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::json;
use skyde_core::error::{Error, Result};
use skyde_core::protocol::Root;
use skyde_core::protocol::events::FileSaved;
use skyde_core::shared::Opened;
use skyde_core::{Config, Host};

use crate::local::real_path;
use crate::mirror::Mirror;
use crate::moved::Moved;
use crate::routes::DownloadLink;
use crate::watch::Watches;
use crate::workspace::Workspace;

/// The files part's state, shared by its ops, routes and hooks.
pub struct Files {
    deck: Option<PathBuf>,
    /// The one-time download links handed out and not yet used.
    pub links: Mutex<HashMap<String, DownloadLink>>,
    /// The watched files of both roots.
    pub watches: Watches,
    /// The decks that were made into workspaces.
    pub moved: Moved,
    workspace: Mutex<Option<Arc<Workspace>>>,
    mirror: tokio::sync::Mutex<Option<Mirror>>,
    mirror_path: Mutex<Option<String>>,
}

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Files {
    /// The state for a host started with `config`.
    #[must_use]
    pub fn new(config: &Config) -> Arc<Self> {
        Arc::new(Self {
            deck: config.deck.clone(),
            links: Mutex::default(),
            watches: Watches::default(),
            moved: Moved::new(config.state_dir.join("moved.json")),
            workspace: Mutex::default(),
            mirror: tokio::sync::Mutex::default(),
            mirror_path: Mutex::default(),
        })
    }

    /// Open what the host was started with: a folder is a workspace, a file a plain deck whose
    /// folder is the file root. Run once, when the host is made.
    pub fn open_start_deck(&self, host: &Host) {
        let Some(deck) = &self.deck else { return };
        if deck.is_dir() {
            match Workspace::load(&deck.to_string_lossy()) {
                Ok(workspace) => self.set_workspace(host, Some(Arc::new(workspace))),
                // the host cannot start on a folder that is no workspace: say why, open nothing
                Err(error) => eprintln!("skyde-host: {error}"),
            }
        } else {
            self.open_plain(host, &real_path(deck));
        }
    }

    /// The open workspace, `None` for a plain deck or nothing.
    #[must_use]
    pub fn workspace(&self) -> Option<Arc<Workspace>> {
        locked(&self.workspace).clone()
    }

    /// Make `workspace` the open one (or none): its folder is the file root and its first open
    /// document the deck the page edits.
    pub fn set_workspace(&self, host: &Host, workspace: Option<Arc<Workspace>>) {
        let opened = workspace.as_ref().map_or_else(Opened::default, |w| Opened {
            root: Some(w.folder.clone()),
            workspace: true,
            document: w.open().first().map(|first| w.path(first)),
        });
        *locked(&self.workspace) = workspace;
        *locked(&host.opened) = opened;
    }

    /// Start without a workspace: `document`'s folder is the file root, `document` the one open.
    pub fn open_plain(&self, host: &Host, document: &Path) {
        self.open_plain_folder(host, document.parent(), Some(document.to_owned()));
    }

    /// Start without a workspace on `folder` as the file root, with `document` (inside it) the
    /// one open, or none.
    pub fn open_plain_folder(&self, host: &Host, folder: Option<&Path>, document: Option<PathBuf>) {
        *locked(&self.workspace) = None;
        *locked(&host.opened) = Opened {
            root: folder.map(Path::to_path_buf),
            workspace: false,
            document,
        };
    }

    /// The open documents, relative to the file root: the workspace's `open`, or the plain deck.
    #[must_use]
    pub fn open_documents(&self, host: &Host) -> Vec<String> {
        if let Some(workspace) = self.workspace() {
            return workspace.open();
        }
        let opened = opened(host);
        let relative = opened
            .root
            .zip(opened.document)
            .and_then(|(root, document)| {
                document
                    .strip_prefix(root)
                    .ok()
                    .map(|r| r.to_string_lossy().into_owned())
            });
        relative.into_iter().collect()
    }

    /// Hold the workspace lock while `work` changes its files or its repository; when the work
    /// succeeds the mirror is brought up to date under the same lock. Without a workspace the
    /// work simply runs.
    ///
    /// # Errors
    /// The work's own error.
    pub async fn saving<T>(&self, host: &Host, work: impl Future<Output = Result<T>>) -> Result<T> {
        let Some(workspace) = self.workspace() else {
            return work.await;
        };
        let _held = workspace.lock.lock().await;
        let done = work.await?;
        self.mirror_push(host).await;
        Ok(done)
    }

    /// Write `data` to the workspace-root file `path` atomically, unless the file changed since
    /// `base` (`None`: it must not exist); announce `file_saved` and return the new hash. In a
    /// workspace the write takes the workspace lock and the mirror follows; an active watch of
    /// the file does not report this save as a change.
    ///
    /// # Errors
    /// No folder is open, the path leaves it, or the file changed.
    pub async fn save_workspace_file(
        &self,
        host: &Host,
        path: &str,
        data: Vec<u8>,
        base: Option<String>,
        caller: &str,
    ) -> Result<String> {
        let folder = root_folder(host)?;
        let name = path.to_owned();
        let write = async {
            // held until the hash is recorded, so no check sees the new bytes first
            let mut held = self.watches.hold(Root::Workspace).await;
            let hash = replace_reporting(host, folder, name, data, base, caller).await?;
            if let Some(state) = held.as_mut() {
                state.saved(path, &hash);
            }
            Ok(hash)
        };
        let hash = self.saving(host, write).await?;
        host.send(&FileSaved {
            root: Root::Workspace,
            path: path.to_owned(),
            hash: hash.clone(),
        });
        Ok(hash)
    }

    /// Send the files changed on this Mac to the mirror (the workspace lock is held). A failure
    /// is reported as an `error` event and the save stands; the next push retries.
    pub async fn mirror_push(&self, host: &Host) {
        let mut mirror = self.mirror.lock().await;
        let Some(mirror) = mirror.as_mut() else {
            return;
        };
        if let Err(error) = mirror.push(host).await {
            host.emit(&json!({"ev": "error", "msg": format!("workspace mirror: {error}"), "op": "mirror"}));
        }
    }

    /// Keep `mirror` as the open workspace's mirror on the connected host (`None`: no mirror).
    pub async fn set_mirror(&self, mirror: Option<Mirror>) {
        *locked(&self.mirror_path) = mirror.as_ref().map(|m| m.path.clone());
        *self.mirror.lock().await = mirror;
    }

    /// The mirror's folder on the connected host, when there is one.
    #[must_use]
    pub fn mirror_path(&self) -> Option<String> {
        locked(&self.mirror_path).clone()
    }
}

/// A root's name as the page reads it.
#[must_use]
pub fn root_name(root: Root) -> &'static str {
    match root {
        Root::Target => "target",
        Root::Workspace => "workspace",
    }
}

/// Make `document` (inside the file root) the plain deck the page edits; the root stays.
pub fn set_document(host: &Host, document: &Path) {
    locked(&host.opened).document = Some(document.to_owned());
}

/// What is open on this Mac now.
#[must_use]
pub fn opened(host: &Host) -> Opened {
    locked(&host.opened).clone()
}

/// The real folder the workspace root reads.
///
/// # Errors
/// No folder is open.
pub fn root_folder(host: &Host) -> Result<PathBuf> {
    opened(host)
        .root
        .map(|root| real_path(&root))
        .ok_or_else(|| Error::refused("no folder is open: the workspace root needs one"))
}

/// Write a workspace file through `local::replace` off the async threads; a version that could
/// not be kept is told to every page as an `error` event, and the save stands. Returns the hash.
///
/// # Errors
/// As `local::replace`.
pub async fn replace_reporting(
    host: &Host,
    folder: std::path::PathBuf,
    name: String,
    data: Vec<u8>,
    base: Option<String>,
    caller: &str,
) -> Result<String> {
    let (shown, caller) = (name.clone(), caller.to_owned());
    let done = tokio::task::spawn_blocking(move || {
        crate::local::replace(&folder, &name, &data, base.as_deref(), &caller)
    })
    .await
    .map_err(|e| Error::refused(e.to_string()))??;
    if let Some(why) = done.version_error {
        host.emit(&json!({
            "ev": "error",
            "msg": format!("{shown}: saved, but its version or journal entry could not be kept: {why}"),
            "op": "versions",
        }));
    }
    Ok(done.hash)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use std::time::Duration;

    use super::*;
    use crate::layout::create_workspace;
    use crate::testing::host;

    #[tokio::test]
    async fn a_save_waits_while_a_git_operation_holds_the_workspace_lock() {
        let dir = tempfile::tempdir().unwrap();
        let host = host(&dir.path().join("state"));
        let workspace = create_workspace(dir.path().join("talk").to_str().unwrap())
            .await
            .unwrap();
        let notes = workspace.path("notes.txt");
        let files = Files::new(&host.config);
        files.set_workspace(&host, Some(Arc::new(workspace)));

        // a version or restore is one `saving` call; this one stays inside it until released
        let (release, released) = tokio::sync::oneshot::channel::<()>();
        let (entered_tx, entered) = tokio::sync::oneshot::channel::<()>();
        let git = tokio::spawn({
            let (files, host) = (Arc::clone(&files), Arc::clone(&host));
            async move {
                files
                    .saving(&host, async {
                        entered_tx.send(()).unwrap();
                        released.await.unwrap();
                        Ok(())
                    })
                    .await
            }
        });
        entered.await.unwrap();

        let save = tokio::spawn({
            let (files, host) = (Arc::clone(&files), Arc::clone(&host));
            async move {
                files
                    .save_workspace_file(&host, "notes.txt", b"new".to_vec(), None, "test")
                    .await
            }
        });
        // a save that is not held writes within milliseconds; this is how long "held" is watched
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!save.is_finished());
        assert!(!notes.exists());

        release.send(()).unwrap();
        git.await.unwrap().unwrap();
        save.await.unwrap().unwrap();
        assert_eq!(std::fs::read_to_string(&notes).unwrap(), "new");
    }
}
