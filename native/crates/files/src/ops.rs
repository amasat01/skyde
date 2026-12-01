//! The page's file ops: each answers on the workspace root (this Mac's open folder) or the
//! target root (the host the op's target names), as the op's `root` says.

use std::path::Path;
use std::sync::Arc;

use skyde_core::error::{Error, Result};
use skyde_core::protocol::events::{
    FileSaved, Formatted, GitDiff, GitStatus as GitStatusEvent, Lint, LintTool, Search, Version,
    Versions,
};
use skyde_core::protocol::ops::{
    FormatFile, GitCommit, GitDiff as GitDiffOp, GitDiscard, GitStatus, LintFile, ListDir,
    ListVersions, ReadFile, ReadVersion, SearchFiles, WatchFiles, WriteFile,
};
use skyde_core::protocol::{Root, Target, TargetKind};
use skyde_core::{Host, OpCall};

use crate::git::{self, Repo};
use crate::remote::{self, cwd_of, on_host};
use crate::state::{self, Files};
use crate::{local, pytools, versions};
use skyde_core::shared::Link;

/// The target of an op on the target root: the page's, with the workspace's remembered target
/// folder (else the open folder) as the working folder of a local target that names none.
fn target_of(files: &Files, host: &Host, target: Option<Target>) -> Result<Target> {
    let mut target = target.ok_or_else(|| Error::refused("the target root needs a `target`"))?;
    let has_cwd = target.cwd.as_ref().is_some_and(|c| !c.is_empty());
    if target.kind == TargetKind::Local && !has_cwd {
        // a workspace remembers the folder last used on this Mac; else the open folder
        let remembered = files.workspace().and_then(|w| w.target_folder("local"));
        let root = state::opened(host)
            .root
            .map(|r| r.to_string_lossy().into_owned());
        target.cwd = remembered.or(root).or(target.cwd);
    }
    Ok(target)
}

/// Run blocking file work off the async threads.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| Error::refused(e.to_string()))?
}

fn non_empty(tag: Option<String>) -> Option<String> {
    tag.filter(|t| !t.is_empty())
}

/// `list_dir`: a local target without a path lists its working folder.
pub async fn list_dir(files: Arc<Files>, op: ListDir, call: OpCall) -> Result<()> {
    let host = &call.host;
    let mut dir = if op.root == Root::Workspace {
        let (folder, path) = (state::root_folder(host)?, op.path.unwrap_or_default());
        blocking(move || local::listing(&folder, &path)).await?
    } else {
        let target = target_of(&files, host, op.target)?;
        let path = op
            .path
            .filter(|p| !p.is_empty())
            .unwrap_or_else(|| cwd_of(&target));
        on_host!(host, &target, t => remote::list_dir(t, &target, &path))?
    };
    dir.tag = non_empty(op.tag);
    host.send(&dir);
    Ok(())
}

/// `read_file`: a text file with its hash.
pub async fn read_file(files: Arc<Files>, op: ReadFile, call: OpCall) -> Result<()> {
    let host = &call.host;
    let mut file = if op.root == Root::Workspace {
        let (folder, path) = (state::root_folder(host)?, op.path);
        blocking(move || local::read(&folder, &path)).await?
    } else {
        let target = target_of(&files, host, op.target)?;
        on_host!(host, &target, t => remote::read_file(t, &target, &op.path))?
    };
    file.tag = non_empty(op.tag);
    host.send(&file);
    Ok(())
}

/// `write_file`: atomically, unless the file changed since `base`; the save is not reported
/// back by an active watch of the file.
pub async fn write_file(files: Arc<Files>, op: WriteFile, call: OpCall) -> Result<()> {
    let host = &call.host;
    if op.root == Root::Workspace {
        // answers with `file_saved` itself, as a plugin's save does
        files
            .save_workspace_file(host, &op.path, op.text.into_bytes(), op.base, "write_file")
            .await?;
        return Ok(());
    }
    let target = target_of(&files, host, op.target)?;
    let base = op.base.as_deref();
    let hash =
        on_host!(host, &target, t => remote::write_file(t, &target, &op.path, &op.text, base))?;
    if let Some(mut state) = files.watches.hold(Root::Target).await {
        state.saved(&op.path, &hash);
    }
    host.send(&FileSaved {
        root: op.root,
        path: op.path,
        hash,
    });
    Ok(())
}

