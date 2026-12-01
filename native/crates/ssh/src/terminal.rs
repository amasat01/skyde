//! The page's terminal: the `shell` window of the kernel's tmux session, attached over a PTY of
//! the session's transport. One terminal per session; opening another replaces it.
//!
//! Each terminal is one task that owns its PTY, so keystrokes, resizes and output never race.
//! It relies on the PTY's `read` being safe to drop and call again (a read that lost the race
//! to a keystroke loses nothing).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use skyde_core::error::{Error, Result};
use skyde_core::protocol::events::{TermExit, TermOutput};
use skyde_core::shared::Connection;
use skyde_core::transport::Pty;
use skyde_core::{Host, protocol::Target};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use skyde_core::shell::quote;

/// The largest width or height a page may ask for, so a bad value cannot reach tmux.
const MAX_CELLS: u16 = 1000;
/// The prefix of every tmux session the host creates.
pub const TMUX_PREFIX: &str = "skyde-";

/// Shell text that, run on the host before the `shell` window is made, collects in `"$@"` the
/// `tmux new-window` options that put `python`'s environment in force in that window: a venv
/// (`pyvenv.cfg` at its top folder) gets `VIRTUAL_ENV`, a conda environment (`conda-meta`) gets
/// `CONDA_PREFIX`, and either gets its `bin` first in the `PATH` the shell starts with (the
/// shell's own start-up files may reorder it). A Python that lives in no environment (the
/// system's) adds nothing.
fn environment_options(python: &str) -> String {
    let python = quote(python);
    format!(
        "set --; py=$(command -v {python} || printf %s {python}); top=${{py%/*}}; top=${{top%/*}}; \
         if [ -f \"$top/pyvenv.cfg\" ]; then var=VIRTUAL_ENV; \
         elif [ -d \"$top/conda-meta\" ]; then var=CONDA_PREFIX; else var=; fi; \
         if [ -n \"$var\" ]; then set -- -e \"$var=$top\" -e \"PATH=$top/bin:$PATH\"; fi; "
    )
}

/// What the terminal's task is asked to do.
enum Command {
    Input(Vec<u8>),
    Resize(u16, u16),
    Close,
}

/// An open terminal: its task and the way to reach it.
struct Terminal {
    id: u64,
    commands: mpsc::UnboundedSender<Command>,
    task: JoinHandle<()>,
}

impl Terminal {
    /// End the terminal and wait until its PTY is closed.
    async fn end(self) {
        // a terminal whose program ended by itself already stopped listening
        let _ = self.commands.send(Command::Close);
        let _ = self.task.await;
    }
}

/// The session's terminal, if one is open.
#[derive(Default)]
pub struct Terminals {
    next_id: AtomicU64,
    open: Mutex<Option<Terminal>>,
}

impl Terminals {
    /// Open the terminal on the session's connection, replacing an open one (which gets its
    /// `term_exit`).
    ///
    /// # Errors
    /// The session is not connected, or the kernel's tmux session is gone, or the PTY failed.
    pub async fn open(self: &Arc<Self>, host: &Arc<Host>, cols: u16, rows: u16) -> Result<()> {
        let connection = connection(host).ok_or_else(|| Error::refused("not connected"))?;
        self.close(host).await;
        let name = tmux_session(&connection.target);
        let session = quote(&format!("={name}"));
        let cwd = connection
            .target
            .cwd
            .as_deref()
            .ok_or_else(|| Error::refused("the working folder is not known"))?;
        let transport = &connection.transport;
        // the window of a new terminal starts in the kernel's environment; one made earlier stays
        let environment = connection
            .target
            .python
            .as_deref()
            .map(environment_options)
            .unwrap_or_default();
        let ready = transport
            .run(
                &format!(
                    "{environment}tmux has-session -t {session} && (tmux list-windows -t \
                     {session} -F '#W' | grep -qx shell || tmux new-window -d -t {session}: \
                     -n shell -c {} \"$@\")",
                    quote(cwd)
                ),
                None,
                skyde_core::transport::RUN_TIMEOUT,
            )
            .await?;
        if ready.status != 0 {
            return Err(Error::refused(format!(
                "no tmux session for the terminal: {}",
                ready.stderr.trim()
            )));
        }
        let (cols, rows) = clamp(cols, rows);
        let window = quote(&format!("={name}:shell"));
        let pty = transport
            .pty(&format!("tmux attach -t {window}"), cols, rows)
            .await?;
        let (commands, inbox) = mpsc::unbounded_channel();
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let task = tokio::spawn(run(Arc::clone(self), Arc::clone(host), id, pty, inbox));
        let replaced = self.lock().replace(Terminal { id, commands, task });
        if let Some(terminal) = replaced {
            terminal.end().await;
            host.send(&TermExit { reason: None });
        }
        Ok(())
    }

