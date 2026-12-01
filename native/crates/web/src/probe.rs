//! Test support for the share listener: a minimal WebSocket client over any byte stream, and the
//! page-folder files the share pages are built from.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures::future::BoxFuture;
use futures::stream::BoxStream;
use skyde_core::error::{Error, Result};
use skyde_core::transport::{Child, Progress, Pty, Reader, RunOutput, Transport, Writer};
use skyde_core::{Config, Host, Registry};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Seconds a test waits for the server before it calls the answer missing.
const WAIT: Duration = Duration::from_secs(10);

/// Ask `stream` to become a WebSocket on `/ws` as `host`; `extra` is more header lines, each
/// ended by CRLF. The answer's status line.
///
/// # Panics
/// The stream fails or closes before the answer.
pub async fn upgrade<S>(stream: &mut S, host: &str, extra: &str) -> String
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let request = format!(
        "GET /ws HTTP/1.1\r\nHost: {host}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\
         Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n{extra}\r\n"
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    // read byte by byte: whatever follows the answer belongs to the frames
    let mut answer = Vec::new();
    while !answer.ends_with(b"\r\n\r\n") {
        answer.push(stream.read_u8().await.unwrap());
    }
    let text = String::from_utf8(answer).unwrap();
    text.lines().next().unwrap_or_default().to_owned()
}

/// Send `text` as one masked text frame (a client must mask; the key is all zeros, which leaves
/// the bytes as they are).
///
/// # Panics
/// The text is 126 bytes or longer (no extended length is written) or the stream fails.
pub async fn send_text<S: AsyncWrite + Unpin>(stream: &mut S, text: &str) {
    let length = u8::try_from(text.len()).ok().filter(|n| *n < 126).unwrap();
    let mut frame = vec![0x81, 0x80 | length, 0, 0, 0, 0];
    frame.extend_from_slice(text.as_bytes());
    stream.write_all(&frame).await.unwrap();
}

/// The next frame the server sends: its opcode and payload (a server never masks).
///
/// # Panics
/// Nothing arrives in time, or the frame uses a 64-bit length.
pub async fn read_frame<S: AsyncRead + Unpin>(stream: &mut S) -> (u8, Vec<u8>) {
    tokio::time::timeout(WAIT, async {
        let mut head = [0u8; 2];
        stream.read_exact(&mut head).await.unwrap();
        let length = match head[1] & 0x7f {
            126 => usize::from(stream.read_u16().await.unwrap()),
            127 => unreachable!("the share sends no frame of 64 KiB or more"),
            short => usize::from(short),
        };
        let mut payload = vec![0u8; length];
        stream.read_exact(&mut payload).await.unwrap();
        (head[0] & 0x0f, payload)
    })
    .await
    .expect("the server sent no frame in time")
}

/// The close code of the next frame, which must be a close frame.
///
/// # Panics
/// The next frame is not a close frame, or nothing arrives.
pub async fn close_code<S: AsyncRead + Unpin>(stream: &mut S) -> u16 {
    let (opcode, payload) = read_frame(stream).await;
    assert_eq!(opcode, 8, "a close frame was expected");
    u16::from_be_bytes([payload[0], payload[1]])
}

/// The page-folder files `pages::load` reads, with a one-line token block in `chrome.css` (the
/// text before `[hidden]` is what the share keeps of it).
///
/// # Panics
/// The folder cannot be written.
pub fn write_frontend(frontend: &Path) {
    std::fs::create_dir_all(frontend.join("vendor")).unwrap();
    let files = [
        ("chrome.css", ":root{--chrome:1}\n[hidden]{display:none}\n"),
        ("renderers.css", ".renderers{x:y}\n"),
        ("look.js", ""),
        ("colour.js", ""),
        ("vendor/material-colors.js", ""),
    ];
    for (name, text) in files {
        std::fs::write(frontend.join(name), text).unwrap();
    }
}

/// A host with no parts, its paths all inside `folder`.
pub fn host(folder: &Path) -> Arc<Host> {
    let config = Config {
        frontend: folder.join("frontend"),
        token: "t".into(),
        state_dir: folder.into(),
        deck: None,
        plugins: folder.into(),
        share_bind: None,
        appearance: false,
        open_window: false,
        python: "python3".into(),
    };
    Host::new(config, Registry::default())
}

/// The transport of a remote machine whose only reachable thing is a web app that answers every
/// request with `hello`. It records the ports asked of its `tunnel` and counts its `forward`
/// calls (the method that opens a local listener); every other method is out of the web path.
#[derive(Default)]
pub struct Tunnelled {
    tunnelled: Mutex<Vec<u16>>,
    forwards: AtomicUsize,
}

impl Tunnelled {
    /// The ports a tunnel was opened to, in order.
    pub fn tunnelled(&self) -> Vec<u16> {
        self.tunnelled
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// How many times a local listener was asked for.
    pub fn forwards(&self) -> usize {
        self.forwards.load(Ordering::Relaxed)
    }
}

impl Transport for Tunnelled {
    fn forward(&self, _remote_port: u16) -> BoxFuture<'_, Result<u16>> {
        self.forwards.fetch_add(1, Ordering::Relaxed);
        Box::pin(async {
            Err(Error::refused(
                "a web forward must not open a local listener",
            ))
        })
    }

    fn tunnel(&self, remote_port: u16) -> BoxFuture<'_, Result<(Reader, Writer)>> {
        self.tunnelled
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(remote_port);
        Box::pin(async {
            let (ours, theirs) = tokio::io::duplex(1 << 16);
            tokio::spawn(async move {
                let (mut from_page, mut to_page) = tokio::io::split(theirs);
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    let Ok(byte) = from_page.read_u8().await else {
                        return;
                    };
                    request.push(byte);
                }
                let answer =
                    "HTTP/1.1 200 OK\r\ncontent-length: 5\r\nconnection: close\r\n\r\nhello";
                // the page may already be gone: nobody to answer
                let _ = to_page.write_all(answer.as_bytes()).await;
            });
            let (reader, writer) = tokio::io::split(ours);
            Ok((Box::new(reader) as Reader, Box::new(writer) as Writer))
        })
    }

    fn run<'a>(
        &'a self,
        _: &'a str,
        _: Option<&'a str>,
        _: Duration,
    ) -> BoxFuture<'a, Result<RunOutput>> {
        unreachable!("a web forward runs no command")
    }

    fn spawn<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Result<Child>> {
        unreachable!("a web forward starts no process")
    }

    fn stream_lines<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Result<BoxStream<'static, String>>> {
        unreachable!("a web forward reads no command output")
    }

    fn get<'a>(&'a self, _: &'a str, _: &'a Path, _: f64) -> BoxFuture<'a, Result<()>> {
        unreachable!("a web forward copies no file")
    }

    fn send<'a>(
        &'a self,
        _: &'a Path,
        _: &'a str,
        _: Option<Progress<'a>>,
    ) -> BoxFuture<'a, Result<()>> {
        unreachable!("a web forward copies no file")
    }

    fn pty<'a>(&'a self, _: &'a str, _: u16, _: u16) -> BoxFuture<'a, Result<Box<dyn Pty>>> {
        unreachable!("a web forward opens no terminal")
    }

    fn close(&self) -> BoxFuture<'_, Result<()>> {
        unreachable!("a web forward does not close the connection")
    }

    fn lost(&self) -> BoxFuture<'_, ()> {
        Box::pin(std::future::pending())
    }
}