/// `list_versions`: the previous versions kept of a workspace file, newest first.
pub async fn list_versions(_files: Arc<Files>, op: ListVersions, call: OpCall) -> Result<()> {
    let folder = state::root_folder(&call.host)?;
    let path = op.path.clone();
    let found = blocking(move || {
        let full = local::inside(&folder, &path)?;
        Ok(versions::list(&full)?)
    })
    .await?;
    call.host.send(&Versions {
        path: op.path,
        versions: found,
    });
    Ok(())
}

/// `read_version`: the text of one previous version of a workspace file.
pub async fn read_version(_files: Arc<Files>, op: ReadVersion, call: OpCall) -> Result<()> {
    let folder = state::root_folder(&call.host)?;
    let (path, id) = (op.path.clone(), op.id.clone());
    let text = blocking(move || {
        let full = local::inside(&folder, &path)?;
        versions::read(&full, &id).map_err(|e| Error::refused(e.to_string()))
    })
    .await?;
    call.host.send(&Version {
        path: op.path,
        id: op.id,
        text,
    });
    Ok(())
}

/// `watch_files`: replace the watched set of a root.
pub async fn watch_files(files: Arc<Files>, op: WatchFiles, call: OpCall) -> Result<()> {
    let target = match op.root {
        Root::Target => Some(target_of(&files, &call.host, op.target)?),
        Root::Workspace => None,
    };
    files
        .watches
        .set(&call.host, op.root, target, op.paths, op.hashes)
        .await
}

/// `search_files`: plain-text matches of `q`, at most 200.
pub async fn search_files(files: Arc<Files>, op: SearchFiles, call: OpCall) -> Result<()> {
    let host = &call.host;
    if op.q.is_empty() {
        return Err(Error::refused("search: the query is empty"));
    }
    let case = op.case.unwrap_or(false);
    let (matches, truncated) = if op.root == Root::Workspace {
        let (folder, query) = (state::root_folder(host)?, op.q.clone());
        blocking(move || local::search(&folder, &query, case)).await?
    } else {
        let target = target_of(&files, host, op.target)?;
        on_host!(host, &target, t => remote::search(t, &target, &op.q, case))?
    };
    host.send(&Search {
        root: op.root,
        q: op.q,
        matches,
        truncated,
        tag: non_empty(op.tag),
    });
    Ok(())
}

/// The folder lint and format run in, on the transport of the root: the workspace folder (the
/// path must stay inside it), or the target's working folder.
fn tool_folder(
    files: &Files,
    host: &Host,
    root: Root,
    target: Option<Target>,
    path: &str,
) -> Result<(Target, String)> {
    if root == Root::Workspace {
        let folder = state::root_folder(host)?;
        local::inside(&folder, path)?;
        Ok((Target::default(), folder.to_string_lossy().into_owned()))
    } else {
        let target = target_of(files, host, target)?;
        let cwd = cwd_of(&target);
        Ok((target, cwd))
    }
}

/// `lint_file`: the findings of the page's text as the named file.
pub async fn lint_file(files: Arc<Files>, op: LintFile, call: OpCall) -> Result<()> {
    let host = &call.host;
    let (target, folder) = tool_folder(&files, host, op.root, op.target, &op.path)?;
    let linted = on_host!(host, &target, t => pytools::lint(t, &folder, &op.path, &op.text))?;
    host.send(&Lint {
        root: op.root,
        path: op.path,
        ruff: linted.tool == LintTool::Ruff,
        tool: linted.tool,
        diagnostics: linted.diagnostics,
        tag: non_empty(op.tag),
    });
    Ok(())
}

/// `format_file`: the page's text formatted by `ruff format`; nothing is written.
pub async fn format_file(files: Arc<Files>, op: FormatFile, call: OpCall) -> Result<()> {
    let host = &call.host;
    let (target, folder) = tool_folder(&files, host, op.root, op.target, &op.path)?;
    let text = on_host!(host, &target, t => pytools::format(t, &folder, &op.path, &op.text))?;
    host.send(&Formatted {
        root: op.root,
        path: op.path,
        text,
        tag: non_empty(op.tag),
    });
    Ok(())
}

/// The place a repository's git runs, held for one operation: this Mac's workspace folder, or
/// a link to the target's host with the folder there.
enum Scope {
    Mac(std::path::PathBuf),
    Host(Link, String),
}

