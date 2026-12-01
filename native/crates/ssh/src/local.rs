//! The transport of this Mac: commands run in a shell whose home folder is the transport's
//! `home`, files are copied on disk, and a terminal is a PTY.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use futures::future::BoxFuture;
use futures::stream::BoxStream;
use rustix::process::{Pid, Signal};
use skyde_core::error::{Error, Result};
use skyde_core::transport::{
    Child, ChildControl, Progress, Pty, Reader, RunOutput, Transport, Writer,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

use crate::lines::line_stream;
use crate::pty::LocalPty;

/// Block size of a file transfer.
const TRANSFER_CHUNK: usize = 1 << 20;
/// Suffix of the temporary name a file is sent to before it is renamed into place.
const PART: &str = ".skydepart";
/// How long a command that was asked to end may take before it is killed.
pub(crate) const END_GRACE: Duration = Duration::from_secs(3);

/// This Mac as a host: `home` plays the host's home folder, the working folder of every command
/// and the base of every relative path.
pub struct Local {
    home: PathBuf,
    closed: AtomicBool,
}

impl Local {
    /// A transport whose home folder is `home` (a test plants a temporary one).
    #[must_use]
    pub fn new(home: PathBuf) -> Self {
        Self {
            home,
            closed: AtomicBool::new(false),
        }
    }

    /// The home folder of this transport.
    #[must_use]
    pub fn home(&self) -> &Path {
        &self.home
    }

    /// `sh -c cmd` in the home folder with `HOME` set to it, in a process group of its own so a
    /// timeout can end the command and everything it started.
    fn shell(&self, cmd: &str) -> Command {
        let mut command = Command::new("sh");
        command
            .arg("-c")
            .arg(cmd)
            .current_dir(&self.home)
            .env("HOME", &self.home)
            .process_group(0)
            .kill_on_drop(true);
        command
    }

    /// Fail when the transport was closed.
    fn ensure_open(&self) -> Result<()> {
        if self.closed.load(Ordering::Acquire) {
            return Err(Error::transport("the connection to this Mac is closed"));
        }
        Ok(())
    }

    /// Run `cmd` to its end. Leaving this future early (a timeout, the page left) ends the
    /// command's whole process group: a grandchild would keep the pipes open otherwise.
    async fn run_command(&self, cmd: &str, stdin: Option<&str>) -> Result<RunOutput> {
        let mut command = self.shell(cmd);
        command
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn()?;
        let mut group = GroupKill(child.id());
        let input = child.stdin.take();
        let feed = async {
            if let (Some(mut pipe), Some(text)) = (input, stdin) {
                // a command that exits without reading its input closes the pipe: not an error
                let _ = pipe.write_all(text.as_bytes()).await;
            }
        };
        let ((), output) = tokio::join!(feed, child.wait_with_output());
        group.0 = None;
        let output = output?;
        Ok(RunOutput {
            status: output.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }

    /// Copy `local` to `tmp` chunk by chunk, reporting progress, then rename it to `dest`.
    async fn copy_in(
        local: &Path,
        dest: &Path,
        tmp: &Path,
        progress: Option<Progress<'_>>,
    ) -> Result<()> {
        let total = tokio::fs::metadata(local).await?.len();
        let mut source = tokio::fs::File::open(local).await?;
        let mut target = tokio::fs::File::create(tmp).await?;
        let mut chunk = vec![0u8; TRANSFER_CHUNK];
        let mut sent = 0u64;
        loop {
            let read = source.read(&mut chunk).await?;
            if read == 0 {
                break;
            }
            target.write_all(&chunk[..read]).await?;
            sent += read as u64;
            if let Some(report) = progress {
                report(sent, total);
            }
        }
        target.flush().await?;
        tokio::fs::rename(tmp, dest).await?;
        Ok(())
    }
}

/// Ends the process group of `0` when dropped while still armed.
struct GroupKill(Option<u32>);

impl Drop for GroupKill {
    fn drop(&mut self) {
        if let Some(pid) = self.0 {
            signal(pid, Signal::KILL, true);
        }
    }
}

/// Send `signal` to process `pid`, or to the process group `pid` leads; one that is already gone
/// is fine.
pub(crate) fn signal(pid: u32, signal: Signal, group: bool) {
    let Some(pid) = i32::try_from(pid).ok().and_then(Pid::from_raw) else {
        return;
    };
    let _ = if group {
        rustix::process::kill_process_group(pid, signal)
    } else {
        rustix::process::kill_process(pid, signal)
    };
}

/// The lifetime controls of a command started by [`Local::spawn`].
struct LocalChild(tokio::process::Child);

impl ChildControl for LocalChild {
    fn wait(&mut self) -> BoxFuture<'_, Result<i32>> {
        Box::pin(async { Ok(self.0.wait().await?.code().unwrap_or(-1)) })
    }

    fn terminate(&mut self) -> BoxFuture<'_, Result<()>> {
        if let Some(pid) = self.0.id() {
            signal(pid, Signal::TERM, false);
        }
        Box::pin(async { Ok(()) })
    }

    fn kill(&mut self) -> BoxFuture<'_, Result<()>> {
        Box::pin(async { Ok(self.0.kill().await?) })
    }

    fn pid(&self) -> Option<u32> {
        self.0.id()
    }
}

/// The running command of [`Local::stream_lines`]: dropping it asks the command to end (SIGTERM,
/// so a program that cleans up on exit gets to) and kills it when it ignores that for a while.
struct Terminating(Option<tokio::process::Child>);

