//! `list_pythons`: the Pythons of a host, found by one script run on it.

use std::sync::Arc;

use skyde_core::Host;
use skyde_core::error::{Error, Result};
use skyde_core::protocol::events::{PythonItem, Pythons};
use skyde_core::protocol::{Target, TargetKind};
use skyde_core::shared::Link;
use std::time::Duration;

use skyde_core::shell::quote;

/// The discovery script, Python text that runs on the host (PATH, conda environments, the usual folders of virtual environments).
const SCRIPT: &str = include_str!("pythons.script");
/// How long the discovery may take: it starts every Python it finds.
const DISCOVERY_TIMEOUT: Duration = Duration::from_secs(60);

/// How a page names a host in events: its alias, or its kind when it has none.
#[must_use]
pub fn host_label(target: &Target) -> String {
    match target.host.as_deref() {
        Some(alias) if !alias.is_empty() => alias.to_owned(),
        _ => match target.kind {
            TargetKind::Local => "local".to_owned(),
            TargetKind::Ssh => "ssh".to_owned(),
        },
    }
}

/// Find the Pythons on `target`'s host and tell the pages with a `pythons` event. The session's
/// transport is used when it is connected to that host, else a temporary one.
///
/// # Errors
/// The host cannot be reached, or the discovery failed.
pub async fn list(host: &Arc<Host>, target: &Target) -> Result<()> {
    let link = Link::open(host, target).await?;
    let command = format!(
        "\"$(command -v python3 || command -v python)\" -c {}",
        quote(SCRIPT)
    );
    let outcome = link
        .transport()
        .run(&command, None, DISCOVERY_TIMEOUT)
        .await;
    link.release().await;
    let output = outcome?;
    if output.status != 0 {
        return Err(Error::refused(format!(
            "cannot list Pythons: {}",
            output.stderr.trim()
        )));
    }
    let items: Vec<PythonItem> = serde_json::from_str(&output.stdout)?;
    if target.kind == TargetKind::Local {
        let mut allowed = host
            .pythons
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        allowed.extend(items.iter().map(|item| item.path.clone()));
    }
    host.send(&Pythons {
        host: host_label(target),
        items,
    });
    Ok(())
}
