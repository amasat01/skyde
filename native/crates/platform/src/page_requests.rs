//! Asking the editor page for something and waiting for its answer.
//!
//! Slide pictures and the deck tools of the agent endpoint need the page's own code (its
//! renderer, its parser and edit path). [`PageRequests::ask`] sends the newest editor page an
//! event that carries a request id and waits for the answer, which the page posts back to
//! `/api/page-request/<id>`; the caller decides what an answer is. A presenter window is never
//! asked: two pages answering would race, and a talk must not lose time to work.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use serde_json::{Map, Value};
use skyde_core::Host;
use skyde_core::pages::Frame;
use tokio::sync::oneshot;

/// A request to the page failed; the message names why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PageRequestError(pub(crate) String);

impl std::fmt::Display for PageRequestError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(&self.0)
    }
}

/// One request in flight: where its answer goes.
struct Pending {
    /// Taken by the first answer; a second one for the same id changes nothing.
    answer: Option<oneshot::Sender<Result<Value, PageRequestError>>>,
}

/// The requests of this host to the editor page, and their answers.
#[derive(Default)]
pub(crate) struct PageRequests {
    pending: Mutex<HashMap<String, Pending>>,
}

impl PageRequests {
    /// Send the newest editor page the event `kind` with the members of `payload` (an object)
    /// and return what the page answers. `what` finishes the sentence "the page did not ...
    /// within N s" when the answer takes longer than `timeout`.
    ///
    /// # Errors
    /// No editor page is connected, the page reports a failure, or it does not answer in time.
    pub(crate) async fn ask(
        &self,
        host: &Host,
        kind: &str,
        payload: Map<String, Value>,
        timeout: Duration,
        what: &str,
    ) -> Result<Value, PageRequestError> {
        let page = newest_editor(host).ok_or_else(|| {
            PageRequestError("no editor page is connected: open the deck in the app".into())
        })?;
        let id = new_id().map_err(|error| PageRequestError(format!("no request id: {error}")))?;
        let (answer, answered) = oneshot::channel();
        self.lock().insert(
            id.clone(),
            Pending {
                answer: Some(answer),
            },
        );
        let mut event = payload;
        event.insert("ev".into(), kind.into());
        event.insert("id".into(), id.clone().into());
        page.put(Frame::Event(Value::Object(event)));
        let outcome = tokio::time::timeout(timeout, answered).await;
        self.lock().remove(&id);
        match outcome {
            Ok(Ok(answer)) => answer,
            // the sender is dropped only with the map's entry, removed above: a closed channel
            // is a timeout in effect
            Ok(Err(_)) | Err(_) => Err(PageRequestError(format!(
                "the page did not {what} within {} s",
                timeout.as_secs_f64()
            ))),
        }
    }

    /// True when an editor page is connected to be asked.
    pub(crate) fn editor_connected(host: &Host) -> bool {
        newest_editor(host).is_some()
    }

    /// End the request `id` with `result`; false when none waits under this id.
    pub(crate) fn finish(&self, id: &str, result: Value) -> bool {
        self.end(id, Ok(result))
    }

    /// End the request `id` with the page's failure `message`; false as for [`Self::finish`].
    pub(crate) fn fail(&self, id: &str, message: String) -> bool {
        self.end(id, Err(PageRequestError(message)))
    }

    fn end(&self, id: &str, outcome: Result<Value, PageRequestError>) -> bool {
        let mut pending = self.lock();
        let Some(request) = pending.get_mut(id) else {
            return false;
        };
        if let Some(answer) = request.answer.take() {
            // the asker may have timed out a moment ago: its answer is then not wanted
            let _ = answer.send(outcome);
        }
        true
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Pending>> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The page a request goes to: the newest editor page; a presenter window is never asked.
fn newest_editor(host: &Host) -> Option<std::sync::Arc<skyde_core::pages::Page>> {
    host.pages
        .all()
        .into_iter()
        .filter(|page| page.editor)
        .max_by_key(|page| page.id)
}

/// A fresh request id: 16 random bytes as hex.
fn new_id() -> Result<String, getrandom::Error> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes)?;
    Ok(crate::hex(&bytes))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use std::sync::Arc;

    use futures::FutureExt;
    use serde_json::json;
    use skyde_core::pages::Frame;
    use skyde_core::{Config, Host, Registry};

    use super::*;

    fn host() -> Arc<Host> {
        let config = Config {
            frontend: ".".into(),
            token: "t".into(),
            state_dir: ".".into(),
            deck: None,
            plugins: ".".into(),
            share_bind: None,
            appearance: false,
            open_window: false,
            python: "python3".into(),
        };
        Host::new(config, Registry::default())
    }

    async fn ask(
        requests: &PageRequests,
        host: &Host,
        wait_ms: u64,
    ) -> Result<Value, PageRequestError> {
        let payload = json!({"plugin": "p"}).as_object().unwrap().clone();
        requests
            .ask(
                host,
                "page_request",
                payload,
                Duration::from_millis(wait_ms),
                "answer",
            )
            .await
    }

    /// The id of the request the page was just sent.
    async fn requested(page: &skyde_core::pages::Page) -> String {
        let Some(frames) = page.next_batch().await else {
            panic!("the page was dropped")
        };
        let Some(Frame::Event(event)) = frames.last() else {
            panic!("no event queued")
        };
        assert_eq!(event["ev"], "page_request");
        event["id"].as_str().unwrap().to_owned()
    }

    #[tokio::test]
    async fn without_an_editor_page_the_request_fails_by_name() {
        let host = host();
        let presenter = host.pages.open(false);
        let error = ask(&PageRequests::default(), &host, 50).await.unwrap_err();
        assert_eq!(
            error.0,
            "no editor page is connected: open the deck in the app"
        );
        assert!(presenter.next_batch().now_or_never().is_none());
    }

    #[tokio::test]
    async fn the_newest_editor_page_answers_and_its_result_is_what_ask_returns() {
        let host = host();
        let (_older, newer) = (host.pages.open(true), host.pages.open(true));
        let requests = Arc::new(PageRequests::default());
        let asking = tokio::spawn({
            let (requests, host) = (Arc::clone(&requests), Arc::clone(&host));
            async move { ask(&requests, &host, 5000).await }
        });
        let id = requested(&newer).await;
        assert!(requests.finish(&id, json!({"n": 1})));
        assert_eq!(asking.await.unwrap(), Ok(json!({"n": 1})));
        assert!(!requests.finish(&id, json!(2)), "the request is gone");
    }

    #[tokio::test]
    async fn a_failure_and_a_silence_end_the_request_with_their_words() {
        let host = host();
        let page = host.pages.open(true);
        let requests = Arc::new(PageRequests::default());
        let failing = tokio::spawn({
            let (requests, host) = (Arc::clone(&requests), Arc::clone(&host));
            async move { ask(&requests, &host, 5000).await }
        });
        let id = requested(&page).await;
        requests.fail(&id, "no renderer".into());
        assert_eq!(failing.await.unwrap().unwrap_err().0, "no renderer");
        let silent = ask(&requests, &host, 20).await.unwrap_err();
        assert_eq!(silent.0, "the page did not answer within 0.02 s");
    }
}
