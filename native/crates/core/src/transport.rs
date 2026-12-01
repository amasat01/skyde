//! The interface every connection to a host machine implements: this Mac (`Local`) or an SSH
//! host. The kernel, files and terminal parts use only this trait, so each works on both kinds.
//!
//! Paths given to a transport are relative to the host's home folder unless absolute. Commands
//! are POSIX shell text; the caller quotes every value it puts into one.

use std::time::Duration;

use futures::future::BoxFuture;
use futures::stream::BoxStream;
use tokio::io::{AsyncRead, AsyncWrite};

use crate::error::Result;

/// How long `run` waits for a command before it fails.
pub const RUN_TIMEOUT: Duration = Duration::from_secs(30);

/// What a finished command left: its exit status (-1 when a signal ended it) and its output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOutput {
    /// The exit status.
    pub status: i32,
    /// Standard output as UTF-8 (invalid bytes replaced).
    pub stdout: String,
    /// Standard error as UTF-8 (invalid bytes replaced).
    pub stderr: String,
}

/// A readable byte stream of a child or a tunnel.
pub type Reader = Box<dyn AsyncRead + Send + Unpin>;
/// A writable byte stream of a child or a tunnel.
pub type Writer = Box<dyn AsyncWrite + Send + Unpin>;

/// A long-running command with its three pipes, the same for every transport.
pub struct Child {
    /// Its standard input (dropping it closes the pipe).
    pub stdin: Writer,
    /// Its standard output.
    pub stdout: Reader,
    /// Its standard error.
    pub stderr: Reader,
    /// Waiting for it and ending it.
    pub control: Box<dyn ChildControl>,
}

/// The lifetime controls of a [`Child`].
pub trait ChildControl: Send {
    /// Wait for the command to end; its exit status (-1 when a signal ended it).
    fn wait(&mut self) -> BoxFuture<'_, Result<i32>>;
    /// Ask the command to end (SIGTERM), so a program that cleans up on exit gets to;
    /// [`kill`](Self::kill) ends one that ignores it.
    fn terminate(&mut self) -> BoxFuture<'_, Result<()>>;
    /// End the command now.
    fn kill(&mut self) -> BoxFuture<'_, Result<()>>;
    /// The process id on this machine; `None` for a command on another host.
    fn pid(&self) -> Option<u32>;
}

/// A terminal session on a new PTY.
pub trait Pty: Send {
    /// The next output bytes; empty when the terminal ended. Cancel-safe: a read dropped before it
    /// finished loses no bytes (the terminal part selects between reading and its other inputs).
    fn read(&mut self) -> BoxFuture<'_, Result<Vec<u8>>>;
    /// Send keystrokes.
    fn write<'a>(&'a mut self, data: &'a [u8]) -> BoxFuture<'a, Result<()>>;
    /// Tell the program the window has a new size.
    fn resize(&mut self, cols: u16, rows: u16) -> BoxFuture<'_, Result<()>>;
    /// End the session and its program.
    fn close(&mut self) -> BoxFuture<'_, Result<()>>;
}

/// Called after each chunk of a transfer with (bytes sent, bytes in all).
pub type Progress<'a> = &'a (dyn Fn(u64, u64) + Send + Sync);

/// One connection to a host machine. Every method may be called concurrently.
pub trait Transport: Send + Sync {
    /// Run a shell command to completion, with `stdin` as its input when given; fails after
    /// `timeout`.
    fn run<'a>(
        &'a self,
        cmd: &'a str,
        stdin: Option<&'a str>,
        timeout: Duration,
    ) -> BoxFuture<'a, Result<RunOutput>>;

    /// Start a shell command in the home folder with all three pipes open.
    fn spawn<'a>(&'a self, cmd: &'a str) -> BoxFuture<'a, Result<Child>>;

    /// The stdout lines of a long-running command (newline stripped). The shell `exec`s the
    /// command, and dropping the stream ends it.
    fn stream_lines<'a>(
        &'a self,
        cmd: &'a str,
    ) -> BoxFuture<'a, Result<BoxStream<'static, String>>>;

    /// A local port that reaches `remote_port` on the host's loopback (the same port locally).
    fn forward(&self, remote_port: u16) -> BoxFuture<'_, Result<u16>>;

    /// One connected byte stream to 127.0.0.1:`remote_port` on the host.
    fn tunnel(&self, remote_port: u16) -> BoxFuture<'_, Result<(Reader, Writer)>>;

    /// Copy the host's file `remote` to `local` on this Mac, atomically, stamped with `mtime`
    /// (seconds since the epoch).
    fn get<'a>(
        &'a self,
        remote: &'a str,
        local: &'a std::path::Path,
        mtime: f64,
    ) -> BoxFuture<'a, Result<()>>;

    /// Install the local file at `remote`, byte for byte: written under a temporary name in
    /// the same folder and renamed into place, so a failure leaves the previous file; missing
    /// folders are created.
    fn send<'a>(
        &'a self,
        local: &'a std::path::Path,
        remote: &'a str,
        progress: Option<Progress<'a>>,
    ) -> BoxFuture<'a, Result<()>>;

    /// Start `cmd` on a new PTY of `cols` x `rows` with `TERM=xterm-256color`.
    fn pty<'a>(&'a self, cmd: &'a str, cols: u16, rows: u16)
    -> BoxFuture<'a, Result<Box<dyn Pty>>>;

    /// Close the connection; later calls fail.
    fn close(&self) -> BoxFuture<'_, Result<()>>;

    /// Resolves when the connection is lost (the host or the network dropped it), so the session
    /// learns of it at once; it never resolves for a connection that cannot be lost (this Mac).
    fn lost(&self) -> BoxFuture<'_, ()>;
}