impl Scope {
    /// The scope of `root`: the workspace's repository on this Mac, or the target folder's on
    /// the target's host.
    async fn open(files: &Files, host: &Host, root: Root, target: Option<Target>) -> Result<Self> {
        if root == Root::Workspace {
            if !state::opened(host).workspace {
                return Err(Error::refused(
                    "no workspace is open: the workspace root needs one",
                ));
            }
            return Ok(Self::Mac(state::root_folder(host)?));
        }
        let target = target_of(files, host, target)?;
        Ok(Self::Host(
            Link::open(host, &target).await?,
            cwd_of(&target),
        ))
    }

    fn repo(&self) -> Repo<'_> {
        match self {
            Self::Mac(folder) => Repo::Mac(folder),
            Self::Host(link, cwd) => Repo::Host(link.transport(), cwd),
        }
    }

    async fn release(self) {
        if let Self::Host(link, _) = self {
            link.release().await;
        }
    }
}

/// True when the target's repository is the workspace's: the same top folder on this Mac.
async fn is_workspace_repo(host: &Host, repo: &Repo<'_>, target: &Target) -> bool {
    let opened = state::opened(host);
    let (true, true, Some(folder)) = (
        opened.workspace,
        target.kind == TargetKind::Local,
        opened.root,
    ) else {
        return false;
    };
    let real = |top: Option<String>| top.map(|t| local::real_path(Path::new(&t)));
    let theirs = repo.toplevel().await.ok().flatten();
    let mine = Repo::Mac(&folder).toplevel().await.ok().flatten();
    matches!((real(theirs), real(mine)), (Some(a), Some(b)) if a == b)
}

/// Send the `git_status` event of the repository of `root`; for the target it says in `same_as`
/// when that repository is the workspace's, so the page lists it once.
async fn send_status(
    files: &Files,
    host: &Host,
    root: Root,
    target: Option<Target>,
    tag: Option<String>,
) -> Result<()> {
    let scope = Scope::open(files, host, root, target.clone()).await?;
    let now = git::status(&scope.repo()).await;
    let same = match (&target, &now) {
        (Some(t), Ok(_)) if root == Root::Target => is_workspace_repo(host, &scope.repo(), t).await,
        _ => false,
    };
    scope.release().await;
    let now = now?;
    host.send(&GitStatusEvent {
        root,
        branch: now.branch,
        files: now.files,
        error: now.error,
        same_as: same.then_some(Root::Workspace),
        tag: non_empty(tag),
    });
    Ok(())
}

/// `git_status`: the changed files of the repository.
pub async fn git_status(files: Arc<Files>, op: GitStatus, call: OpCall) -> Result<()> {
    send_status(&files, &call.host, op.root, op.target, op.tag).await
}

/// `git_diff`: the diff of one changed file.
pub async fn git_diff(files: Arc<Files>, op: GitDiffOp, call: OpCall) -> Result<()> {
    let scope = Scope::open(&files, &call.host, op.root, op.target).await?;
    let found = git::diff(&scope.repo(), &op.path).await;
    scope.release().await;
    let (diff, truncated) = found?;
    call.host.send(&GitDiff {
        root: op.root,
        path: op.path,
        diff,
        truncated,
        tag: non_empty(op.tag),
    });
    Ok(())
}

/// Run `work` that changes a repository's files: on the workspace root under the workspace's
/// lock (saves and git operations never overlap, and the mirror follows), else as it is.
async fn changing<T>(
    files: &Files,
    host: &Host,
    root: Root,
    work: impl Future<Output = Result<T>>,
) -> Result<T> {
    if root == Root::Workspace {
        files.saving(host, work).await
    } else {
        work.await
    }
}

/// `git_discard`: put one file back as committed, then send the new status.
pub async fn git_discard(files: Arc<Files>, op: GitDiscard, call: OpCall) -> Result<()> {
    let change = async {
        let scope = Scope::open(&files, &call.host, op.root, op.target.clone()).await?;
        let done = git::discard(&scope.repo(), &op.path).await;
        scope.release().await;
        done
    };
    changing(&files, &call.host, op.root, change).await?;
    send_status(&files, &call.host, op.root, op.target, None).await
}

/// `git_commit`: stage and commit every change, then send the new status.
pub async fn git_commit(files: Arc<Files>, op: GitCommit, call: OpCall) -> Result<()> {
    let message = op.message.clone().unwrap_or_default();
    let change = async {
        let scope = Scope::open(&files, &call.host, op.root, op.target.clone()).await?;
        let done = git::commit(&scope.repo(), &message).await;
        scope.release().await;
        done
    };
    changing(&files, &call.host, op.root, change).await?;
    send_status(&files, &call.host, op.root, op.target, None).await
}
