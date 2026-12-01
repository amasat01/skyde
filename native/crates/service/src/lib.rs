//! The service half's side of the plugin contract (docs/PLUGINS.md), for halves written in Rust:
//! JSON-RPC 2.0, one message per line, over the half's input and output. The same half runs
//! linked into the app (an in-memory stream the host's platform part gives it) or alone as a
//! process on stdin and stdout, which is how its own tests drive it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use futures::future::BoxFuture;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

/// The contract version a half answers in its `initialize` result.
pub const CONTRACT: u64 = 1;

/// JSON-RPC: the method does not exist.
const NOT_FOUND: i64 = -32601;
/// JSON-RPC: the method refused; the message says why.
const FAILED: i64 = -32000;
/// JSON-RPC: the method failed on a defect; the message names it.
const INTERNAL: i64 = -32603;

/// Why a request was not carried out, as the host shows it.
#[derive(Debug)]
pub enum Error {
    /// The half has no such method.
    NotFound(String),
    /// The half refuses the request; `status` is the HTTP status the page should see.
    Refused {
        /// What is wrong and what to do.
        message: String,
        /// The HTTP status for the page (`None`: the host's default).
        status: Option<u16>,
    },
    /// A defect of the half, named.
    Internal(String),
}

impl Error {
    /// A refusal with the HTTP status `status`.
    pub fn refused(message: impl Into<String>, status: u16) -> Self {
        Self::Refused {
            message: message.into(),
            status: Some(status),
        }
    }

    /// The `error` member of a reply.
    fn to_json(&self) -> Value {
        match self {
            Self::NotFound(message) => json!({"code": NOT_FOUND, "message": message}),
            Self::Refused { message, status } => {
                json!({"code": FAILED, "message": message, "data": {"status": status}})
            }
            Self::Internal(message) => json!({"code": INTERNAL, "message": message}),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound(message) | Self::Refused { message, .. } | Self::Internal(message) => {
                f.write_str(message)
            }
        }
    }
}

impl std::error::Error for Error {}

/// What a half does with the host's requests. `shutdown` is answered by [`serve`] itself, after
/// the requests still running; every other method, `initialize` included, comes here.
pub trait Handler: Send + Sync + 'static {
    /// The result of `method` with `params`; `link` asks the host and notifies it.
    fn call(
        &self,
        method: String,
        params: Value,
        link: HostLink,
    ) -> BoxFuture<'static, Result<Value, Error>>;
}

/// Answers to this half's own requests, waited for by id; `None` once the input ended, when no
/// answer can come and a new request fails at once.
type Asking = Arc<Mutex<Option<HashMap<String, oneshot::Sender<Value>>>>>;

/// The half's line to the host: its requests (`host/...`) and notifications (`bus/...`).
#[derive(Clone)]
pub struct HostLink {
    lines: mpsc::UnboundedSender<String>,
    asking: Asking,
    next: Arc<AtomicU64>,
    /// Cancelled when the half stops serving: its own tasks (a ticker) end on it.
    stopped: CancellationToken,
}

impl HostLink {
    /// Send one message; a closed host drops it (the half is ending).
    fn send(&self, message: &Value) {
        let _ = self.lines.send(message.to_string());
    }

    /// Resolves when the half stops serving (`shutdown` or the end of its input).
    pub async fn ended(&self) {
        self.stopped.cancelled().await;
    }

