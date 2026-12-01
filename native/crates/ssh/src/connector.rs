//! Opens the transport of a target: this Mac, or an SSH host.

use std::path::PathBuf;
use std::sync::Arc;

use futures::future::BoxFuture;
use skyde_core::error::{Error, Result};
use skyde_core::protocol::{Target, TargetKind};
use skyde_core::shared::Connector;
use skyde_core::transport::Transport;

use crate::auth::Asker;
use crate::local::Local;
use crate::ssh::Ssh;
use crate::sshconfig;

/// The connector of this host: a `local` target gets a [`Local`] transport on `home`, an `ssh`
/// target a connection to the host its alias names in the ssh config of `home`.
pub struct Machines {
    home: PathBuf,
    asker: Asker,
}

impl Machines {
    /// A connector whose transports use `home` as the host's home folder; `asker` puts the
    /// questions of a login on the pages.
    #[must_use]
    pub fn new(home: PathBuf, asker: Asker) -> Self {
        Self { home, asker }
    }
}

impl Connector for Machines {
    fn open<'a>(&'a self, target: &'a Target) -> BoxFuture<'a, Result<Arc<dyn Transport>>> {
        Box::pin(async move {
            match target.kind {
                TargetKind::Local => {
                    Ok(Arc::new(Local::new(self.home.clone())) as Arc<dyn Transport>)
                }
                TargetKind::Ssh => {
                    let alias = target
                        .host
                        .as_deref()
                        .filter(|alias| !alias.is_empty())
                        .ok_or_else(|| Error::fatal("an ssh target needs the alias of a host"))?;
                    // a new attempt for this host replaces the one still waiting for an answer
                    self.cancel_logins(target);
                    let config = self.home.join(".ssh/config");
                    let settings = sshconfig::settings(alias, &config, &self.home);
                    let ssh = Ssh::connect(alias, &settings, &self.asker).await?;
                    Ok(ssh as Arc<dyn Transport>)
                }
            }
        })
    }

    fn cancel_logins(&self, target: &Target) {
        if let (TargetKind::Ssh, Some(alias)) = (target.kind, target.host.as_deref()) {
            self.asker.withdraw(alias);
        }
    }
}
