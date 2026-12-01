//! Files: the file ops of both roots (the open folder on this Mac, the target host's folder),
//! watching, search, Python lint and format, source control, the file routes, and the
//! presentation workspaces (making, opening, bundles, versions, the mirror on a remote host).

mod bundle;
mod fact;
mod git;
mod gitrun;
mod kernel_setup;
mod layout;
mod local;
mod make;
mod mirror;
mod moved;
mod ops;
mod pytools;
mod remote;
mod routes;
mod routes_workspace;
mod scratch;
mod shell;
mod state;
#[cfg(test)]
mod testing;
mod types;
mod versions;
mod watch;
mod workspace;

use std::path::PathBuf;
use std::sync::Arc;

use skyde_core::protocol::ops::{
    FormatFile, GitCommit, GitDiff, GitDiscard, GitStatus, LintFile, ListDir, ListVersions,
    ReadFile, ReadVersion, SearchFiles, WatchFiles, WriteFile,
};
use skyde_core::{Config, Registry};

use state::Files;

pub use bundle::EXTENSION as BUNDLE_EXTENSION;

/// Open the bundle file `path` as a NEW workspace in `folder` before any host runs (`skyde-host
/// talk.skydebundle --into DIR`); the new workspace's folder, which the host then opens.
///
/// # Errors
/// The file is not a safe workspace bundle, the folder is busy, or git failed.
pub async fn open_bundle_into(
    config: &Config,
    path: &str,
    folder: &str,
) -> skyde_core::error::Result<PathBuf> {
    Ok(bundle::open_bundle(config, path, folder)
        .await?
        .folder
        .clone())
}

/// Registers one op on `registry` with `handler`, giving it the part's shared state.
macro_rules! op {
    ($registry:ident, $files:ident, $op:ty, $handler:path) => {{
        let files = Arc::clone(&$files);
        $registry.op::<$op, _, _>(move |op, call| $handler(Arc::clone(&files), op, call));
    }};
}

/// Add this part's ops, routes and hooks to `registry`; `config` is the host's start-up
/// configuration (its deck is what the host opens at start: a plain deck, or a workspace folder).
pub fn register(registry: &mut Registry, config: &Config) {
    let files = Files::new(config);
    let starting = Arc::clone(&files);
    registry.on_start(Arc::new(move |host| {
        starting.open_start_deck(host);
        let fact = fact::WorkspaceFact {
            files: Arc::clone(&starting),
            host: Arc::downgrade(host),
        };
        // set once, when the host is made
        let _ = host.workspace.set(Arc::new(fact));
    }));
    op!(registry, files, ListDir, ops::list_dir);
    op!(registry, files, ReadFile, ops::read_file);
    op!(registry, files, WriteFile, ops::write_file);
    op!(registry, files, ListVersions, ops::list_versions);
    op!(registry, files, ReadVersion, ops::read_version);
    op!(registry, files, WatchFiles, ops::watch_files);
    op!(registry, files, SearchFiles, ops::search_files);
    op!(registry, files, LintFile, ops::lint_file);
    op!(registry, files, FormatFile, ops::format_file);
    op!(registry, files, GitStatus, ops::git_status);
    op!(registry, files, GitDiff, ops::git_diff);
    op!(registry, files, GitDiscard, ops::git_discard);
    op!(registry, files, GitCommit, ops::git_commit);
    registry.routes(routes::routes(&files));
    registry.routes(routes_workspace::routes(&files));
    // a remote kernel's host gets the workspace mirror before the kernel starts; a failure
    // fails the connect
    let connecting = Arc::clone(&files);
    registry.on_connect(Arc::new(move |host, connection| {
        let files = Arc::clone(&connecting);
        Box::pin(async move {
            let mirror = match files.workspace() {
                Some(workspace) => mirror::bring_up(&host, &workspace, &connection).await?,
                None => None,
            };
            files.set_mirror(mirror).await;
            Ok(())
        })
    }));
    let ending = Arc::clone(&files);
    registry.on_disconnect(Arc::new(move |host, ended| {
        let files = Arc::clone(&ending);
        Box::pin(async move {
            files.set_mirror(None).await;
            // a connect that replaces a live connection ends the old one too: the page's watches
            // go on, only an end with nothing in its place stops them
            let replaced = host
                .connection
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref()
                .is_some_and(|live| !Arc::ptr_eq(&live.transport, &ended.transport));
            if !replaced {
                files.watches.stop_all().await;
            }
        })
    }));
}
