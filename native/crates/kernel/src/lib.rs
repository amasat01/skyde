//! Kernels: the Jupyter session on the target, cell runs, interrupts and inspection.
//!
//! The part answers `connect`, `disconnect`, `shutdown`, `execute`, `interrupt`, `restart`,
//! `kernel_inspect`, `set_kernel_cwd`, `setup` and `set_var`, keeps the session's connection and
//! state, runs the metrics agent, pulls the kernel's media into the cache and serves it at
//! `/media/<session>/<file>`.

mod agent;
pub mod inspect;
mod launch;
pub mod media;
mod quote;
pub mod runcheck;
mod runs;
pub mod session;
mod wire;

use std::sync::Arc;

use serde_json::json;
use skyde_core::protocol::TargetKind;
use skyde_core::protocol::ops::{
    Connect, Disconnect, Execute, Interrupt, KernelInspect, Restart, Scalar, SetKernelCwd, SetVar,
    Setup, Shutdown,
};
use skyde_core::{Config, Error, Registry};

use crate::session::{Connected, Session};

/// Add this part's ops, routes and hooks to `registry`; `config` is the host's start-up
/// configuration.
pub fn register(registry: &mut Registry, config: &Config) {
    let session = Session::new(config.state_dir.join("media"));
    registry.routes(media::routes(session.cache().clone()));
    let seen = Arc::clone(&session);
    registry.hello("pending", Arc::new(move |_host| seen.pending()));
    let seen = Arc::clone(&session);
    registry.hello("media", Arc::new(move |_host| seen.recent_media()));

    let this = Arc::clone(&session);
    registry.op(move |op: Connect, call| {
        let session = Arc::clone(&this);
        async move {
            let mut target = op.target;
            let chosen = target.cwd.clone().filter(|cwd| !cwd.is_empty());
            let host_name = target.host.clone().filter(|h| !h.is_empty());
            let host_name = host_name.unwrap_or_else(|| "local".into());
            let workspace = call.host.workspace.get().cloned();
            if target.kind == TargetKind::Local && chosen.is_none() {
                // the folder this workspace last used on this Mac, else the open folder
                let root = call
                    .host
                    .opened
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .root
                    .as_ref()
                    .map(|root| root.to_string_lossy().into_owned());
                let remembered = workspace.as_ref().and_then(|w| w.target_folder("local"));
                target.cwd = remembered.or(root);
            }
            let outputs = target.outputs.clone();
            let connected = session.connect(&call.host, target, outputs).await?;
            match (connected, workspace, chosen) {
                (Connected::Up, Some(workspace), Some(cwd)) => {
                    workspace.record_target(&host_name, &cwd).await
                }
                _ => Ok(()),
            }
        }
    });
    let this = Arc::clone(&session);
    registry.op(move |_: Disconnect, call| {
        let session = Arc::clone(&this);
        async move {
            session.disconnect(&call.host).await;
            Ok(())
        }
    });
    let this = Arc::clone(&session);
    registry.op(move |_: Shutdown, call| {
        let session = Arc::clone(&this);
        async move { session.shutdown_kernel(&call.host).await }
    });
    let this = Arc::clone(&session);
    registry.op(move |op: Restart, call| {
        let session = Arc::clone(&this);
        async move { session.restart(&call.host, op.lang.as_deref()).await }
    });
    register_cell_ops(registry, &session);
    let this = Arc::clone(&session);
    registry.on_opened(Arc::new(move |host| {
        let session = Arc::clone(&this);
        Box::pin(async move { session.resend_setup(&host).await })
    }));
    registry.on_shutdown(Arc::new(move |host| {
        let session = Arc::clone(&session);
        Box::pin(async move { session.close(&host).await })
    }));
}

/// The ops that act on the kernel's cells and variables. They are ordered: a control's
/// `set_var` must reach the kernel before the `execute` the page sent after it, and an
/// `interrupt` must find the cell the page ran before it.
fn register_cell_ops(registry: &mut Registry, session: &Arc<Session>) {
    let this = Arc::clone(session);
    registry.ordered_op(move |op: Execute, call| {
        let session = Arc::clone(&this);
        async move {
            session
                .execute(
                    &call.host,
                    &op.cell,
                    &op.code,
                    op.timeout,
                    op.lang.as_deref(),
                )
                .await
        }
    });
    let this = Arc::clone(session);
    registry.ordered_op(move |op: Setup, call| {
        let session = Arc::clone(&this);
        async move { session.setup(&call.host, &op.code).await }
    });
    let this = Arc::clone(session);
    registry.ordered_op(move |op: SetVar, call| {
        let session = Arc::clone(&this);
        async move {
            let value = match op.value {
                Scalar::Bool(v) => json!(v),
                Scalar::Int(v) => json!(v),
                Scalar::Float(v) => json!(v),
                Scalar::Text(v) => json!(v),
            };
            session.set_var(&call.host, &op.name, &value).await
        }
    });
    let this = Arc::clone(session);
    registry.ordered_op(move |_: KernelInspect, call| {
        let session = Arc::clone(&this);
        async move { session.inspect(&call.host).await }
    });
    let this = Arc::clone(session);
    registry.ordered_op(move |op: Interrupt, call| {
        let session = Arc::clone(&this);
        async move { session.interrupt(&call.host, op.lang.as_deref()) }
    });
    let this = Arc::clone(session);
    registry.op(move |op: SetKernelCwd, call| {
        let session = Arc::clone(&this);
        async move {
            let workspace =
                call.host.workspace.get().ok_or_else(|| {
                    Error::refused("the kernel's folder choice needs a workspace")
                })?;
            workspace.set_kernel_cwd(&op.cwd).await?;
            session.resend_setup(&call.host).await;
            call.host.emit(&json!({"ev": "kernel_cwd", "cwd": op.cwd}));
            Ok(())
        }
    });
}