    /// Notify the host of `method` with `params`; no answer comes.
    pub fn notify(&self, method: &str, params: &Value) {
        self.send(&json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    /// Ask the host `method` and return its result.
    ///
    /// # Errors
    /// The host refused (its message and status), or closed the half's input first.
    pub async fn request(&self, method: &str, params: Value) -> Result<Value, Error> {
        let id = format!("service-{}", self.next.fetch_add(1, Ordering::Relaxed) + 1);
        let (answer, answered) = oneshot::channel();
        match lock(&self.asking).as_mut() {
            Some(asking) => asking.insert(id.clone(), answer),
            None => return Err(Error::Internal("the host closed its input".into())),
        };
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let mut message = answered
            .await
            .map_err(|_| Error::Internal("the host closed its input".into()))?;
        if let Some(error) = message.get("error") {
            return Err(Error::Refused {
                message: error["message"].as_str().unwrap_or_default().to_owned(),
                status: error["data"]["status"]
                    .as_u64()
                    .and_then(|s| u16::try_from(s).ok()),
            });
        }
        Ok(message["result"].take())
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Serve the host on `input` and `output` until `shutdown` or the end of the input. Each request
/// runs as a task of its own, so one waiting for the host never holds up another; `shutdown` is
/// answered after the requests already running, and a request that comes after it is refused.
/// `initialize` is the handshake: it completes before any later request starts.
/// Notifications of the host are ignored.
pub async fn serve(
    input: impl AsyncRead + Send + Unpin,
    output: impl AsyncWrite + Send + Unpin + 'static,
    handler: Arc<dyn Handler>,
) {
    let (lines, queued) = mpsc::unbounded_channel::<String>();
    let stopped = CancellationToken::new();
    let writer = tokio::spawn(write_lines(output, queued, stopped.clone()));
    let link = HostLink {
        lines,
        asking: Arc::new(Mutex::new(Some(HashMap::new()))),
        next: Arc::default(),
        stopped: stopped.clone(),
    };
    let mut running = JoinSet::new();
    let mut reader = BufReader::new(input).lines();
    // the id of `shutdown` once asked: answered when the last running request has ended, while
    // the input is still read so that requests waiting for the host get their answers
    let mut shutdown: Option<Value> = None;
    loop {
        if running.is_empty()
            && let Some(id) = shutdown.take()
        {
            link.send(&json!({"jsonrpc": "2.0", "id": id, "result": {}}));
            break;
        }
        let next = tokio::select! {
            next = reader.next_line() => next,
            Some(_) = running.join_next(), if !running.is_empty() => continue,
        };
        let Ok(Some(text)) = next else {
            // the input ended: no answer will come to a request waiting for the host, so those
            // fail; the others finish, and their replies (and a pending `shutdown`'s) are written
            lock(&link.asking).take();
            while running.join_next().await.is_some() {}
            if let Some(id) = shutdown.take() {
                link.send(&json!({"jsonrpc": "2.0", "id": id, "result": {}}));
            }
            break;
        };
        let Ok(mut message) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        if message.get("method").is_none() {
            // an answer to one of this half's requests
            let id = message["id"].as_str().unwrap_or_default().to_owned();
            let waiter = lock(&link.asking)
                .as_mut()
                .and_then(|asking| asking.remove(&id));
            if let Some(waiter) = waiter {
                let _ = waiter.send(message);
            }
            continue;
        }
        let Some(id) = message.get("id").cloned() else {
            continue;
        };
        let method = message["method"].as_str().unwrap_or_default().to_owned();
        if shutdown.is_some() {
            let error = Error::refused("the service is shutting down", 503);
            link.send(&json!({"jsonrpc": "2.0", "id": id, "error": error.to_json()}));
        } else if method == "shutdown" {
            shutdown = Some(id);
        } else if method == "initialize" {
            // the handshake: what it sets (the workspace, say) holds before any later request runs
            let params = message["params"].take();
            answer(Arc::clone(&handler), link.clone(), id, method, params).await;
        } else {
            let params = message["params"].take();
            running.spawn(answer(
                Arc::clone(&handler),
                link.clone(),
                id,
                method,
                params,
            ));
        }
    }
    stopped.cancel();
    let _ = writer.await;
}

/// The one writer of the output, so lines from every request and from the half's own tasks never
/// interleave. When the half stops, what is queued (the `shutdown` answer) is written and the
/// writer ends, whoever still holds a link.
async fn write_lines(
    mut output: impl AsyncWrite + Send + Unpin,
    mut queued: mpsc::UnboundedReceiver<String>,
    stopped: CancellationToken,
) {
    loop {
        let line = tokio::select! {
            biased;
            line = queued.recv() => line,
            () = stopped.cancelled() => queued.try_recv().ok(),
        };
        let Some(line) = line else { return };
        let written = async {
            output.write_all(line.as_bytes()).await?;
            output.write_all(b"\n").await?;
            output.flush().await
        };
        if written.await.is_err() {
            return;
        }
    }
}

/// Carry out one request and send its reply; a defect (a panic) is answered by name, never raised.
async fn answer(
    handler: Arc<dyn Handler>,
    link: HostLink,
    id: Value,
    method: String,
    params: Value,
) {
    let params = if params.is_null() { json!({}) } else { params };
    let work = tokio::spawn(handler.call(method.clone(), params, link.clone()));
    let reply = match work.await {
        Ok(Ok(result)) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Ok(Err(error)) => json!({"jsonrpc": "2.0", "id": id, "error": error.to_json()}),
        Err(defect) => {
            let error = Error::Internal(format!("{method}: {defect}"));
            json!({"jsonrpc": "2.0", "id": id, "error": error.to_json()})
        }
    };
    link.send(&reply);
}

/// Serve the host on this process's stdin and stdout (a half run alone).
pub async fn serve_stdio(handler: Arc<dyn Handler>) {
    serve(tokio::io::stdin(), tokio::io::stdout(), handler).await;
}

/// The start of a linked half: serve the host on the in-memory `stream` the platform part gives.
pub fn serve_linked(
    stream: tokio::io::DuplexStream,
    handler: Arc<dyn Handler>,
) -> BoxFuture<'static, ()> {
    let (input, output) = tokio::io::split(stream);
    Box::pin(serve(input, output, handler))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use super::*;

    /// A half with one method that asks the host, one that refuses and one that panics.
    struct Probe;

    impl Handler for Probe {
        fn call(
            &self,
            method: String,
            params: Value,
            link: HostLink,
        ) -> BoxFuture<'static, Result<Value, Error>> {
            Box::pin(async move {
                match method.as_str() {
                    "probe/ask" => link.request("host/echo", params).await,
                    "probe/refuse" => Err(Error::refused("no", 409)),
                    "probe/defect" => panic!("broken"),
                    _ => Err(Error::NotFound(format!("unknown method {method}"))),
                }
            })
        }
    }

    /// The host's end of a linked half: write a line, read the next.
    struct HostEnd {
        lines: tokio::io::Lines<BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>>,
        out: tokio::io::WriteHalf<tokio::io::DuplexStream>,
    }

    impl HostEnd {
        fn start() -> Self {
            let (host, half) = tokio::io::duplex(1 << 16);
            tokio::spawn(serve_linked(half, Arc::new(Probe)));
            let (input, out) = tokio::io::split(host);
            Self {
                lines: BufReader::new(input).lines(),
                out,
            }
        }

        async fn send(&mut self, message: Value) {
            self.out
                .write_all(format!("{message}\n").as_bytes())
                .await
                .unwrap();
        }

        async fn next(&mut self) -> Value {
            serde_json::from_str(&self.lines.next_line().await.unwrap().unwrap()).unwrap()
        }
    }

    #[tokio::test]
    async fn a_request_of_the_half_to_the_host_is_answered_by_id_and_completes_the_call() {
        let mut host = HostEnd::start();
        host.send(json!({"jsonrpc": "2.0", "id": 1, "method": "probe/ask", "params": {"x": 1}}))
            .await;
        let asked = host.next().await;
        assert_eq!(
            (asked["method"].as_str(), &asked["params"]),
            (Some("host/echo"), &json!({"x": 1}))
        );
        host.send(json!({"jsonrpc": "2.0", "id": asked["id"], "result": {"back": 2}}))
            .await;
        assert_eq!(
            host.next().await,
            json!({"jsonrpc": "2.0", "id": 1, "result": {"back": 2}})
        );
    }

    #[tokio::test]
    async fn refusals_unknown_methods_and_defects_are_answers_with_the_contracts_codes() {
        let mut host = HostEnd::start();
        for (id, method) in [(1, "probe/refuse"), (2, "probe/none"), (3, "probe/defect")] {
            host.send(json!({"jsonrpc": "2.0", "id": id, "method": method}))
                .await;
        }
        let mut errors: Vec<Value> = Vec::new();
        for _ in 0..3 {
            errors.push(host.next().await);
        }
        errors.sort_by_key(|reply| reply["id"].as_i64());
        assert_eq!(
            errors[0]["error"],
            json!({"code": FAILED, "message": "no", "data": {"status": 409}})
        );
        assert_eq!(
            errors[1]["error"],
            json!({"code": NOT_FOUND, "message": "unknown method probe/none"})
        );
        assert_eq!(errors[2]["error"]["code"], INTERNAL);
        assert!(
            errors[2]["error"]["message"]
                .as_str()
                .unwrap()
                .starts_with("probe/defect: ")
        );
    }

    #[tokio::test]
    async fn input_that_ends_at_once_still_gets_every_reply_and_a_waiting_request_fails() {
        let (mut host, half) = tokio::io::duplex(1 << 16);
        let lines = [
            json!({"jsonrpc": "2.0", "id": 1, "method": "probe/refuse"}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "probe/ask", "params": {}}),
            json!({"jsonrpc": "2.0", "id": 3, "method": "shutdown"}),
        ];
        for line in &lines {
            host.write_all(format!("{line}\n").as_bytes())
                .await
                .unwrap();
        }
        host.shutdown().await.unwrap(); // the host's side of the input ends here
        serve_linked(half, Arc::new(Probe)).await;
        let mut written = String::new();
        tokio::io::AsyncReadExt::read_to_string(&mut host, &mut written)
            .await
            .unwrap();
        let replies: Vec<Value> = written
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .filter(|reply: &Value| reply.get("method").is_none())
            .collect();
        let ids: Vec<i64> = replies.iter().filter_map(|r| r["id"].as_i64()).collect();
        assert_eq!(ids.len(), 3, "{written}");
        assert_eq!(ids.last(), Some(&3)); // shutdown last
        let asked = replies.iter().find(|r| r["id"] == 2).unwrap();
        assert_eq!(asked["error"]["message"], "the host closed its input");
    }

    /// A half whose `initialize` takes a while and whose `probe/seen` tells what it set.
    #[derive(Default)]
    struct SlowStart(Arc<Mutex<String>>);

    impl Handler for SlowStart {
        fn call(
            &self,
            method: String,
            params: Value,
            _link: HostLink,
        ) -> BoxFuture<'static, Result<Value, Error>> {
            let set = Arc::clone(&self.0);
            Box::pin(async move {
                if method == "initialize" {
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                    *lock(&set) = params["workspace"].as_str().unwrap_or_default().to_owned();
                    return Ok(json!({}));
                }
                Ok(Value::from(lock(&set).clone()))
            })
        }
    }

