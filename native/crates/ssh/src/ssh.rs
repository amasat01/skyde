//! The transport of an SSH host: one russh connection, every command on a channel of its own.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures::future::BoxFuture;
use futures::stream::BoxStream;
use russh::Disconnect;
use russh::client::{self, DisconnectReason, Handle};
use russh::keys::{PublicKeyOrCertificate, check_known_hosts_path};
use skyde_core::error::{Error, Result};
use skyde_core::shell::quote;
use skyde_core::transport::{Child, Progress, Pty, Reader, RunOutput, Transport, Writer};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::auth::{self, Asker};
use crate::channel::{self, Input, RemoteChild, RemotePty, Started};
use crate::lines::line_stream;
use crate::local::stamp;
use crate::sshconfig::Settings;

/// Time between keepalives of an idle connection: with [`KEEPALIVE_MISSES`] it makes a dead link
/// visible within about a minute.
const KEEPALIVE: Duration = Duration::from_secs(15);
/// Unanswered keepalives that end the connection.
const KEEPALIVE_MISSES: usize = 3;
/// How long the connection may take to be made.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a forwarded port of the host may take to start listening, and how often it is tried.
const PORT_TIMEOUT: Duration = Duration::from_secs(30);
const PORT_POLL: Duration = Duration::from_millis(100);
/// How long a housekeeping command (`mkdir`, `mv`) of a transfer may take.
const HOUSEKEEPING: Duration = Duration::from_secs(30);
/// Block size of a file transfer.
const TRANSFER_CHUNK: usize = 1 << 20;
/// Suffix of the temporary name a file is sent to before it is renamed into place.
const PART: &str = ".skydepart";

/// The connection's callbacks: the host's key must already be trusted, and the end of the
/// connection is announced on `gone`.
pub(crate) struct Client {
    host: String,
    port: u16,
    known_hosts: PathBuf,
    untrusted: Arc<AtomicBool>,
    gone: watch::Sender<bool>,
}

impl client::Handler for Client {
    type Error = russh::Error;

    fn check_server_key(
        &mut self,
        offered: &PublicKeyOrCertificate,
    ) -> impl Future<Output = std::result::Result<bool, Self::Error>> + Send {
        let trusted = match offered {
            PublicKeyOrCertificate::PublicKey { key, .. } => {
                check_known_hosts_path(&self.host, self.port, key, &self.known_hosts)
                    .is_ok_and(|known| known)
            }
            PublicKeyOrCertificate::Certificate(_) => false,
        };
        self.untrusted.store(!trusted, Ordering::Release);
        std::future::ready(Ok(trusted))
    }

    fn disconnected(
        &mut self,
        reason: DisconnectReason<Self::Error>,
    ) -> impl Future<Output = std::result::Result<(), Self::Error>> + Send {
        self.gone.send_replace(true);
        std::future::ready(match reason {
            DisconnectReason::ReceivedDisconnect(_) => Ok(()),
            DisconnectReason::Error(error) => Err(error),
        })
    }
}

/// An open connection to an SSH host.
pub struct Ssh {
    handle: Arc<Handle<Client>>,
    gone: watch::Receiver<bool>,
    forwards: Mutex<Vec<JoinHandle<()>>>,
}

fn failed(what: &str, error: &impl std::fmt::Display) -> Error {
    Error::transport(format!("{what}: {error}"))
}

impl Ssh {
    /// Connect to the host `settings` names as `alias` and log in.
    ///
    /// # Errors
    /// The host cannot be reached (a retry may help), its key is not trusted or every login
    /// method was refused (fatal: a retry cannot help).
    pub async fn connect(alias: &str, settings: &Settings, asker: &Asker) -> Result<Arc<Self>> {
        let (gone_tx, gone) = watch::channel(false);
        let untrusted = Arc::new(AtomicBool::new(false));
        let config = Arc::new(client::Config {
            inactivity_timeout: None,
            keepalive_interval: Some(KEEPALIVE),
            keepalive_max: KEEPALIVE_MISSES,
            ..client::Config::default()
        });
        let handler = Client {
            host: settings.hostname.clone(),
            port: settings.port,
            known_hosts: settings.known_hosts.clone(),
            untrusted: Arc::clone(&untrusted),
            gone: gone_tx,
        };
        let address = (settings.hostname.as_str(), settings.port);
        let connecting = client::connect(config, address, handler);
        let mut handle = match tokio::time::timeout(CONNECT_TIMEOUT, connecting).await {
            Ok(Ok(handle)) => handle,
            Ok(Err(_)) if untrusted.load(Ordering::Acquire) => {
                return Err(Error::fatal(format!(
                    "host key of {alias} is not trusted: connect once with ssh from a terminal"
                )));
            }
            Ok(Err(error)) => return Err(failed(&format!("cannot connect to {alias}"), &error)),
            Err(_) => {
                return Err(Error::transport(format!(
                    "cannot connect to {alias}: timed out"
                )));
            }
        };
        auth::login(&mut handle, settings, alias, asker).await?;
        Ok(Arc::new(Self {
            handle: Arc::new(handle),
            gone,
            forwards: Mutex::default(),
        }))
    }

