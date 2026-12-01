//! The presentation workspace: a folder on this Mac that is also a git repository.
//!
//! It holds the deck, its helper scripts and assets, and the sidecars in `.skyde/` (comments are
//! committed, cell outputs are git-ignored). A version is a commit; the app never pushes and
//! never resets. One lock per workspace serialises saves and git operations; the caller of a
//! method documented "lock held" took it (see `Files::saving`).

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Value, json};
use skyde_core::error::{Error, Result};
use skyde_core::legacy::{Adoption, adopt};

use crate::gitrun;
use crate::local::{real_path, write_atomic};

/// The manifest format this app reads and writes.
pub const FORMAT: u64 = 1;
/// The manifest, relative to the workspace folder.
pub const MANIFEST: &str = ".skyde/workspace.json";
/// The comments sidecar (committed).
pub const COMMENTS: &str = ".skyde/comments.json";
/// The cell-outputs sidecar (git-ignored).
pub const OUTPUTS: &str = ".skyde/outputs.json";
/// The sidecar folder of a workspace made by an earlier release; opening the workspace renames it.
const LEGACY_FOLDER: &str = ".mv";
/// The sidecar folder's current name, as a prefix of the `.gitignore` lines that name its files.
const FOLDER: &str = ".skyde";
/// The kernel's working folder: the target's or the workspace's.
pub const KERNEL_CWDS: [&str; 2] = ["target", "workspace"];

/// `path` with a leading `~` expanded to this Mac's home folder.
#[must_use]
pub fn expand_user(path: &str) -> PathBuf {
    match (path.strip_prefix('~'), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with('/') => {
            PathBuf::from(home).join(rest.trim_start_matches('/'))
        }
        _ => PathBuf::from(path),
    }
}

/// True when `folder` is a workspace folder: it holds a manifest, or a manifest under the name an
/// earlier release used that [`Workspace::load`] would adopt.
#[must_use]
pub fn is_workspace_folder(folder: &Path) -> bool {
    folder.join(MANIFEST).is_file()
        || (!folder.join(FOLDER).exists()
            && folder.join(LEGACY_FOLDER).join("workspace.json").is_file())
}

/// Rename the sidecar folder of an earlier release in `folder` to its current name, and the
/// `.gitignore` lines that name its files, so that git keeps ignoring what it ignored. When both
/// folders exist nothing changes and the old folder is returned for the user to be told of.
fn adopt_legacy_folder(folder: &Path) -> std::io::Result<Option<PathBuf>> {
    let old = folder.join(LEGACY_FOLDER);
    match adopt(&old, &folder.join(FOLDER))? {
        Adoption::Absent => Ok(None),
        Adoption::Kept => Ok(Some(old)),
        Adoption::Moved => {
            let ignore = folder.join(".gitignore");
            let Ok(text) = std::fs::read_to_string(&ignore) else {
                return Ok(None);
            };
            let old_prefix = format!("{LEGACY_FOLDER}/");
            if text.lines().any(|line| line.starts_with(&old_prefix)) {
                let renamed: String = text
                    .lines()
                    .map(|line| match line.strip_prefix(&old_prefix) {
                        Some(rest) => format!("{FOLDER}/{rest}\n"),
                        None => format!("{line}\n"),
                    })
                    .collect();
                write_atomic(&ignore, renamed.as_bytes())?;
            }
            Ok(None)
        }
    }
}

/// An open workspace: its manifest, its lock and its versions.
pub struct Workspace {
    /// The real path of the workspace folder.
    pub folder: PathBuf,
    /// The sidecar folder of an earlier release that was left beside the current one (both
    /// existed when the workspace opened); the page tells the user.
    pub left_old_folder: Option<PathBuf>,
    manifest: Mutex<Value>,
    /// Held while files of the workspace are written or git changes them.
    pub lock: tokio::sync::Mutex<()>,
}