    #[tokio::test]
    async fn a_request_right_behind_initialize_sees_what_initialize_set() {
        let (mut host, half) = tokio::io::duplex(1 << 16);
        let burst = "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"workspace\":\"w\"}}\n\
                     {\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"probe/seen\"}\n";
        host.write_all(burst.as_bytes()).await.unwrap();
        host.shutdown().await.unwrap();
        serve_linked(half, Arc::new(SlowStart::default())).await;
        let mut written = String::new();
        tokio::io::AsyncReadExt::read_to_string(&mut host, &mut written)
            .await
            .unwrap();
        let seen = written
            .lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap())
            .find(|r| r["id"] == 2);
        assert_eq!(seen.unwrap()["result"], "w", "{written}");
    }

    #[tokio::test]
    async fn shutdown_is_answered_after_the_running_requests_and_ends_the_half() {
        let mut host = HostEnd::start();
        host.send(json!({"jsonrpc": "2.0", "id": 1, "method": "probe/ask", "params": {}}))
            .await;
        let asked = host.next().await;
        host.send(json!({"jsonrpc": "2.0", "id": 2, "method": "shutdown"}))
            .await;
        host.send(json!({"jsonrpc": "2.0", "id": asked["id"], "result": 7}))
            .await;
        assert_eq!(host.next().await["id"], 1); // the running request first
        assert_eq!(
            host.next().await,
            json!({"jsonrpc": "2.0", "id": 2, "result": {}})
        );
        assert!(host.lines.next_line().await.unwrap().is_none()); // then the half ends
    }
}
