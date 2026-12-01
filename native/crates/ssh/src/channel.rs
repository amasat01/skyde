//! A command on one SSH channel: its pipes, its exit status and the way to end it. The same
//! pieces serve a plain command ([`Child`](skyde_core::transport::Child)), a line stream and a
//! terminal.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use futures::future::BoxFuture;
use russh::client::{Handle, Msg};
use russh::{ChannelMsg, ChannelWriteHalf, Sig};
use skyde_core::error::{Error, Result};
use skyde_core::transport::{ChildControl, Pty, Reader, Writer};
use tokio::io::{AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream};
use tokio::sync::watch;

use crate::ssh::Client;

/// Bytes buffered between the channel's task and the reader of a pipe.
const PIPE_BUFFER: usize = 1 << 16;
/// Bytes read from a terminal at once.
const READ_CHUNK: usize = 1 << 16;
/// The terminal type a remote terminal asks for.
const TERM: &str = "xterm-256color";

fn failed(what: &str, error: &impl std::fmt::Display) -> Error {
    Error::transport(format!("{what}: {error}"))
}

/// The writing end of a channel: closing it (dropping it) ends the command's input.
pub(crate) struct Input {
    writer: Pin<Box<dyn AsyncWrite + Send>>,
    half: Arc<ChannelWriteHalf<Msg>>,
    /// Resolves once the command has ended. A write that is waiting for room in a channel that
    /// closed under it would wait forever: it fails instead, as a write to a pipe nobody reads
    /// does.
    ended: Pin<Box<dyn Future<Output = ()> + Send>>,
}

impl AsyncWrite for Input {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        if self.ended.as_mut().poll(cx).is_ready() {
            return Poll::Ready(Err(std::io::ErrorKind::BrokenPipe.into()));
        }
        self.writer.as_mut().poll_write(cx, data)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        if self.ended.as_mut().poll(cx).is_ready() {
            return Poll::Ready(Err(std::io::ErrorKind::BrokenPipe.into()));
        }
        self.writer.as_mut().poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        self.writer.as_mut().poll_shutdown(cx)
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        let half = Arc::clone(&self.half);
        // without a runtime the whole connection is going away: nothing is left to end
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                // a channel that is already closed has ended its input
                let _ = half.eof().await;
            });
        }
    }
}

/// A command started on a channel.
pub(crate) struct Started {
    pub stdin: Input,
    pub stdout: DuplexStream,
    pub stderr: DuplexStream,
    pub control: RemoteChild,
}

/// Run `command` on a new channel, on a terminal of `size` (columns, rows) when given. With a
/// terminal the command's stderr arrives on `stdout`, as it does on a real terminal.
pub(crate) async fn start(
    handle: &Handle<Client>,
    command: &str,
    size: Option<(u16, u16)>,
) -> Result<Started> {
    let channel = handle
        .channel_open_session()
        .await
        .map_err(|e| failed("cannot open a channel", &e))?;
    if let Some((cols, rows)) = size {
        channel
            .request_pty(false, TERM, u32::from(cols), u32::from(rows), 0, 0, &[])
            .await
            .map_err(|e| failed("cannot get a terminal", &e))?;
    }
    channel
        .exec(true, command)
        .await
        .map_err(|e| failed("cannot run the command", &e))?;
    let (mut reading, writing) = channel.split();
    let half = Arc::new(writing);
    let (out_end, stdout) = tokio::io::duplex(PIPE_BUFFER);
    let (err_end, stderr) = tokio::io::duplex(PIPE_BUFFER);
    let (status_tx, status) = watch::channel(None);
    let merge = size.is_some();
    tokio::spawn(async move {
        let (mut out, mut err) = (out_end, err_end);
        let mut code = -1;
        while let Some(message) = reading.wait().await {
            // a reader that went away must not stop the channel from being drained
            match message {
                ChannelMsg::Data { data } => {
                    let _ = out.write_all(&data).await;
                }
                ChannelMsg::ExtendedData { data, .. } if merge => {
                    let _ = out.write_all(&data).await;
                }
                ChannelMsg::ExtendedData { data, .. } => {
                    let _ = err.write_all(&data).await;
                }
                ChannelMsg::ExitStatus { exit_status } => {
                    code = i32::try_from(exit_status).unwrap_or(-1);
                }
                _ => {}
            }
        }
        let _ = status_tx.send(Some(code));
    });
    let stdin = Input {
        writer: Box::pin(half.make_writer()),
        half: Arc::clone(&half),
        ended: Box::pin({
            let mut status = status.clone();
            async move {
                let _ = status.wait_for(Option::is_some).await;
            }
        }),
    };
    Ok(Started {
        stdin,
        stdout,
        stderr,
        control: RemoteChild { half, status },
    })
}