    /// Send keystrokes to the terminal; ignored when none is open.
    pub fn input(&self, data: &str) {
        self.command(Command::Input(data.as_bytes().to_vec()));
    }

    /// Tell the terminal its new size (clamped); ignored when none is open.
    pub fn resize(&self, cols: u16, rows: u16) {
        let (cols, rows) = clamp(cols, rows);
        self.command(Command::Resize(cols, rows));
    }

    /// End the open terminal, if any, and tell the pages with `term_exit`.
    pub async fn close(&self, host: &Host) {
        let taken = self.lock().take();
        if let Some(terminal) = taken {
            terminal.end().await;
            host.send(&TermExit { reason: None });
        }
    }

    fn command(&self, command: Command) {
        if let Some(terminal) = self.lock().as_ref() {
            // a terminal that ended is replaced or removed by its own task in a moment
            let _ = terminal.commands.send(command);
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Terminal>> {
        // a poisoned lock only means a panic elsewhere mid-update: the slot is still valid
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The session's live connection, if the session is connected.
fn connection(host: &Host) -> Option<Connection> {
    host.connection
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// The name of the kernel's tmux session for `target`.
fn tmux_session(target: &Target) -> String {
    format!(
        "{TMUX_PREFIX}{}",
        target.session.as_deref().unwrap_or("default")
    )
}

/// `cols` and `rows` within 1..=1000.
fn clamp(cols: u16, rows: u16) -> (u16, u16) {
    (cols.clamp(1, MAX_CELLS), rows.clamp(1, MAX_CELLS))
}

/// The task of one terminal: forward the program's output to the pages until it ends or is
/// closed. Keystrokes typed before the first output are held and sent right after it, because
/// the attach reads nothing before it has drawn its first screen.
async fn run(
    terminals: Arc<Terminals>,
    host: Arc<Host>,
    id: u64,
    mut pty: Box<dyn Pty>,
    mut commands: mpsc::UnboundedReceiver<Command>,
) {
    let mut text = Utf8Stream::default();
    let mut held: Option<Vec<u8>> = Some(Vec::new());
    let mut failure = None;
    loop {
        tokio::select! {
            output = pty.read() => match output {
                Ok(bytes) if !bytes.is_empty() => {
                    let chunk = text.push(&bytes);
                    if !chunk.is_empty() {
                        host.send(&TermOutput { data: chunk });
                    }
                    if let Some(keys) = held.take().filter(|keys| !keys.is_empty()) {
                        let _ = pty.write(&keys).await;
                    }
                }
                Ok(_) => break,
                Err(error) => {
                    failure = Some(error.to_string());
                    break;
                }
            },
            command = commands.recv() => match command {
                Some(Command::Input(keys)) => match held.as_mut() {
                    Some(waiting) => waiting.extend(keys),
                    None => {
                        let _ = pty.write(&keys).await;
                    }
                },
                Some(Command::Resize(cols, rows)) => {
                    let _ = pty.resize(cols, rows).await;
                }
                Some(Command::Close) | None => {
                    let _ = pty.close().await;
                    return;
                }
            },
        }
    }
    let _ = pty.close().await;
    let mine = {
        let mut slot = terminals.lock();
        slot.take_if(|terminal| terminal.id == id).is_some()
    };
    if mine {
        host.send(&TermExit { reason: failure });
    }
}

/// Text decoded from bytes that arrive in chunks: a character split between two chunks is kept
/// whole, and bytes that are not UTF-8 become U+FFFD.
#[derive(Default)]
struct Utf8Stream {
    tail: Vec<u8>,
}

impl Utf8Stream {
    fn push(&mut self, bytes: &[u8]) -> String {
        self.tail.extend_from_slice(bytes);
        let mut text = String::new();
        let mut rest = std::mem::take(&mut self.tail);
        loop {
            match std::str::from_utf8(&rest) {
                Ok(valid) => {
                    text.push_str(valid);
                    return text;
                }
                Err(error) => {
                    let (valid, after) = rest.split_at(error.valid_up_to());
                    text.push_str(&String::from_utf8_lossy(valid));
                    match error.error_len() {
                        None => {
                            self.tail = after.to_vec();
                            return text;
                        }
                        Some(bad) => {
                            text.push('\u{fffd}');
                            rest = after[bad..].to_vec();
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_character_split_between_two_chunks_arrives_whole() {
        let bytes = "a\u{e9}\u{20ac}z".as_bytes(); // 1, 2, 3 and 1 bytes
        let mut stream = Utf8Stream::default();
        let mut text = String::new();
        for byte in bytes {
            text.push_str(&stream.push(&[*byte]));
        }
        assert_eq!(text, "a\u{e9}\u{20ac}z");
    }

    /// The options `environment_options(python)` collects, as a shell on this machine runs it,
    /// one per line.
    fn options_for(python: &str) -> Vec<String> {
        let script = format!(
            "{} for a in \"$@\"; do printf '%s\\n' \"$a\"; done",
            environment_options(python)
        );
        let output = std::process::Command::new("sh")
            .args(["-c", &script])
            .env("PATH", "/usr/bin:/bin")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// An environment at `<dir>/<name>` with the marker `marker` at its top and a fake
    /// interpreter in `bin`; the interpreter's path.
    fn fake_environment(dir: &std::path::Path, name: &str, marker: &str) -> String {
        let top = dir.join(name);
        std::fs::create_dir_all(top.join("bin")).unwrap();
        if marker == "pyvenv.cfg" {
            std::fs::write(top.join(marker), "").unwrap();
        } else {
            std::fs::create_dir(top.join(marker)).unwrap();
        }
        let python = top.join("bin/python3");
        std::fs::write(&python, "").unwrap();
        python.to_string_lossy().into_owned()
    }

    #[test]
    fn a_venvs_interpreter_puts_the_venv_in_force_with_its_bin_first() {
        let dir = tempfile::tempdir().unwrap();
        let python = fake_environment(dir.path(), "my env", "pyvenv.cfg");
        let top = dir.path().join("my env").to_string_lossy().into_owned();
        assert_eq!(
            options_for(&python),
            [
                "-e",
                &format!("VIRTUAL_ENV={top}"),
                "-e",
                &format!("PATH={top}/bin:/usr/bin:/bin")
            ]
        );
    }

    #[test]
    fn a_conda_environments_interpreter_sets_conda_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let python = fake_environment(dir.path(), "conda", "conda-meta");
        let top = dir.path().join("conda").to_string_lossy().into_owned();
        assert_eq!(
            options_for(&python),
            [
                "-e",
                &format!("CONDA_PREFIX={top}"),
                "-e",
                &format!("PATH={top}/bin:/usr/bin:/bin")
            ]
        );
    }

    #[test]
    fn an_interpreter_outside_any_environment_adds_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let python = fake_environment(dir.path(), "system", "lib");
        assert_eq!(options_for(&python).len(), 0);
        assert_eq!(options_for("sh").len(), 0);
    }

    #[test]
    fn bytes_that_are_not_utf8_become_the_replacement_character() {
        let mut stream = Utf8Stream::default();
        assert_eq!(stream.push(b"a\xffb\xc3"), "a\u{fffd}b");
        assert_eq!(stream.push(b"\x28"), "\u{fffd}(");
    }
}
