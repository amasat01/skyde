//! Logging in to an SSH host: the agent's keys, key files, keyboard-interactive and password,
//! in the order the ssh config names. Questions go to the page through the prompts.

use std::sync::{Arc, Weak};

use russh::MethodKind;
use russh::client::{AuthResult, Handle, KeyboardInteractiveAuthResponse};
use russh::keys::agent::client::AgentClient;
use russh::keys::{PrivateKeyWithHashAlg, load_secret_key};
use skyde_core::Host;
use skyde_core::error::{Error, Result};
use skyde_core::protocol::events::AuthLine;

use crate::prompts::Prompts;
use crate::ssh::Client;
use crate::sshconfig::Settings;

/// Asks the page the questions of a login; `owner` names the login (the ssh alias), so that a
/// new attempt for the same host cancels the old one's questions.
#[derive(Clone)]
pub struct Asker {
    prompts: Arc<Prompts>,
    host: Weak<Host>,
}

impl Asker {
    /// An asker that puts its questions on `host`'s pages.
    #[must_use]
    pub fn new(prompts: Arc<Prompts>, host: &Arc<Host>) -> Self {
        Self {
            prompts,
            host: Arc::downgrade(host),
        }
    }

    /// Withdraw the questions still waiting in the login to `owner` (see [`Prompts::cancel_for`]).
    pub fn withdraw(&self, owner: &str) {
        if let Some(host) = self.host.upgrade() {
            self.prompts.cancel_for(&host, owner);
        }
    }

    /// Ask `lines` under `title`; the answers, or `None` when the user declined.
    ///
    /// # Errors
    /// The prompt was withdrawn, or the host is gone: the login is over.
    async fn ask(
        &self,
        owner: &str,
        title: &str,
        lines: Vec<AuthLine>,
    ) -> Result<Option<Vec<String>>> {
        let host = self
            .host
            .upgrade()
            .ok_or_else(|| Error::fatal(format!("the login to {owner} ended with the host")))?;
        self.prompts.ask(&host, owner, title, lines).await
    }
}

fn refused(alias: &str, error: &impl std::fmt::Display) -> Error {
    Error::transport(format!("login to {alias} failed: {error}"))
}

/// Log in over `handle` with the first method of `settings` the host accepts.
///
/// # Errors
/// Every method was refused (fatal: a retry cannot help), or the connection broke.
pub(crate) async fn login(
    handle: &mut Handle<Client>,
    settings: &Settings,
    alias: &str,
    asker: &Asker,
) -> Result<()> {
    // the host lists the methods it takes: asking the user for a password it would not accept
    // is a question nobody can answer
    let offered = match handle.authenticate_none(&settings.user).await {
        Ok(AuthResult::Success) => return Ok(()),
        Ok(AuthResult::Failure {
            remaining_methods, ..
        }) => remaining_methods,
        Err(error) => return Err(refused(alias, &error)),
    };
    for method in &settings.methods {
        let kind = match method.as_str() {
            "publickey" => MethodKind::PublicKey,
            "keyboard-interactive" => MethodKind::KeyboardInteractive,
            "password" => MethodKind::Password,
            _ => continue,
        };
        if !offered.contains(&kind) {
            continue;
        }
        let accepted = match kind {
            MethodKind::PublicKey => by_key(handle, settings, alias).await?,
            MethodKind::KeyboardInteractive => by_questions(handle, settings, alias, asker).await?,
            _ => by_password(handle, settings, alias, asker).await?,
        };
        if accepted {
            return Ok(());
        }
    }
    Err(Error::fatal(format!("authentication to {alias} failed")))
}

/// Offer the agent's keys, then the key files; true when the host accepts one. A key file that
/// cannot be read (missing, or protected by a passphrase) is skipped.
async fn by_key(handle: &mut Handle<Client>, settings: &Settings, alias: &str) -> Result<bool> {
    let hash = handle
        .best_supported_rsa_hash()
        .await
        .map_err(|e| refused(alias, &e))?
        .flatten();
    if let Ok(mut agent) = AgentClient::connect_env().await {
        let keys = agent.request_identities().await.unwrap_or_default();
        for identity in keys {
            let key = identity.public_key().into_owned();
            let result = handle
                .authenticate_publickey_with(&settings.user, key, hash, &mut agent)
                .await
                .map_err(|e| refused(alias, &e))?;
            if result.success() {
                return Ok(true);
            }
        }
    }
    for path in &settings.identity_files {
        let Ok(key) = load_secret_key(path, None) else {
            continue;
        };
        let result = handle
            .authenticate_publickey(
                &settings.user,
                PrivateKeyWithHashAlg::new(Arc::new(key), hash),
            )
            .await
            .map_err(|e| refused(alias, &e))?;
        if result.success() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Answer the host's keyboard-interactive questions through the page.
async fn by_questions(
    handle: &mut Handle<Client>,
    settings: &Settings,
    alias: &str,
    asker: &Asker,
) -> Result<bool> {
    let user = settings.user.clone();
    let mut reply = handle
        .authenticate_keyboard_interactive_start(user, None)
        .await
        .map_err(|e| refused(alias, &e))?;
    loop {
        match reply {
            KeyboardInteractiveAuthResponse::Success => return Ok(true),
            KeyboardInteractiveAuthResponse::Failure { .. } => return Ok(false),
            KeyboardInteractiveAuthResponse::InfoRequest { name, prompts, .. } => {
                let lines: Vec<AuthLine> = prompts
                    .into_iter()
                    .map(|line| AuthLine {
                        text: line.prompt,
                        echo: line.echo,
                    })
                    .collect();
                let answers = if lines.is_empty() {
                    Vec::new()
                } else {
                    let title = if name.is_empty() {
                        "Authentication"
                    } else {
                        name.as_str()
                    };
                    match asker.ask(alias, title, lines).await? {
                        Some(answers) => answers,
                        None => return Ok(false),
                    }
                };
                reply = handle
                    .authenticate_keyboard_interactive_respond(answers)
                    .await
                    .map_err(|e| refused(alias, &e))?;
            }
        }
    }
}

/// Ask the page for the password; false when the user cancelled.
async fn by_password(
    handle: &mut Handle<Client>,
    settings: &Settings,
    alias: &str,
    asker: &Asker,
) -> Result<bool> {
    let line = AuthLine {
        text: "Password:".into(),
        echo: false,
    };
    let Some(answers) = asker.ask(alias, "Password", vec![line]).await? else {
        return Ok(false);
    };
    let password = answers.into_iter().next().unwrap_or_default();
    let result = handle
        .authenticate_password(&settings.user, password)
        .await
        .map_err(|e| refused(alias, &e))?;
    Ok(result.success())
}
