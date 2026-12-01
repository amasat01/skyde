//! The metrics agent: a script copied to the host at each connect and run there, one JSON line
//! per second. A `metrics` line becomes a `metrics` event; a `media` line announces a new file
//! in the outputs folder and goes to the media pull.

use std::sync::Arc;

use futures::StreamExt;
use serde_json::{Value, json};
use skyde_core::Host;
use skyde_core::error::{Error, Result};
use skyde_core::transport::{RUN_TIMEOUT, Transport};
use tokio::sync::mpsc::UnboundedSender;
use tokio::task::JoinHandle;

use skyde_core::shell::quote;

/// The agent's source, copied to the host as it is (it runs on the host's own Python).
const AGENT: &str = include_str!("../../../../remote/skyde_agent.py");
/// Where the agent lives on the host, relative to its home.
const AGENT_REMOTE: &str = ".skyde/skyde_agent.py";

/// Copy the agent to the host. It is written beside its final name and renamed, so a second
/// session on the host never starts a half-written agent.
///
/// # Errors
/// The agent could not be copied.
pub async fn install(transport: &dyn Transport) -> Result<()> {
    let command = format!(
        "mkdir -p .skyde && cat > {AGENT_REMOTE}.new && mv -f {AGENT_REMOTE}.new {AGENT_REMOTE}"
    );
    let copied = transport.run(&command, Some(AGENT), RUN_TIMEOUT).await;
    let copied = match copied {
        Ok(output) if output.status == 0 => return Ok(()),
        Ok(output) => output.stderr,
        Err(error) => error.to_string(),
    };
    Err(Error::transport(format!(
        "cannot copy the metrics agent to the host: {}",
        copied.trim()
    )))
}

/// Run the agent on the host (`python` is its shell word) watching `outputs`, and relay what it
/// prints until the returned task is aborted: samples to the pages, announced files to `media`.
pub fn start(
    host: &Arc<Host>,
    transport: &Arc<dyn Transport>,
    python: &str,
    outputs: &str,
    media: UnboundedSender<Value>,
) -> JoinHandle<()> {
    let command = format!("{python} {AGENT_REMOTE} --watch {}", quote(outputs));
    let (host, transport) = (Arc::clone(host), Arc::clone(transport));
    tokio::spawn(async move {
        match transport.stream_lines(&command).await {
            Ok(mut lines) => {
                while let Some(line) = lines.next().await {
                    relay(&host, &line, &media);
                }
            }
            // the gauges show n/a with this reason; nothing else breaks
            Err(error) => host.emit(&json!({"ev": "metrics_error", "reason": error.to_string()})),
        }
    })
}

/// Handle one line of the agent; a partial or garbled line is not a sample and is skipped.
fn relay(host: &Host, line: &str, media: &UnboundedSender<Value>) {
    let Ok(Value::Object(mut sample)) = serde_json::from_str::<Value>(line) else {
        return;
    };
    if let Some(file) = sample.remove("media") {
        // the pull task ended with the connection: nothing is left to announce to
        let _ = media.send(file);
        return;
    }
    sample.insert("ev".into(), "metrics".into());
    host.emit(&Value::Object(sample));
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use skyde_core::{Config, Registry};
    use tokio::sync::mpsc::unbounded_channel;

    use super::*;

    fn host() -> Arc<Host> {
        let config = Config {
            frontend: std::env::temp_dir(),
            token: "t".into(),
            state_dir: std::env::temp_dir(),
            deck: None,
            plugins: std::env::temp_dir(),
            share_bind: None,
            appearance: false,
            open_window: false,
            python: "python3".into(),
        };
        Host::new(config, Registry::default())
    }

    #[test]
    fn a_media_line_goes_to_the_pull_and_a_sample_to_the_pages_and_garbage_to_nobody() {
        let host = host();
        let page = host.pages.open(true);
        let (announce, mut announced) = unbounded_channel();
        relay(
            &host,
            r#"{"media": {"name": "a.png", "size": 1, "mtime": 2}}"#,
            &announce,
        );
        relay(&host, r#"{"t": 1, "cpu": {"pct": 5, "n": 2}}"#, &announce);
        relay(&host, "{\"t\": 1, \"cp", &announce);
        assert_eq!(announced.try_recv().unwrap()["name"], "a.png");
        assert!(announced.try_recv().is_err());
        let frames = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(page.next_batch());
        let frames = frames.unwrap();
        assert_eq!(frames.len(), 1);
    }
}
