//! The one-way mirror of a workspace on a remote kernel's host.
//!
//! This Mac sends; the host never sends back. The mirror lives at
//! `<home>/.skyde/mirrors/<id>` (the workspace id, so two workspaces never share one). A
//! file the kernel writes there that the workspace does not have is left alone. The caller holds
//! the workspace lock around `sync` and `push`.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use skyde_core::Host;
use skyde_core::error::{Error, Result};
use skyde_core::protocol::events::Mirror as MirrorEvent;
use skyde_core::protocol::{Target, TargetKind};
use skyde_core::shared::Connection;
use skyde_core::transport::{RUN_TIMEOUT, Transport};

use crate::local::SeenCache;
use crate::scratch::Scratch;
use crate::workspace::Workspace;
use skyde_core::shell::quote;

/// The mirrors' folder, relative to the host's home.
const MIRRORS: &str = ".skyde/mirrors";
/// Not mirrored: git's own data, and the slide renders that are rebuilt.
const SKIPPED_DIRS: [&str; 2] = [".git", ".skyde/renders"];
/// Not mirrored: the cell outputs, a cache.
const SKIPPED_FILES: [&str; 1] = [".skyde/outputs.json"];

/// Run on the host with its python: `argv[1]` is the mirror folder; stdin is a JSON object
/// {relative path: hash} (on stdin, not argv: a long list would pass the host's argument size
/// limit). A listed file is deleted when its hash is still the listed one (nobody edited it
/// there). Prints {relative path: sha256} of every regular file left under the folder.
const HOST_SCRIPT: &str = r#"import hashlib, json, os, sys
root = sys.argv[1]


def digest(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        while chunk := f.read(1 << 20):
            h.update(chunk)
    return h.hexdigest()


for rel, expected in json.load(sys.stdin).items():
    path = os.path.join(root, rel)
    if os.path.isfile(path) and not os.path.islink(path) and digest(path) == expected:
        os.remove(path)
found = {}
for folder, _, names in os.walk(root):
    for name in names:
        path = os.path.join(folder, name)
        if os.path.isfile(path) and not os.path.islink(path):
            found[os.path.relpath(path, root)] = digest(path)
print(json.dumps(found))"#;

type Hashes = HashMap<String, String>;

/// What the host's copy of one workspace holds, and how to bring it up to date.
pub struct Mirror {
    workspace: Arc<Workspace>,
    transport: Arc<dyn Transport>,
    python: String,
    /// The mirror's folder on the host.
    pub path: String,
    record: String,
    sent: Hashes,
    seen: SeenCache,
}

/// The hash of every mirrored file under `folder` (relative `/` paths), re-hashing only files
/// whose stamp changed since `seen`.
fn scan_folder(folder: &Path, seen: &mut SeenCache) -> std::io::Result<Hashes> {
    let mut found = Hashes::new();
    let mut pending = vec![String::new()];
    while let Some(relative) = pending.pop() {
        for entry in std::fs::read_dir(folder.join(&relative))? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            // versions are kept on this Mac only
            let versions = name == ".versions";
            let path = if relative.is_empty() {
                name
            } else {
                format!("{relative}/{name}")
            };
            let kind = entry.file_type()?;
            if kind.is_dir() && !versions && !SKIPPED_DIRS.contains(&path.as_str()) {
                pending.push(path);
            } else if kind.is_file() && !SKIPPED_FILES.contains(&path.as_str()) {
                let hash = crate::local::stamped_hash(&entry.path(), &path, seen)?;
                found.insert(path, hash);
            }
        }
    }
    Ok(found)
}

impl Mirror {
    /// Mirror `workspace` over `transport` into the host's `home` (absolute); `python` is the
    /// host's python, quoted for its shell.
    #[must_use]
    pub fn new(
        workspace: Arc<Workspace>,
        transport: Arc<dyn Transport>,
        home: &str,
        python: String,
    ) -> Self {
        let path = format!("{home}/{MIRRORS}/{}", workspace.id());
        Self {
            workspace,
            transport,
            python,
            record: format!("{path}.sent.json"),
            path,
            sent: Hashes::new(),
            seen: SeenCache::new(),
        }
    }

    async fn scan(&mut self) -> Result<Hashes> {
        let (folder, mut seen) = (
            self.workspace.folder.clone(),
            std::mem::take(&mut self.seen),
        );
        let (found, seen) = tokio::task::spawn_blocking(move || {
            let found = scan_folder(&folder, &mut seen);
            (found, seen)
        })
        .await
        .map_err(|e| Error::refused(e.to_string()))?;
        self.seen = seen;
        Ok(found?)
    }

    async fn send(&self, relative: &str) -> Result<()> {
        let local = self.workspace.path(relative);
        self.transport
            .send(&local, &format!("{}/{relative}", self.path), None)
            .await
    }

    /// Keep what was sent on the host: a later connect tells a host edit from a Mac edit.
    async fn save_record(&self, host: &Host) -> Result<()> {
        let scratch = Scratch::new(&host.config)?;
        scratch.create()?;
        let file = scratch.0.join("sent.json");
        std::fs::write(&file, serde_json::to_vec(&self.sent)?)?;
        self.transport.send(&file, &self.record, None).await
    }

    /// The hash of every file of the host's mirror, after deleting each file of
    /// `unchanged_since_sent` ({path: hash this Mac sent}) the host still holds with that hash;
    /// one edited on the host stays.
    async fn host_files(&self, unchanged_since_sent: &Hashes) -> Result<Hashes> {
        let command = format!(
            "{} -c {} {}",
            self.python,
            quote(HOST_SCRIPT),
            quote(&self.path)
        );
        let stdin = serde_json::to_string(unchanged_since_sent)?;
        let out = self
            .transport
            .run(&command, Some(&stdin), RUN_TIMEOUT)
            .await?;
        if out.status != 0 {
            return Err(Error::refused(format!(
                "workspace mirror on the host failed: {}",
                out.stderr.trim()
            )));
        }
        Ok(serde_json::from_str(&out.stdout)?)
    }

