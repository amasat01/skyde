//! A terminal on this Mac: a program on a PTY, read through a thread that feeds an async channel.

use std::io::{Read, Write};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures::future::BoxFuture;
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use rustix::process::Signal;
use skyde_core::error::{Error, Result};
use skyde_core::transport::Pty;
use tokio::sync::mpsc;

use crate::local::{END_GRACE, signal};

/// Bytes read from the terminal at once.
const READ_CHUNK: usize = 1 << 16;
/// Chunks held between the reading thread and the consumer before the thread waits.
const READ_BACKLOG: usize = 64;
/// How often a closing terminal looks whether its program has ended.
const REAP_POLL: Duration = Duration::from_millis(20);

type Keyboard = Arc<Mutex<Option<Box<dyn Write + Send>>>>;

/// A program running on a new PTY of this Mac.
pub struct LocalPty {
    master: Option<Box<dyn MasterPty + Send>>,
    keyboard: Keyboard,
    output: mpsc::Receiver<Vec<u8>>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
}

fn failed(what: &str, error: &impl std::fmt::Display) -> Error {
    Error::transport(format!("cannot start the terminal ({what}): {error}"))
}

impl LocalPty {
    /// Start `cmd` (shell text) in `home` on a PTY of `cols` x `rows`, with `TERM=xterm-256color`.
    ///
    /// # Errors
    /// The PTY or the program could not be started.
    pub fn start(cmd: &str, cols: u16, rows: u16, home: &Path) -> Result<Self> {
        let size = PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        };
        let pair = native_pty_system()
            .openpty(size)
            .map_err(|error| failed("open", &error))?;
        let mut program = CommandBuilder::new("sh");
        program.args(["-c", &format!("exec {cmd}")]);
        program.cwd(home);
        program.env("HOME", home);
        program.env("TERM", "xterm-256color");
        let child = pair
            .slave
            .spawn_command(program)
            .map_err(|error| failed("run", &error))?;
        drop(pair.slave);
        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|error| failed("read", &error))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|error| failed("write", &error))?;
        let (sender, output) = mpsc::channel(READ_BACKLOG);
        // a blocking read cannot be awaited: this thread ends at the program's end (EOF or EIO)
        // or when the consumer is gone
        std::thread::spawn(move || {
            let mut chunk = vec![0u8; READ_CHUNK];
            while let Ok(read @ 1..) = reader.read(&mut chunk) {
                if sender.blocking_send(chunk[..read].to_vec()).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            master: Some(pair.master),
            keyboard: Arc::new(Mutex::new(Some(writer))),
            output,
            child,
        })
    }

    /// Wait up to `grace` for the program to end; true when it did.
    async fn ended_within(&mut self, grace: Duration) -> bool {
        let deadline = tokio::time::Instant::now() + grace;
        loop {
            match self.child.try_wait() {
                Ok(None) => {}
                Ok(Some(_)) | Err(_) => return true,
            }
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(REAP_POLL).await;
        }
    }
}

impl Pty for LocalPty {
    fn read(&mut self) -> BoxFuture<'_, Result<Vec<u8>>> {
        Box::pin(async { Ok(self.output.recv().await.unwrap_or_default()) })
    }

    fn write<'a>(&'a mut self, data: &'a [u8]) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let keyboard = Arc::clone(&self.keyboard);
            let data = data.to_vec();
            // the terminal's input buffer can be full: wait for room off the async threads
            tokio::task::spawn_blocking(move || -> std::io::Result<()> {
                let mut guard = keyboard.lock().unwrap_or_else(PoisonError::into_inner);
                let writer = guard
                    .as_mut()
                    .ok_or_else(|| std::io::Error::other("the terminal is closed"))?;
                writer.write_all(&data)?;
                writer.flush()
            })
            .await
            .map_err(std::io::Error::other)??;
            Ok(())
        })
    }

    fn resize(&mut self, cols: u16, rows: u16) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            let master = self
                .master
                .as_ref()
                .ok_or_else(|| Error::transport("the terminal is closed"))?;
            master
                .resize(PtySize {
                    rows,
                    cols,
                    pixel_width: 0,
                    pixel_height: 0,
                })
                .map_err(|error| Error::transport(format!("cannot resize the terminal: {error}")))
        })
    }

    fn close(&mut self) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            self.output.close();
            self.keyboard
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            self.master.take();
            if let Some(pid) = self.child.process_id() {
                // the hang-up a closed terminal gives (a tmux client detaches on it)
                signal(pid, Signal::HUP, false);
                if !self.ended_within(END_GRACE).await {
                    signal(pid, Signal::KILL, false);
                    self.ended_within(END_GRACE).await;
                }
            }
            Ok(())
        })
    }
}