impl Drop for Terminating {
    fn drop(&mut self) {
        let Some(mut child) = self.0.take() else {
            return;
        };
        if let Some(pid) = child.id() {
            signal(pid, Signal::TERM, false);
        }
        // without a runtime (the host is stopping) `kill_on_drop` ends it at once instead
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                if tokio::time::timeout(END_GRACE, child.wait()).await.is_err() {
                    let _ = child.kill().await;
                }
            });
        }
    }
}

/// Mark `path` as last changed at `mtime` seconds since the epoch.
pub(crate) async fn stamp(path: &Path, mtime: f64) -> Result<()> {
    let when = Duration::try_from_secs_f64(mtime)
        .map_err(|_| Error::refused(format!("not a file time: {mtime}")))?;
    let file = tokio::fs::File::options()
        .write(true)
        .open(path)
        .await?
        .into_std()
        .await;
    let times = std::fs::FileTimes::new()
        .set_accessed(SystemTime::UNIX_EPOCH + when)
        .set_modified(SystemTime::UNIX_EPOCH + when);
    tokio::task::spawn_blocking(move || file.set_times(times))
        .await
        .map_err(std::io::Error::other)??;
    Ok(())
}

impl Transport for Local {
    fn run<'a>(
        &'a self,
        cmd: &'a str,
        stdin: Option<&'a str>,
        timeout: Duration,
    ) -> BoxFuture<'a, Result<RunOutput>> {
        Box::pin(async move {
            self.ensure_open()?;
            tokio::time::timeout(timeout, self.run_command(cmd, stdin))
                .await
                .unwrap_or_else(|_| {
                    Err(Error::transport(format!(
                        "command timed out after {} s: {}",
                        timeout.as_secs(),
                        cmd.chars().take(60).collect::<String>()
                    )))
                })
        })
    }

    fn spawn<'a>(&'a self, cmd: &'a str) -> BoxFuture<'a, Result<Child>> {
        Box::pin(async move {
            self.ensure_open()?;
            let mut command = self.shell(cmd);
            command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let mut child = command.spawn()?;
            let pipes = (child.stdin.take(), child.stdout.take(), child.stderr.take());
            let (Some(stdin), Some(stdout), Some(stderr)) = pipes else {
                return Err(Error::transport("the command's pipes did not open"));
            };
            Ok(Child {
                stdin: Box::new(stdin) as Writer,
                stdout: Box::new(stdout) as Reader,
                stderr: Box::new(stderr) as Reader,
                control: Box::new(LocalChild(child)),
            })
        })
    }

    fn stream_lines<'a>(
        &'a self,
        cmd: &'a str,
    ) -> BoxFuture<'a, Result<BoxStream<'static, String>>> {
        Box::pin(async move {
            self.ensure_open()?;
            // `exec` makes the shell become the command, so ending it ends the real process
            let mut command = self.shell(&format!("exec {cmd}"));
            command
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            let mut child = command.spawn()?;
            let stdout = child
                .stdout
                .take()
                .ok_or_else(|| Error::transport("the command's output did not open"))?;
            Ok(line_stream(stdout, Terminating(Some(child))))
        })
    }

    fn forward(&self, remote_port: u16) -> BoxFuture<'_, Result<u16>> {
        Box::pin(async move {
            self.ensure_open()?;
            Ok(remote_port)
        })
    }

    fn tunnel(&self, remote_port: u16) -> BoxFuture<'_, Result<(Reader, Writer)>> {
        Box::pin(async move {
            self.ensure_open()?;
            let socket = tokio::net::TcpStream::connect(("127.0.0.1", remote_port)).await?;
            let (read, write) = socket.into_split();
            Ok((Box::new(read) as Reader, Box::new(write) as Writer))
        })
    }

    fn get<'a>(
        &'a self,
        remote: &'a str,
        local: &'a Path,
        mtime: f64,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            self.ensure_open()?;
            let mut part = local.as_os_str().to_owned();
            part.push(".part");
            let part = PathBuf::from(part);
            let copied = async {
                tokio::fs::copy(self.home.join(remote), &part).await?;
                stamp(&part, mtime).await?;
                tokio::fs::rename(&part, local).await?;
                Ok(())
            }
            .await;
            if copied.is_err() {
                let _ = tokio::fs::remove_file(&part).await;
            }
            copied
        })
    }

    fn send<'a>(
        &'a self,
        local: &'a Path,
        remote: &'a str,
        progress: Option<Progress<'a>>,
    ) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            self.ensure_open()?;
            let dest = self.home.join(remote);
            let (Some(folder), Some(name)) = (dest.parent(), dest.file_name()) else {
                return Err(Error::refused(format!(
                    "not a file path on the host: {remote}"
                )));
            };
            let tmp = folder.join(format!(".{}{PART}", name.to_string_lossy()));
            tokio::fs::create_dir_all(folder).await?;
            let sent = Self::copy_in(local, &dest, &tmp, progress).await;
            if sent.is_err() {
                let _ = tokio::fs::remove_file(&tmp).await;
            }
            sent
        })
    }

    fn pty<'a>(
        &'a self,
        cmd: &'a str,
        cols: u16,
        rows: u16,
    ) -> BoxFuture<'a, Result<Box<dyn Pty>>> {
        Box::pin(async move {
            self.ensure_open()?;
            Ok(Box::new(LocalPty::start(cmd, cols, rows, &self.home)?) as Box<dyn Pty>)
        })
    }

    fn close(&self) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            self.closed.store(true, Ordering::Release);
            Ok(())
        })
    }

    /// This Mac's connection cannot be lost.
    fn lost(&self) -> BoxFuture<'_, ()> {
        Box::pin(std::future::pending())
    }
}