/// The lifetime controls of a command on a channel.
pub(crate) struct RemoteChild {
    half: Arc<ChannelWriteHalf<Msg>>,
    status: watch::Receiver<Option<i32>>,
}

impl RemoteChild {
    /// The exit status once the channel has ended (-1 when a signal or the connection ended it).
    pub(crate) async fn finished(&mut self) -> i32 {
        match self.status.wait_for(Option::is_some).await {
            Ok(code) => code.unwrap_or(-1),
            Err(_) => -1,
        }
    }

    /// Ask the command to end: SIGTERM, then the channel closes.
    pub(crate) async fn end(&self) {
        // a command or a connection that is already gone has ended
        let _ = self.half.signal(Sig::TERM).await;
        let _ = self.half.close().await;
    }

    /// [`end`](Self::end) without waiting, for a `Drop`; with no runtime the connection is going
    /// away and the command with it.
    pub(crate) fn end_soon(&self) {
        let half = Arc::clone(&self.half);
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                let _ = half.signal(Sig::TERM).await;
                let _ = half.close().await;
            });
        }
    }
}

impl ChildControl for RemoteChild {
    fn wait(&mut self) -> BoxFuture<'_, Result<i32>> {
        Box::pin(async { Ok(self.finished().await) })
    }

    fn terminate(&mut self) -> BoxFuture<'_, Result<()>> {
        Box::pin(async {
            self.half
                .signal(Sig::TERM)
                .await
                .map_err(|e| failed("cannot signal the command", &e))
        })
    }

    fn kill(&mut self) -> BoxFuture<'_, Result<()>> {
        Box::pin(async {
            self.half
                .close()
                .await
                .map_err(|e| failed("cannot close the channel", &e))
        })
    }

    fn pid(&self) -> Option<u32> {
        None
    }
}

/// A terminal on a remote host.
pub(crate) struct RemotePty {
    output: Reader,
    input: Writer,
    half: Arc<ChannelWriteHalf<Msg>>,
}

impl RemotePty {
    /// Run `command` on a terminal of `cols` x `rows`.
    pub(crate) async fn open(
        handle: &Handle<Client>,
        command: &str,
        cols: u16,
        rows: u16,
    ) -> Result<Self> {
        let started = start(handle, command, Some((cols, rows))).await?;
        let half = Arc::clone(&started.control.half);
        Ok(Self {
            output: Box::new(started.stdout),
            input: Box::new(started.stdin),
            half,
        })
    }
}

impl Pty for RemotePty {
    fn read(&mut self) -> BoxFuture<'_, Result<Vec<u8>>> {
        Box::pin(async {
            let mut chunk = vec![0u8; READ_CHUNK];
            let read = self.output.read(&mut chunk).await?;
            chunk.truncate(read);
            Ok(chunk)
        })
    }

    fn write<'a>(&'a mut self, data: &'a [u8]) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move { Ok(self.input.write_all(data).await?) })
    }

    fn resize(&mut self, cols: u16, rows: u16) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            self.half
                .window_change(u32::from(cols), u32::from(rows), 0, 0)
                .await
                .map_err(|e| failed("cannot resize the terminal", &e))
        })
    }

    fn close(&mut self) -> BoxFuture<'_, Result<()>> {
        Box::pin(async {
            // closing the channel hangs the remote program up (a tmux client detaches)
            let _ = self.half.close().await;
            Ok(())
        })
    }
}
