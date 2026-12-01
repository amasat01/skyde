//! The `Workspace` fact the kernels part reads: the setup code of a kernel, and the saving of
//! its working-folder choice.

use std::sync::{Arc, Weak};

use futures::future::BoxFuture;
use skyde_core::Host;
use skyde_core::error::{Error, Result};
use skyde_core::protocol::{Target, TargetKind};
use skyde_core::shared::Workspace as KernelWorkspace;

use crate::kernel_setup::{plain_code, workspace_code};
use crate::local::real_path;
use crate::state::{self, Files};
use crate::workspace::KERNEL_CWDS;

/// What the kernels part asks of the open workspace.
pub struct WorkspaceFact {
    /// The files part's state.
    pub files: Arc<Files>,
    /// The host (weak: the host owns this fact).
    pub host: Weak<Host>,
}

impl KernelWorkspace for WorkspaceFact {
    fn kernel_setup(&self, target: &Target) -> String {
        let cwd = target.cwd.clone().unwrap_or_default();
        let Some(workspace) = self.files.workspace() else {
            return plain_code(&cwd);
        };
        // this Mac's kernel sees the folder itself; a remote host sees its mirror
        let path = if target.kind == TargetKind::Local {
            Some(workspace.folder.to_string_lossy().into_owned())
        } else {
            self.files.mirror_path()
        };
        let own = path.is_some() && workspace.kernel_cwd() == "workspace";
        workspace_code(path.as_deref(), &cwd, own)
    }

    fn write_file<'a>(
        &'a self,
        path: &'a str,
        data: Vec<u8>,
        base: Option<String>,
    ) -> BoxFuture<'a, Result<String>> {
        Box::pin(async move {
            let host = self
                .host
                .upgrade()
                .ok_or_else(|| Error::refused("the host is stopping"))?;
            if self.files.workspace().is_some() {
                return self
                    .files
                    .save_workspace_file(&host, path, data, base, "host/write_file")
                    .await;
            }
            // a plain deck has no workspace: the file is written under the same path guard in the
            // deck's folder
            let folder = state::opened(&host)
                .root
                .map(|root| real_path(&root))
                .ok_or_else(|| Error::refused("no document is open"))?;
            let name = path.to_owned();
            state::replace_reporting(&host, folder, name, data, base, "host/write_file").await
        })
    }

    fn set_kernel_cwd<'a>(&'a self, choice: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let Some(workspace) = self.files.workspace() else {
                return Err(Error::refused(
                    "the kernel's folder choice needs a workspace",
                ));
            };
            if !KERNEL_CWDS.contains(&choice) {
                return Err(Error::refused(format!(
                    "the kernel folder is one of {}",
                    KERNEL_CWDS.join(", ")
                )));
            }
            let Some(host) = self.host.upgrade() else {
                return Ok(());
            };
            let change =
                async { workspace.change_manifest(|m| m["kernel"]["cwd"] = choice.into()) };
            self.files.saving(&host, change).await
        })
    }

    fn target_folder(&self, host: &str) -> Option<String> {
        self.files.workspace()?.target_folder(host)
    }

    fn record_target<'a>(&'a self, host: &'a str, path: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let (Some(workspace), Some(live)) = (self.files.workspace(), self.host.upgrade())
            else {
                return Ok(());
            };
            if workspace.target_folder(host).as_deref() == Some(path) {
                return Ok(());
            }
            let chosen = serde_json::json!({"host": host, "path": path});
            let change = async { workspace.change_manifest(|m| m["target"] = chosen) };
            self.files.saving(&live, change).await
        })
    }
}