impl Workspace {
    /// Open the workspace at `folder`. A workspace has a readable `.skyde/workspace.json` of this
    /// format, its own `.git` (without it git would act on a repository that merely contains
    /// the folder) and every document its manifest lists in `open` (it may list none). A
    /// manifest from before `open` existed names one file as `deck`; it is read as `open: [deck]`.
    ///
    /// # Errors
    /// The folder is not a complete workspace; the message names the folder and the cause.
    pub fn load(folder: &str) -> Result<Self> {
        let real = real_path(&expand_user(folder));
        let left_old_folder = adopt_legacy_folder(&real).map_err(|e| {
            Error::refused(format!(
                "{folder}: cannot rename {LEGACY_FOLDER} to {FOLDER}: {e}"
            ))
        })?;
        let not_a_workspace = |cause: String| {
            Error::refused(format!(
                "{folder} is not a workspace (.skyde/workspace.json: {cause})"
            ))
        };
        let text = std::fs::read_to_string(real.join(MANIFEST))
            .map_err(|e| not_a_workspace(e.to_string()))?;
        let mut manifest: Value =
            serde_json::from_str(&text).map_err(|e| not_a_workspace(e.to_string()))?;
        if manifest["format"] != json!(FORMAT) {
            return Err(Error::refused(format!(
                "{folder}: unknown workspace format {}",
                manifest["format"]
            )));
        }
        if !real.join(".git").is_dir() {
            return Err(Error::refused(format!(
                "{folder} has no git repository (.git): versions need one"
            )));
        }
        if manifest.get("open").is_none() {
            let legacy = manifest
                .get("deck")
                .cloned()
                .map_or_else(Vec::new, |d| vec![d]);
            manifest["open"] = Value::Array(legacy);
        }
        let workspace = Self {
            folder: real,
            left_old_folder,
            manifest: Mutex::new(manifest),
            lock: tokio::sync::Mutex::new(()),
        };
        for path in workspace.open() {
            if !workspace.folder.join(&path).is_file() {
                return Err(Error::refused(format!(
                    "{folder}: the open document {path} is missing"
                )));
            }
        }
        Ok(workspace)
    }

