//! The command search path of the user's login shell, taken at start.
//!
//! An app opened from Finder, the Dock or Spotlight gets launchd's short PATH
//! (`/usr/bin:/bin:/usr/sbin:/sbin`), not the one the user's shell profile builds, so tools the
//! user installed (tmux, python3 under Homebrew) would not be found by the kernels and terminals
//! this app starts. Asking the login shell gives every launch the PATH the user configured.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How long the login shell may take to print its PATH before the inherited one is kept.
const PATIENCE: Duration = Duration::from_secs(3);

/// The markers around the PATH in the shell's output: a profile may print a banner of its own.
const BEGIN: &str = "__skyde_path_begin__";
const END: &str = "__skyde_path_end__";

/// When launchd started this app (Finder, the Dock, Spotlight, `open`), make the login shell's
/// PATH this process's PATH. Returns a message for the user when the inherited PATH had to be
/// kept (no `SHELL`, the shell failed or took too long).
///
/// A host started by a shell or a test keeps the PATH it was given: that one was chosen (an
/// activated environment, a test's own tools) and is already the user's.
///
/// Call first in `main`, before any thread exists: changing the environment is only sound while
/// no other thread can read it.
pub fn adopt() -> Option<String> {
    if !started_by_launchd(std::os::unix::process::parent_id()) {
        return None;
    }
    let Some(shell) = std::env::var_os("SHELL") else {
        return Some("SHELL is not set: commands are found on the PATH this app was given".into());
    };
    match login_path(Path::new(&shell), PATIENCE) {
        Ok(path) => {
            // SAFETY: called at the start of `main`, before the runtime or any other thread starts
            unsafe { std::env::set_var("PATH", path) };
            None
        }
        Err(error) => Some(format!(
            "the PATH of your login shell could not be read ({error}): commands are found on \
             the PATH this app was given"
        )),
    }
}

/// Whether the parent process id is launchd's: macOS starts every app opened from the Finder,
/// the Dock or Spotlight as a child of launchd, process 1.
fn started_by_launchd(parent: u32) -> bool {
    parent == 1
}

/// The PATH `shell` prints as an interactive login shell, or why it could not be read within `patience`.
fn login_path(shell: &Path, patience: Duration) -> Result<String, String> {
    let mut child = Command::new(shell)
        // interactive as well as login: zsh reads ~/.zshrc, where PATH is often set, only when
        // interactive; what its prompts or banners print lands outside the markers
        .args([
            "-i",
            "-l",
            "-c",
            &format!("printf '%s%s%s' {BEGIN} \"$PATH\" {END}"),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("{} did not start: {error}", shell.display()))?;
    let deadline = Instant::now() + patience;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            break status;
        }
        if Instant::now() >= deadline {
            // the shell is ended so a profile that waits for input does not outlive the start
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "{} took longer than {} s",
                shell.display(),
                patience.as_secs()
            ));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let mut out = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        stdout
            .read_to_string(&mut out)
            .map_err(|error| error.to_string())?;
    }
    if !status.success() {
        return Err(format!("{} ended with {status}", shell.display()));
    }
    let path = out
        .split_once(BEGIN)
        .and_then(|(_, rest)| rest.split_once(END))
        .map(|(path, _)| path)
        .filter(|path| !path.is_empty())
        .ok_or_else(|| format!("{} printed no PATH", shell.display()))?;
    Ok(path.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A fake login shell in a temp folder that runs `body` as its script.
    fn fake_shell(name: &str, body: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("skyde-loginpath-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let shell = dir.join("sh");
        std::fs::write(&shell, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&shell, std::fs::Permissions::from_mode(0o755)).unwrap();
        shell
    }

    #[test]
    fn the_path_between_the_markers_is_taken_whatever_the_profile_prints_around_it() {
        let shell = fake_shell(
            "banner",
            &format!(
                "echo 'Welcome back'\nprintf '%s%s%s' {BEGIN} /opt/tools/bin:/usr/bin {END}\necho bye"
            ),
        );
        assert_eq!(
            login_path(&shell, PATIENCE).unwrap(),
            "/opt/tools/bin:/usr/bin"
        );
    }

    #[test]
    fn the_shell_is_asked_as_an_interactive_one_as_zsh_reads_its_rc_file_only_then() {
        // the fake prints the PATH only when started with -i, as zsh sets the PATH of ~/.zshrc
        // only in an interactive shell
        let shell = fake_shell(
            "interactive",
            &format!(
                "case \" $* \" in *\" -i \"*) printf '%s%s%s' {BEGIN} /from/zshrc/bin {END};; esac"
            ),
        );
        assert_eq!(login_path(&shell, PATIENCE).unwrap(), "/from/zshrc/bin");
    }

    #[test]
    fn only_an_app_launchd_started_takes_the_login_path() {
        assert!(started_by_launchd(1));
        // this test runs under cargo, as a host under a shell or the test suite does
        assert!(!started_by_launchd(std::os::unix::process::parent_id()));
    }

    #[test]
    fn a_shell_that_hangs_is_ended_and_its_path_is_not_taken() {
        let shell = fake_shell("hang", "sleep 30");
        let started = Instant::now();
        let error = login_path(&shell, Duration::from_millis(300)).unwrap_err();
        assert!(error.contains("took longer"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_failing_shell_or_one_that_prints_no_path_is_reported() {
        let failing = fake_shell("fail", "exit 3");
        assert!(
            login_path(&failing, PATIENCE)
                .unwrap_err()
                .contains("ended with")
        );
        let silent = fake_shell("silent", "echo nothing here");
        assert!(
            login_path(&silent, PATIENCE)
                .unwrap_err()
                .contains("printed no PATH")
        );
    }

    #[test]
    fn the_real_login_shell_gives_a_path_that_has_the_system_folders() {
        let shell = std::env::var_os("SHELL").unwrap_or_else(|| "/bin/sh".into());
        assert!(
            login_path(Path::new(&shell), PATIENCE)
                .unwrap()
                .contains("/usr/bin")
        );
    }
}