    /// Wait until the host's loopback port accepts a connection. A local port that forwards to
    /// a port nobody listens on yet would accept and then reset its peers, and a `ZeroMQ` socket
    /// does not reconnect after that.
    async fn wait_for_port(&self, port: u16) -> Result<()> {
        let end = tokio::time::Instant::now() + PORT_TIMEOUT;
        loop {
            let probe =
                self.handle
                    .channel_open_direct_tcpip("127.0.0.1", u32::from(port), "127.0.0.1", 0);
            match probe.await {
                Ok(channel) => {
                    // only the answer mattered
                    let _ = channel.close().await;
                    return Ok(());
                }
                Err(russh::Error::ChannelOpenFailure(_)) if tokio::time::Instant::now() < end => {
                    tokio::time::sleep(PORT_POLL).await;
                }
                Err(error) => {
                    return Err(failed(
                        &format!("nothing listens on port {port} of the host"),
                        &error,
                    ));
                }
            }
        }
    }

    /// A command on a channel of its own.
    async fn start(&self, command: &str) -> Result<Started> {
        channel::start(&self.handle, command, None).await
    }

    /// Copy the local file to the host's `tmp` through `cat`, reporting progress; the exit
    /// status and what the command said on stderr.
    async fn stream_to(
        &self,
        local: &Path,
        tmp: &str,
        progress: Option<Progress<'_>>,
    ) -> Result<(i32, String)> {
        let total = tokio::fs::metadata(local).await?.len();
        let mut source = tokio::fs::File::open(local).await?;
        let started = self.start(&format!("cat > {}", quote(tmp))).await?;
        let (mut stdin, mut stderr, mut control) = (started.stdin, started.stderr, started.control);
        let mut chunk = vec![0u8; TRANSFER_CHUNK];
        let mut sent = 0u64;
        loop {
            let read = source.read(&mut chunk).await?;
            if read == 0 {
                break;
            }
            stdin.write_all(&chunk[..read]).await?;
            sent += read as u64;
            if let Some(report) = progress {
                report(sent, total);
            }
        }
        drop(stdin);
        let mut said = Vec::new();
        let (_, status) = tokio::join!(stderr.read_to_end(&mut said), control.finished());
        Ok((status, String::from_utf8_lossy(&said).into_owned()))
    }
}

