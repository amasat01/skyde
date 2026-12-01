//! Running git on this Mac for the workspace: one place for the app's commit identity, the
//! never-prompt rule and the missing-git message.

use std::path::Path;
use std::process::Stdio;

use skyde_core::error::{Error, Result};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

/// The settings of every git run on this Mac: the app's identity, never the user's signing.
const CONFIG: [&str; 3] = [
    "commit.gpgsign=false",
    "user.name=SkyDE",
    "user.email=skyde@localhost",
];

/// What a git run left: exit status, standard output bytes, standard error text.
pub type Run = (i32, Vec<u8>, String);

fn missing_git(error: std::io::Error) -> Error {
    match error.kind() {
        std::io::ErrorKind::NotFound => {
            Error::refused("git is not installed on this Mac: a workspace needs it")
        }
        _ => Error::from(error),
    }
}

/// Run `git -C folder <args>`, with `stdin` as its input when given. Git never asks for input,
/// and is stopped when the caller is cancelled.
///
/// # Errors
/// Git is not installed or could not be run.
pub async fn run(folder: &Path, args: &[&str], stdin: Option<&[u8]>) -> Result<Run> {
    let mut git = Command::new("git");
    git.arg("-C").arg(folder);
    for setting in CONFIG {
        git.args(["-c", setting]);
    }
    git.args(args).env("GIT_TERMINAL_PROMPT", "0");
    git.stdin(if stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    git.stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = git.spawn().map_err(missing_git)?;
    if let (Some(bytes), Some(mut pipe)) = (stdin, child.stdin.take()) {
        // git may stop reading early (a patch it refuses): its status then says why
        let _ = pipe.write_all(bytes).await;
    }
    let out = child.wait_with_output().await?;
    Ok((
        out.status.code().unwrap_or(-1),
        out.stdout,
        String::from_utf8_lossy(&out.stderr).trim().to_owned(),
    ))
}

/// The standard output of `git -C folder <args>`.
///
/// # Errors
/// Git failed; the message is git's own.
pub async fn ok(folder: &Path, args: &[&str], stdin: Option<&[u8]>) -> Result<Vec<u8>> {
    let (code, out, err) = run(folder, args, stdin).await?;
    if code == 0 {
        Ok(out)
    } else {
        Err(Error::refused(format!("git {} failed: {err}", args[0])))
    }
}

/// Fail with the missing-git message unless git runs.
///
/// # Errors
/// Git is not installed.
pub async fn ensure_installed() -> Result<()> {
    Command::new("git")
        .arg("--version")
        .stdout(Stdio::null())
        .status()
        .await
        .map(|_| ())
        .map_err(missing_git)
}
