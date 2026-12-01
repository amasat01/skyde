//! A host over a scripted machine: a transport whose terminal behaves like a tmux attach (it
//! reads nothing before its first screen), served on a real socket with a page connected.
#![allow(clippy::unwrap_used, reason = "a broken fixture fails the test loudly")]
#![allow(dead_code, reason = "each test file uses part of the fixture")]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::future::BoxFuture;
use futures::stream::BoxStream;
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use skyde_core::error::{Error, Result};
use skyde_core::protocol::Target;
use skyde_core::shared::Connection;
use skyde_core::transport::{Child, Progress, Pty, Reader, RunOutput, Transport, Writer};
use skyde_core::{Config, Host, Registry};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

/// Output of a scripted terminal; `None` ends it.
pub type Chunk = Option<Vec<u8>>;

/// The error a broken terminal's read fails with.
pub const BREAK: &str = "the channel broke";

/// A terminal that drops what is typed before its first screen, as a tmux client does, and
/// echoes what is typed after it as `got:<text>`.
struct ScriptedPty {
    drawn: Arc<AtomicBool>,
    output: mpsc::UnboundedReceiver<Chunk>,
    feed: mpsc::UnboundedSender<Chunk>,
    log: Arc<Mutex<Vec<String>>>,
    broken: Arc<AtomicBool>,
}

impl Pty for ScriptedPty {
    fn read(&mut self) -> BoxFuture<'_, Result<Vec<u8>>> {
        Box::pin(async {
            let chunk = self.output.recv().await.flatten().unwrap_or_default();
            if self.broken.load(Ordering::Acquire) {
                return Err(Error::transport(BREAK));
            }
            Ok(chunk)
        })
    }
    fn write<'a>(&'a mut self, data: &'a [u8]) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            if self.drawn.load(Ordering::Acquire) {
                let text = String::from_utf8_lossy(data);
                self.feed
                    .send(Some(format!("got:{text}").into_bytes()))
                    .unwrap();
            }
            Ok(())
        })
    }
    fn resize(&mut self, cols: u16, rows: u16) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            self.log
                .lock()
                .unwrap()
                .push(format!("resize {cols}x{rows}"));
            Ok(())
        })
    }
    fn close(&mut self) -> BoxFuture<'_, Result<()>> {
        Box::pin(async {
            self.log.lock().unwrap().push("close".into());
            Ok(())
        })
    }
}

/// The scripted machine: what it was asked to run, and what its terminals did.
#[derive(Default)]
pub struct Scripted {
    pub commands: Mutex<Vec<String>>,
    pub log: Arc<Mutex<Vec<String>>>,
    /// The way to end or feed the newest terminal.
    pub newest: Mutex<Option<mpsc::UnboundedSender<Chunk>>>,
    /// While set, the next read of every terminal fails with [`BREAK`] instead of returning.
    pub broken: Arc<AtomicBool>,
}

fn refused<'a, T: Send + 'a>() -> BoxFuture<'a, Result<T>> {
    Box::pin(async { Err(Error::refused("not scripted")) })
}