impl Transport for Ssh {
    fn run<'a>(
        &'a self,
        cmd: &'a str,
        stdin: Option<&'a str>,
        timeout: Duration,
    ) -> BoxFuture<'a, Result<RunOutput>> {
        Box::pin(async move {
            let started = self.start(cmd).await?;
            let (mut input, mut stdout, mut stderr) =
                (started.stdin, started.stdout, started.stderr);
            let mut control = started.control;
            let work = async {
                if let Some(text) = stdin {
                    // a command that exits without reading its input is not an error
                    let _ = input.write_all(text.as_bytes()).await;
                }
                drop(input);
                let (mut out, mut err) = (Vec::new(), Vec::new());
                let (_, _, status) = tokio::join!(
                    stdout.read_to_end(&mut out),
                    stderr.read_to_end(&mut err),
                    control.finished()
                );
                RunOutput {
                    status,
                    stdout: String::from_utf8_lossy(&out).into_owned(),
                    stderr: String::from_utf8_lossy(&err).into_owned(),
                }
            };
            if let Ok(output) = tokio::time::timeout(timeout, work).await {
                return Ok(output);
            }
            control.end().await;
            Err(Error::transport(format!(
                "command timed out after {} s: {}",
                timeout.as_secs(),
                cmd.chars().take(60).collect::<String>()
            )))
        })
    }

    fn spawn<'a>(&'a self, cmd: &'a str) -> BoxFuture<'a, Result<Child>> {
        Box::pin(async move {
            let started = self.start(cmd).await?;
            Ok(Child {
                stdin: Box::new(started.stdin) as Writer,
                stdout: Box::new(started.stdout) as Reader,
                stderr: Box::new(started.stderr) as Reader,
                control: Box::new(started.control),
            })
        })
    }

    fn stream_lines<'a>(
        &'a self,
        cmd: &'a str,
    ) -> BoxFuture<'a, Result<BoxStream<'static, String>>> {
        Box::pin(async move {
            let started = self.start(&format!("exec {cmd}")).await?;
            // stderr is dropped (its end of the pipe refuses writes); stdin stays open with the
            // stream, so the command is not told that its input ended
            let guard = EndOnDrop {
                control: started.control,
                _stdin: started.stdin,
            };
            Ok(line_stream(started.stdout, guard))
        })
    }

    fn forward(&self, remote_port: u16) -> BoxFuture<'_, Result<u16>> {
        Box::pin(async move {
            self.wait_for_port(remote_port).await?;
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
            let port = listener.local_addr()?.port();
            let handle = Arc::clone(&self.handle);
            let task = tokio::spawn(async move {
                while let Ok((mut socket, origin)) = listener.accept().await {
                    let handle = Arc::clone(&handle);
                    tokio::spawn(async move {
                        let port = u32::from(remote_port);
                        let opened = handle.channel_open_direct_tcpip(
                            "127.0.0.1",
                            port,
                            origin.ip().to_string(),
                            u32::from(origin.port()),
                        );
                        // a port that stopped accepting closes the local peer's connection
                        if let Ok(channel) = opened.await {
                            let mut stream = channel.into_stream();
                            // either side closing ends the copy: nothing more to carry
                            let _ = tokio::io::copy_bidirectional(&mut socket, &mut stream).await;
                        }
                    });
                }
            });
            self.forwards
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(task);
            Ok(port)
        })
    }

    fn tunnel(&self, remote_port: u16) -> BoxFuture<'_, Result<(Reader, Writer)>> {
        Box::pin(async move {
            let port = u32::from(remote_port);
            let channel = self
                .handle
                .channel_open_direct_tcpip("127.0.0.1", port, "127.0.0.1", 0)
                .await
                .map_err(|e| failed("cannot open a tunnel", &e))?;
            let (read, write) = tokio::io::split(channel.into_stream());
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
            let mut part = local.as_os_str().to_owned();
            part.push(".part");
            let part = PathBuf::from(part);
            let copied = async {
                let started = self.start(&format!("cat {}", quote(remote))).await?;
                let (mut stdout, mut control) = (started.stdout, started.control);
                drop(started.stdin);
                let mut file = tokio::fs::File::create(&part).await?;
                tokio::io::copy(&mut stdout, &mut file).await?;
                file.flush().await?;
                if control.finished().await != 0 {
                    return Err(Error::transport(format!("cannot read {remote}")));
                }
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
            let (folder, tmp) = staging(remote);
            let made = self
                .run(&format!("mkdir -p {}", quote(&folder)), None, HOUSEKEEPING)
                .await?;
            let (mut status, mut said) = (made.status, made.stderr);
            if status == 0 {
                (status, said) = self.stream_to(local, &tmp, progress).await?;
            }
            if status == 0 {
                let moved = format!("mv -f {} {}", quote(&tmp), quote(remote));
                let output = self.run(&moved, None, HOUSEKEEPING).await?;
                (status, said) = (output.status, output.stderr);
            }
            if status != 0 {
                return Err(Error::transport(format!(
                    "upload of {remote} failed: {}",
                    said.trim()
                )));
            }
            Ok(())
        })
    }

    fn pty<'a>(
        &'a self,
        cmd: &'a str,
        cols: u16,
        rows: u16,
    ) -> BoxFuture<'a, Result<Box<dyn Pty>>> {
        Box::pin(async move {
            Ok(Box::new(RemotePty::open(&self.handle, cmd, cols, rows).await?) as Box<dyn Pty>)
        })
    }

    fn close(&self) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            for task in self
                .forwards
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .drain(..)
            {
                task.abort();
            }
            // a connection that is already gone is closed
            let _ = self
                .handle
                .disconnect(Disconnect::ByApplication, "", "en")
                .await;
            Ok(())
        })
    }

    fn lost(&self) -> BoxFuture<'_, ()> {
        let mut gone = self.gone.clone();
        Box::pin(async move {
            // the sender lives in the connection's handler: its going away is the end too
            let _ = gone.wait_for(|ended| *ended).await;
        })
    }
}

/// Ends the command of a line stream when the stream is dropped.
struct EndOnDrop {
    control: RemoteChild,
    _stdin: Input,
}

impl Drop for EndOnDrop {
    fn drop(&mut self) {
        self.control.end_soon();
    }
}

/// The folder a sent file lands in and the temporary name it is written to first, beside it:
/// `.<name>.skydepart`. The file is renamed into place at the end, so a connection cut mid-send
/// leaves the previous file.
fn staging(remote: &str) -> (String, String) {
    let (folder, name) = match remote.rsplit_once('/') {
        Some(("", name)) => ("/", name),
        Some(parts) => parts,
        None => (".", remote),
    };
    let tmp = format!("{}/.{name}{PART}", folder.trim_end_matches('/'));
    (folder.to_owned(), tmp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sent_file_is_staged_beside_its_destination() {
        assert_eq!(
            staging("a/b c/d.txt"),
            ("a/b c".into(), "a/b c/.d.txt.skydepart".into())
        );
        assert_eq!(staging("d.txt"), (".".into(), "./.d.txt.skydepart".into()));
        assert_eq!(staging("/d.txt"), ("/".into(), "/.d.txt.skydepart".into()));
    }

    #[test]
    fn the_names_of_a_transfer_are_quoted_for_the_remote_shell() {
        let (folder, tmp) = staging("my dir/it's.txt");
        assert_eq!(format!("mkdir -p {}", quote(&folder)), "mkdir -p 'my dir'");
        assert_eq!(quote(&tmp), r"'my dir/.it'\''s.txt.skydepart'");
    }
}