    fn read<T>(&self, get: impl FnOnce(&Value) -> T) -> T {
        get(&self
            .manifest
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// The open documents, relative to the folder, the first being the one the page edits.
    #[must_use]
    pub fn open(&self) -> Vec<String> {
        self.read(|m| {
            m["open"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
    }

    /// The workspace's id (a UUID): it names the mirror on a remote host.
    #[must_use]
    pub fn id(&self) -> String {
        self.read(|m| m["id"].as_str().unwrap_or_default().to_owned())
    }

    /// Where the kernel works: `target` (default) or `workspace`.
    #[must_use]
    pub fn kernel_cwd(&self) -> String {
        self.read(|m| {
            m["kernel"]["cwd"]
                .as_str()
                .unwrap_or(KERNEL_CWDS[0])
                .to_owned()
        })
    }

    /// The target folder last used with `host` (`local` for this Mac), if any.
    #[must_use]
    pub fn target_folder(&self, host: &str) -> Option<String> {
        self.read(|m| {
            let target = &m["target"];
            (target["host"] == host).then(|| target["path"].as_str().map(str::to_owned))?
        })
    }

    /// The part of the manifest the page sees.
    #[must_use]
    pub fn public(&self) -> Value {
        json!({"id": self.id(), "kernel_cwd": self.kernel_cwd()})
    }

    /// Apply `change` to the manifest and save `.skyde/workspace.json` (lock held).
    ///
    /// # Errors
    /// The file cannot be written.
    pub fn change_manifest(&self, change: impl FnOnce(&mut Value)) -> Result<()> {
        let mut manifest = self
            .manifest
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        change(&mut manifest);
        let text = serde_json::to_string_pretty(&*manifest).map_err(Error::from)? + "\n";
        write_atomic(&self.folder.join(MANIFEST), text.as_bytes())?;
        Ok(())
    }

    /// Absolute path of a file of the workspace.
    #[must_use]
    pub fn path(&self, relative: &str) -> PathBuf {
        self.folder.join(relative)
    }

    /// git in this workspace, as text.
    async fn git(&self, args: &[&str]) -> Result<String> {
        let out = gitrun::ok(&self.folder, args, None).await?;
        Ok(String::from_utf8_lossy(&out).into_owned())
    }

    /// True when the working tree differs from the last version (ignored files do not count).
    ///
    /// # Errors
    /// git failed.
    pub async fn dirty(&self) -> Result<bool> {
        Ok(!self
            .git(&["status", "--porcelain"])
            .await?
            .trim()
            .is_empty())
    }

    /// Commit everything as one version; its id, or `None` when nothing changed (lock held).
    ///
    /// # Errors
    /// git failed.
    pub async fn commit_if_dirty(&self, message: &str) -> Result<Option<String>> {
        if !self.dirty().await? {
            return Ok(None);
        }
        self.git(&["add", "-A"]).await?;
        self.git(&["commit", "-m", message]).await?;
        Ok(Some(
            self.git(&["rev-parse", "HEAD"]).await?.trim().to_owned(),
        ))
    }

    /// Save the tree as a version named `message` (takes the lock); its id, or `None` when
    /// nothing changed.
    ///
    /// # Errors
    /// git failed.
    pub async fn save_version(&self, message: &str) -> Result<Option<String>> {
        let _held = self.lock.lock().await;
        self.commit_if_dirty(message).await
    }

    /// The versions as `{id, ts (ms), name}`, in `git log --topo-order`.
    ///
    /// # Errors
    /// git failed.
    pub async fn versions(&self) -> Result<Vec<Value>> {
        let rows = self
            .git(&["log", "--topo-order", "--format=%H%x1f%ct%x1f%s"])
            .await?;
        Ok(rows
            .lines()
            .filter_map(|row| {
                let mut parts = row.splitn(3, '\x1f');
                let (id, seconds, name) = (parts.next()?, parts.next()?, parts.next()?);
                Some(json!({"id": id, "ts": seconds.parse::<i64>().ok()? * 1000, "name": name}))
            })
            .collect())
    }

    /// `commit` when it names a version of this workspace.
    async fn known_version<'a>(&self, commit: &'a str) -> Result<&'a str> {
        let is_id = commit.len() == 40
            && commit
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if !is_id {
            return Err(Error::refused("a version is named by its 40-hex commit id"));
        }
        let probe = format!("{commit}^{{commit}}");
        if gitrun::ok(&self.folder, &["cat-file", "-e", &probe], None)
            .await
            .is_err()
        {
            return Err(Error::refused(format!("no such version: {}", &commit[..8])));
        }
        Ok(commit)
    }

    /// The text of the first open document as it was in version `commit`.
    ///
    /// # Errors
    /// `commit` is no version, there is no open document, or git failed.
    pub async fn read_version(&self, commit: &str) -> Result<String> {
        self.known_version(commit).await?;
        let Some(document) = self.open().into_iter().next() else {
            return Err(Error::refused(
                "the workspace has no open document to read a version of",
            ));
        };
        self.git(&["show", &format!("{commit}:{document}")]).await
    }

    /// Make the tree equal to version `commit` as a NEW version (lock held); its id, or `None`
    /// when equal. A dirty tree is first saved as an automatic version, so nothing is lost. The
    /// difference to `commit` is applied as a patch (a file added since is removed, one deleted
    /// comes back); history is never rewound.
    ///
    /// # Errors
    /// `commit` is no version, or git failed.
    pub async fn restore(&self, commit: &str) -> Result<Option<String>> {
        self.known_version(commit).await?;
        let short = &commit[..8];
        self.commit_if_dirty(&format!("Automatic version before restoring {short}"))
            .await?;
        let patch = gitrun::ok(
            &self.folder,
            &["diff", "--binary", "--full-index", "HEAD", commit],
            None,
        )
        .await?;
        if patch.is_empty() {
            return Ok(None);
        }
        gitrun::ok(
            &self.folder,
            &["apply", "--index", "--binary", "-"],
            Some(&patch),
        )
        .await?;
        let name = self.git(&["log", "-1", "--format=%s", commit]).await?;
        self.commit_if_dirty(&format!("Restore {short}: {}", name.trim()))
            .await
    }
}

/// True when `path` (resolved) is the folder `base` or lies inside it.
#[must_use]
pub fn is_inside(base: &Path, path: &Path) -> bool {
    real_path(path).starts_with(real_path(base))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use super::*;
    use crate::layout::create_workspace;

    #[tokio::test]
    async fn a_restore_adds_a_version_and_never_rewinds() {
        let dir = tempfile::tempdir().unwrap();
        let ws = create_workspace(dir.path().join("talk").to_str().unwrap())
            .await
            .unwrap();
        let first = ws.versions().await.unwrap()[0]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        std::fs::write(ws.path("talk.md"), "# two\n").unwrap();
        ws.save_version("two").await.unwrap();
        std::fs::write(ws.path("talk.md"), "# unsaved\n").unwrap();
        let restored = {
            let _held = ws.lock.lock().await;
            ws.restore(&first).await.unwrap()
        };
        assert!(restored.is_some());
        assert_eq!(
            std::fs::read_to_string(ws.path("talk.md")).unwrap(),
            "# talk\n"
        );
        let names: Vec<_> = ws
            .versions()
            .await
            .unwrap()
            .iter()
            .map(|v| v["name"].as_str().unwrap().to_owned())
            .collect();
        let short = &first[..8];
        assert_eq!(
            names,
            [
                format!("Restore {short}: Create the workspace"),
                format!("Automatic version before restoring {short}"),
                "two".to_owned(),
                "Create the workspace".to_owned()
            ]
        );
        assert_eq!(
            ws.read_version("main").await.unwrap_err().to_string(),
            "a version is named by its 40-hex commit id"
        );
    }

    #[tokio::test]
    async fn a_folder_that_is_no_complete_workspace_is_refused_by_name() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("talk");
        let ws = create_workspace(folder.to_str().unwrap()).await.unwrap();
        std::fs::remove_file(ws.path("talk.md")).unwrap();
        let error = Workspace::load(folder.to_str().unwrap())
            .err()
            .unwrap()
            .to_string();
        assert!(
            error.ends_with("the open document talk.md is missing"),
            "{error}"
        );
        let error = Workspace::load(dir.path().to_str().unwrap())
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains("is not a workspace"), "{error}");
    }

    #[tokio::test]
    async fn a_manifest_that_names_a_deck_is_read_as_one_open_document() {
        let dir = tempfile::tempdir().unwrap();
        let ws = create_workspace(dir.path().join("talk").to_str().unwrap())
            .await
            .unwrap();
        ws.change_manifest(|m| {
            let open = m.as_object_mut().unwrap().remove("open").unwrap();
            m["deck"] = open[0].clone();
        })
        .unwrap();
        let again = Workspace::load(ws.folder.to_str().unwrap()).unwrap();
        assert_eq!(again.open(), ["talk.md"]);
    }

    /// Turn the workspace at `folder` back into what an earlier release wrote.
    fn make_it_old(folder: &Path) {
        std::fs::rename(folder.join(FOLDER), folder.join(LEGACY_FOLDER)).unwrap();
        let ignore = folder.join(".gitignore");
        let text = std::fs::read_to_string(&ignore).unwrap();
        std::fs::write(&ignore, text.replace(".skyde/", ".mv/")).unwrap();
    }

    #[tokio::test]
    async fn a_workspace_of_an_earlier_release_gets_its_folder_and_ignore_lines_renamed() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("talk");
        create_workspace(folder.to_str().unwrap()).await.unwrap();
        make_it_old(&folder);
        assert!(is_workspace_folder(&folder));
        let ws = Workspace::load(folder.to_str().unwrap()).unwrap();
        assert!(ws.left_old_folder.is_none());
        assert!(folder.join(".skyde/workspace.json").is_file());
        assert!(!folder.join(".mv").exists());
        let ignore = std::fs::read_to_string(folder.join(".gitignore")).unwrap();
        assert_eq!(ignore, ".skyde/outputs.json\n.skyde/renders/\n.versions/\n");
    }

    #[tokio::test]
    async fn a_workspace_with_both_folders_keeps_the_new_one_and_names_the_old() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("talk");
        create_workspace(folder.to_str().unwrap()).await.unwrap();
        std::fs::create_dir(folder.join(".mv")).unwrap();
        std::fs::write(folder.join(".mv/comments.json"), "old").unwrap();
        let ws = Workspace::load(folder.to_str().unwrap()).unwrap();
        assert_eq!(ws.left_old_folder, Some(ws.folder.join(".mv")));
        assert_eq!(
            std::fs::read_to_string(folder.join(".mv/comments.json")).unwrap(),
            "old"
        );
        assert!(folder.join(".skyde/workspace.json").is_file());
    }
}
