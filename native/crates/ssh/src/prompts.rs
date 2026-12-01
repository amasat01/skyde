//! The questions a login asks the page (a password, a code): one id counter, the pending
//! answers, and `auth_reply` delivering them.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use skyde_core::Host;
use skyde_core::error::{Error, Result};
use skyde_core::protocol::events::{AuthCancel, AuthLine, AuthPrompt};
use tokio::sync::oneshot;

/// The sender of a pending prompt's answer, with the owner (the host being logged in to) that asked.
type Waiting = (String, oneshot::Sender<Vec<String>>);

/// The pending prompts of this host.
#[derive(Default)]
pub struct Prompts {
    last_id: AtomicU64,
    pending: Mutex<HashMap<u64, Waiting>>,
}

/// Forgets a prompt when its question is no longer awaited (answered, cancelled or dropped).
struct Forget<'a>(&'a Prompts, u64);

impl Drop for Forget<'_> {
    fn drop(&mut self) {
        self.0.lock().remove(&self.1);
    }
}

impl Prompts {
    /// Ask the pages `lines` under `title` on behalf of `owner` and wait for the answer: one text
    /// per line, or `None` when the user declined (an empty reply).
    ///
    /// # Errors
    /// The prompt was withdrawn by [`Prompts::cancel_for`]: the login that asked is over, so it
    /// tries no further method.
    pub async fn ask(
        &self,
        host: &Host,
        owner: &str,
        title: &str,
        lines: Vec<AuthLine>,
    ) -> Result<Option<Vec<String>>> {
        let id = self.last_id.fetch_add(1, Ordering::Relaxed) + 1;
        let (sender, answer) = oneshot::channel();
        self.lock().insert(id, (owner.to_owned(), sender));
        let _forget = Forget(self, id);
        host.send(&AuthPrompt {
            id,
            title: title.to_owned(),
            prompts: lines,
        });
        let answers = answer
            .await
            .map_err(|_| Error::fatal(format!("the login to {owner} was cancelled")))?;
        Ok(Some(answers).filter(|answers| !answers.is_empty()))
    }

    /// Deliver the page's `answers` to prompt `id`; an unknown or already answered id is ignored.
    pub fn reply(&self, id: u64, answers: Vec<String>) {
        if let Some((_, sender)) = self.lock().remove(&id) {
            // the asker may have gone: nobody is left to need the answer
            let _ = sender.send(answers);
        }
    }

    /// Withdraw the pending prompts of `owner` (a login to one host): the attempt that asked has
    /// been replaced or disconnected, its [`Prompts::ask`] fails, and the pages of `host` are told
    /// to stop asking.
    pub fn cancel_for(&self, host: &Host, owner: &str) {
        let mut withdrawn = Vec::new();
        self.lock().retain(|id, (asker, _)| {
            let keep = asker != owner;
            if !keep {
                withdrawn.push(*id);
            }
            keep
        });
        for id in withdrawn {
            host.send(&AuthCancel { id });
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<u64, Waiting>> {
        // a poisoned lock only means a panic elsewhere mid-update: the map is still valid
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