impl Transport for Scripted {
    fn run<'a>(
        &'a self,
        cmd: &'a str,
        _: Option<&'a str>,
        _: Duration,
    ) -> BoxFuture<'a, Result<RunOutput>> {
        Box::pin(async move {
            self.commands.lock().unwrap().push(cmd.to_owned());
            Ok(RunOutput {
                status: 0,
                stdout: String::new(),
                stderr: String::new(),
            })
        })
    }
    fn spawn<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Result<Child>> {
        refused()
    }
    fn stream_lines<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Result<BoxStream<'static, String>>> {
        refused()
    }
    fn forward(&self, _: u16) -> BoxFuture<'_, Result<u16>> {
        refused()
    }
    fn tunnel(&self, _: u16) -> BoxFuture<'_, Result<(Reader, Writer)>> {
        refused()
    }
    fn get<'a>(&'a self, _: &'a str, _: &'a std::path::Path, _: f64) -> BoxFuture<'a, Result<()>> {
        refused()
    }
    fn send<'a>(
        &'a self,
        _: &'a std::path::Path,
        _: &'a str,
        _: Option<Progress<'a>>,
    ) -> BoxFuture<'a, Result<()>> {
        refused()
    }
    fn pty<'a>(&'a self, cmd: &'a str, _: u16, _: u16) -> BoxFuture<'a, Result<Box<dyn Pty>>> {
        Box::pin(async move {
            self.commands.lock().unwrap().push(cmd.to_owned());
            let (feed, output) = mpsc::unbounded_channel();
            let drawn = Arc::new(AtomicBool::new(false));
            let screen = (Arc::clone(&drawn), feed.clone());
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(150)).await;
                screen.0.store(true, Ordering::Release);
                screen.1.send(Some(b"screen".to_vec())).unwrap();
            });
            *self.newest.lock().unwrap() = Some(feed.clone());
            Ok(Box::new(ScriptedPty {
                drawn,
                output,
                feed,
                log: Arc::clone(&self.log),
                broken: Arc::clone(&self.broken),
            }) as Box<dyn Pty>)
        })
    }
    fn close(&self) -> BoxFuture<'_, Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn lost(&self) -> BoxFuture<'_, ()> {
        Box::pin(std::future::pending())
    }
}

/// A host with the ssh part registered, served on a socket, and one connected page.
pub struct Fixture {
    pub host: Arc<Host>,
    pub machine: Arc<Scripted>,
    pub connection: Connection,
    pub socket: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
}

impl Fixture {
    /// Serve a host and connect a page; with `connected`, the session is connected to the
    /// scripted machine (target `s1`, folder `/w`).
    pub async fn start(connected: bool) -> Self {
        let config = Config {
            frontend: std::env::temp_dir(),
            token: "tok".into(),
            state_dir: std::env::temp_dir(),
            deck: None,
            plugins: std::env::temp_dir(),
            share_bind: None,
            appearance: false,
            open_window: false,
            python: "python3".into(),
        };
        let mut registry = Registry::default();
        skyde_ssh::register(&mut registry, &config);
        let host = Host::new(config, registry);
        let machine = Arc::new(Scripted::default());
        let target: Target =
            serde_json::from_value(json!({"kind": "local", "session": "s1", "cwd": "/w"})).unwrap();
        let connection = Connection {
            target,
            transport: machine.clone(),
        };
        if connected {
            *host.connection.lock().unwrap() = Some(connection.clone());
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(skyde_core::server::serve(
            Arc::clone(&host),
            listener,
            std::future::pending(),
        ));
        let url = format!("ws://{address}/ws?token=tok");
        let (socket, _) = tokio_tungstenite::connect_async(url).await.unwrap();
        let mut fixture = Self {
            host,
            machine,
            connection,
            socket,
        };
        fixture.next("hello").await;
        fixture
    }

    /// Send the op message `op`.
    pub async fn op(&mut self, op: Value) {
        self.socket
            .send(Message::text(op.to_string()))
            .await
            .unwrap();
    }

    /// The next event named `ev` (others are skipped); fails after 10 s.
    pub async fn next(&mut self, ev: &str) -> Value {
        let wait = async {
            loop {
                if let Message::Text(text) = self.socket.next().await.unwrap().unwrap() {
                    let event: Value = serde_json::from_str(&text).unwrap();
                    if event["ev"] == ev {
                        return event;
                    }
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(10), wait)
            .await
            .unwrap_or_else(|_| panic!("no {ev} event within 10 s"))
    }

    /// Terminal output received until it contains `needle`.
    pub async fn see(&mut self, needle: &str) {
        let mut seen = String::new();
        while !seen.contains(needle) {
            let event = self.next("term_output").await;
            seen.push_str(event["data"].as_str().unwrap());
        }
    }
}