    /// Bring the whole mirror up to date (on connect); the files it replaced. A file is sent when
    /// the host's copy differs from the Mac's. It is REPLACED, and reported, when the host's copy
    /// also differs from what this Mac sent last: someone edited it there. A file this Mac sent
    /// and no longer has is deleted on the host unless it was edited there.
    ///
    /// # Errors
    /// The host cannot run its script or receive a file.
    pub async fn sync(&mut self, host: &Host) -> Result<Vec<String>> {
        let local = self.scan().await?;
        let record = self
            .transport
            .run(&format!("cat {}", quote(&self.record)), None, RUN_TIMEOUT)
            .await?;
        // a damaged record: everything is compared with the host and resent
        let recorded: Hashes = if record.status == 0 {
            serde_json::from_str(&record.stdout).unwrap_or_default()
        } else {
            Hashes::new()
        };
        let gone: Hashes = recorded
            .iter()
            .filter(|(rel, _)| !local.contains_key(*rel))
            .map(|(r, h)| (r.clone(), h.clone()))
            .collect();
        let on_host = self.host_files(&gone).await?;
        let mut replaced = Vec::new();
        for (rel, digest) in &local {
            if on_host.get(rel) == Some(digest) {
                continue;
            }
            if on_host
                .get(rel)
                .zip(recorded.get(rel))
                .is_some_and(|(there, sent)| there != sent)
            {
                replaced.push(rel.clone());
            }
            self.send(rel).await?;
        }
        self.sent = local;
        self.save_record(host).await?;
        replaced.sort();
        Ok(replaced)
    }

    /// Bring the mirror up to date with the Mac's changes since the last send (after a save):
    /// changed files are sent; a file this Mac sent and no longer has is deleted on the host
    /// unless it was edited there.
    ///
    /// # Errors
    /// The host cannot run its script or receive a file.
    pub async fn push(&mut self, host: &Host) -> Result<()> {
        let local = self.scan().await?;
        let changed: Vec<&String> = local
            .iter()
            .filter(|(rel, d)| self.sent.get(*rel) != Some(*d))
            .map(|(rel, _)| rel)
            .collect();
        let gone: Hashes = self
            .sent
            .iter()
            .filter(|(rel, _)| !local.contains_key(*rel))
            .map(|(r, h)| (r.clone(), h.clone()))
            .collect();
        for rel in &changed {
            self.send(rel).await?;
            self.sent.insert((*rel).clone(), local[*rel].clone());
        }
        let anything = !changed.is_empty() || !gone.is_empty();
        if !gone.is_empty() {
            self.host_files(&gone).await?;
            self.sent = local;
        }
        if anything {
            self.save_record(host).await?;
        }
        Ok(())
    }
}

/// The mirror of `workspace` on the host `connection` reaches, brought up to date; `None` for a
/// local connection (the kernel imports straight from the workspace). Files the host's copy had
/// lost to an edit there are reported to the pages in a `mirror` event.
///
/// # Errors
/// The host's home cannot be resolved or the mirror cannot come up.
pub async fn bring_up(
    host: &Host,
    workspace: &Arc<Workspace>,
    connection: &Connection,
) -> Result<Option<Mirror>> {
    if connection.target.kind == TargetKind::Local {
        return Ok(None);
    }
    let transport = Arc::clone(&connection.transport);
    let home = transport.run("cd && pwd -P", None, RUN_TIMEOUT).await?;
    if home.status != 0 {
        return Err(Error::refused(format!(
            "cannot resolve the host's home folder: {}",
            home.stderr.trim()
        )));
    }
    let python = host_python(transport.as_ref(), &connection.target).await?;
    let mut mirror = Mirror::new(Arc::clone(workspace), transport, home.stdout.trim(), python);
    let replaced = {
        let _held = workspace.lock.lock().await;
        mirror.sync(host).await?
    };
    if !replaced.is_empty() {
        host.send(&MirrorEvent { replaced });
    }
    Ok(Some(mirror))
}

/// The target's python as the host's shell takes it: a leading `~` is the host's own home.
async fn host_python(transport: &dyn Transport, target: &Target) -> Result<String> {
    let python = target
        .python
        .clone()
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| "python3".into());
    let Some(rest) = python.strip_prefix('~') else {
        return Ok(quote(&python));
    };
    let home = transport
        .run("printf %s \"$HOME\"", None, RUN_TIMEOUT)
        .await?;
    Ok(quote(&format!("{}{rest}", home.stdout)))
}

/// Used by the tests of the mirror's scan.
#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use super::*;
    use crate::local::file_hash;

    #[test]
    fn the_scan_skips_git_renders_and_outputs_and_hashes_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in [
            ("talk.md", "x"),
            ("scripts/a.py", "y"),
            (".git/config", "z"),
            (".skyde/renders/1.png", "p"),
            (".skyde/outputs.json", "o"),
            (".skyde/comments.json", "c"),
        ] {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let mut seen = SeenCache::new();
        let found = scan_folder(dir.path(), &mut seen).unwrap();
        let mut names: Vec<_> = found.keys().cloned().collect();
        names.sort();
        assert_eq!(names, [".skyde/comments.json", "scripts/a.py", "talk.md"]);
        assert_eq!(
            found["talk.md"],
            file_hash(&dir.path().join("talk.md")).unwrap()
        );
    }
}
