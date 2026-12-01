//! Source control: status, diff, discard and commit of a repository on either root.
//!
//! The workspace's repository is on this Mac; the target's is on the host the target names,
//! reached through its transport. There is no operation to push, pull or change a branch. Every
//! operation takes the file it acts on from the repository's own status, so a path outside the
//! repository, or one that did not change, is refused by name.

use std::path::Path;

use skyde_core::error::{Error, Result};
use skyde_core::protocol::events::{ChangedFile, FileStatus};
use skyde_core::transport::{RUN_TIMEOUT, Transport};

use crate::gitrun;
use skyde_core::shell::{host_path, quote};

const NOT_A_REPO: &str = "not a git repository";
/// Bytes of a diff sent to the page.
const DIFF_CAP: usize = 512 << 10;
/// A diff with all of the file as context, for a side-by-side view.
const WHOLE_FILE: &str = "--unified=1000000";
/// The exit status of the host command when its folder is missing.
const HOST_NO_FOLDER: i32 = 99;
/// The shell's status for a command it does not find.
const HOST_NO_GIT: i32 = 127;
/// Where a repository's git runs.
pub enum Repo<'a> {
    /// On this Mac, in the workspace folder.
    Mac(&'a Path),
    /// On the host of a transport, in a folder named as the target names it.
    Host(&'a dyn Transport, &'a str),
}

/// What a git run left: exit status, standard output, standard error.
type Run = (i32, String, String);

impl Repo<'_> {
    /// The folder as the page names it, for messages.
    fn where_(&self) -> String {
        match self {
            Repo::Mac(folder) => folder.to_string_lossy().into_owned(),
            Repo::Host(_, folder) => (*folder).to_owned(),
        }
    }

    /// Run git with `args` (paths taken literally, never as patterns).
    async fn run(&self, args: &[&str]) -> Result<Run> {
        match self {
            Repo::Mac(folder) => {
                let mut full = vec!["--literal-pathspecs"];
                full.extend_from_slice(args);
                let (code, out, err) = gitrun::run(folder, &full, None).await?;
                Ok((code, String::from_utf8_lossy(&out).into_owned(), err))
            }
            Repo::Host(transport, folder) => {
                let words: Vec<String> = args.iter().map(|a| quote(a)).collect();
                let command = format!(
                    "cd {} || exit {HOST_NO_FOLDER}; GIT_TERMINAL_PROMPT=0 git --literal-pathspecs {}",
                    host_path(folder),
                    words.join(" ")
                );
                let out = transport.run(&command, None, RUN_TIMEOUT).await?;
                match out.status {
                    HOST_NO_FOLDER => Err(Error::refused(format!(
                        "folder not found on the host: {folder}"
                    ))),
                    HOST_NO_GIT => Err(Error::refused("git is not installed on the host")),
                    status => Ok((status, out.stdout, out.stderr)),
                }
            }
        }
    }

    /// The stdout of git `args`; git's own message when it fails.
    async fn succeeds(&self, args: &[&str]) -> Result<String> {
        let (code, out, err) = self.run(args).await?;
        if code == 0 {
            Ok(out)
        } else {
            let said = if err.trim().is_empty() {
                out.trim()
            } else {
                err.trim()
            };
            Err(Error::refused(format!("git {} failed: {said}", args[0])))
        }
    }

    /// The repository's top folder, or `None` when the folder is in none.
    pub async fn toplevel(&self) -> Result<Option<String>> {
        let (code, out, _) = self.run(&["rev-parse", "--show-toplevel"]).await?;
        Ok((code == 0).then(|| out.trim().to_owned()))
    }
}

/// `path` when it names a file inside a repository (relative, no `..`).
fn checked_path(path: &str) -> Result<&str> {
    if path.is_empty()
        || path.starts_with('/')
        || path.contains('\0')
        || path.split('/').any(|p| p == "..")
    {
        return Err(Error::refused(format!(
            "{path:?}: not a path inside the repository"
        )));
    }
    Ok(path)
}

/// The branch of a `git status --branch` header line (without its `## `).
fn branch_name(head: &str) -> String {
    for lead in ["No commits yet on ", "Initial commit on "] {
        if let Some(branch) = head.strip_prefix(lead) {
            return branch.to_owned();
        }
    }
    if head.starts_with("HEAD (no branch)") {
        return "detached HEAD".into();
    }
    head.split("...").next().unwrap_or(head).to_owned()
}

/// The branch and the (XY code, path) rows of `git status --porcelain=v1 -z --branch` output.
#[must_use]
pub fn parse_status(raw: &str) -> (Option<String>, Vec<(String, String)>) {
    let (mut branch, mut rows) = (None, Vec::new());
    let mut tokens = raw.split('\0');
    while let Some(token) = tokens.next() {
        if let Some(head) = token.strip_prefix("## ") {
            branch = Some(branch_name(head));
        } else if !token.is_empty() {
            if token.starts_with(['R', 'C']) {
                tokens.next(); // a rename or copy is followed by the name it came from
            }
            rows.push((
                token.chars().take(2).collect(),
                token.chars().skip(3).collect(),
            ));
        }
    }
    (branch, rows)
}

/// The word for an XY status code: untracked, conflicted, or what the change did.
#[must_use]
pub fn status_word(code: &str) -> FileStatus {
    let mut chars = code.chars();
    let (x, y) = (chars.next().unwrap_or(' '), chars.next().unwrap_or(' '));
    if code.contains('?') {
        return FileStatus::Untracked;
    }
    if code.contains('U') || code == "AA" || code == "DD" {
        return FileStatus::Conflicted;
    }
    match if y == ' ' { x } else { y } {
        'A' => FileStatus::Added,
        'D' => FileStatus::Deleted,
        'R' => FileStatus::Renamed,
        'C' => FileStatus::Copied,
        _ => FileStatus::Modified,
    }
}

/// A repository's changes, or why there is none.
pub struct Status {
    /// The branch; `None` without a repository.
    pub branch: Option<String>,
    /// The changed files.
    pub files: Vec<ChangedFile>,
    /// `<folder>: not a git repository`, or `None`.
    pub error: Option<String>,
}

/// The repository's changes.
///
/// # Errors
/// git failed.
pub async fn status(repo: &Repo<'_>) -> Result<Status> {
    let Some(top) = repo.toplevel().await? else {
        return Ok(Status {
            branch: None,
            files: Vec::new(),
            error: Some(format!("{}: {NOT_A_REPO}", repo.where_())),
        });
    };
    let raw = repo
        .succeeds(&[
            "-C",
            &top,
            "status",
            "--porcelain=v1",
            "-z",
            "--branch",
            "--untracked-files=all",
        ])
        .await?;
    let (branch, rows) = parse_status(&raw);
    let files = rows
        .into_iter()
        .map(|(code, path)| ChangedFile {
            status: status_word(&code),
            path,
        })
        .collect();
    Ok(Status {
        branch,
        files,
        error: None,
    })
}

/// The top folder and XY code of the changed file `path`; refused when it is not one.
async fn changed(repo: &Repo<'_>, path: &str) -> Result<(String, String)> {
    checked_path(path)?;
    let Some(top) = repo.toplevel().await? else {
        return Err(Error::refused(format!("{}: {NOT_A_REPO}", repo.where_())));
    };
    let raw = repo
        .succeeds(&[
            "-C",
            &top,
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
        ])
        .await?;
    for (code, name) in parse_status(&raw).1 {
        if name == path {
            return Ok((top, code));
        }
    }
    Err(Error::refused(format!(
        "{path}: no change in {}",
        repo.where_()
    )))
}

/// The unified diff of `path` against the last commit (all of the file shown) and whether it
/// was cut. A file git does not track yet, or any file of a repository without a commit, is
/// compared with nothing.
///
/// # Errors
/// The path is not a changed file, or git failed.
pub async fn diff(repo: &Repo<'_>, path: &str) -> Result<(String, bool)> {
    let (top, code) = changed(repo, path).await?;
    let has_commit = repo
        .run(&["-C", &top, "rev-parse", "--verify", "-q", "HEAD"])
        .await?
        .0
        == 0;
    let (args, ok): (Vec<&str>, &[i32]) = if code == "??" || !has_commit {
        // --no-index exits 1 when the files differ
        (
            vec![
                "diff",
                "--no-index",
                "--no-ext-diff",
                WHOLE_FILE,
                "--",
                "/dev/null",
                path,
            ],
            &[0, 1],
        )
    } else {
        (
            vec!["diff", "--no-ext-diff", WHOLE_FILE, "HEAD", "--", path],
            &[0],
        )
    };
    let mut full = vec!["-C", top.as_str()];
    full.extend(args);
    let (status, out, err) = repo.run(&full).await?;
    if !ok.contains(&status) {
        return Err(Error::refused(format!("git diff failed: {}", err.trim())));
    }
    let cut = out.len() > DIFF_CAP;
    let end = (0..=DIFF_CAP.min(out.len()))
        .rev()
        .find(|&i| out.is_char_boundary(i))
        .unwrap_or(0);
    Ok((out[..end].to_owned(), cut))
}

/// Put `path` back as it is in the last commit; a file not committed yet is removed. Only the
/// named file is touched.
///
/// # Errors
/// The path is not a changed file, or git failed.
pub async fn discard(repo: &Repo<'_>, path: &str) -> Result<()> {
    let (top, code) = changed(repo, path).await?;
    let top = top.as_str();
    if code == "??" {
        repo.succeeds(&["-C", top, "clean", "-f", "--", path])
            .await?;
    } else if code.starts_with(['A', 'R', 'C']) {
        // added to the index: it has no committed version to go back to
        repo.succeeds(&["-C", top, "rm", "-f", "--", path]).await?;
    } else {
        repo.succeeds(&[
            "-C",
            top,
            "restore",
            "--source=HEAD",
            "--staged",
            "--worktree",
            "--",
            path,
        ])
        .await?;
    }
    Ok(())
}

/// Stage every change and commit it with `message`.
///
/// # Errors
/// The message is empty, there is no repository or nothing to commit, or git failed.
pub async fn commit(repo: &Repo<'_>, message: &str) -> Result<()> {
    if message.trim().is_empty() {
        return Err(Error::refused(
            "commit message is empty: write what the change does",
        ));
    }
    let now = status(repo).await?;
    if let Some(error) = now.error {
        return Err(Error::refused(error));
    }
    if now.files.is_empty() {
        return Err(Error::refused(format!(
            "{}: nothing to commit",
            repo.where_()
        )));
    }
    let top = repo.toplevel().await?.unwrap_or_default();
    repo.succeeds(&["-C", &top, "add", "-A"]).await?;
    repo.succeeds(&["-C", &top, "commit", "-m", message.trim()])
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_porcelain_status_gives_the_branch_and_one_row_per_change() {
        let raw = "## trunk...origin/trunk\0 M a.py\0?? new file\0R  to\0from\0";
        let (branch, rows) = parse_status(raw);
        assert_eq!(branch.as_deref(), Some("trunk"));
        let rows: Vec<_> = rows.iter().map(|(c, p)| (c.as_str(), p.as_str())).collect();
        assert_eq!(rows, [(" M", "a.py"), ("??", "new file"), ("R ", "to")]);
    }

    #[test]
    fn branch_headers_of_a_fresh_or_detached_repository_are_worded_for_the_page() {
        assert_eq!(branch_name("No commits yet on main"), "main");
        assert_eq!(branch_name("HEAD (no branch)"), "detached HEAD");
    }

    #[test]
    fn every_status_code_has_its_word() {
        for (code, word) in [
            ("??", FileStatus::Untracked),
            ("UU", FileStatus::Conflicted),
            ("DD", FileStatus::Conflicted),
            (" M", FileStatus::Modified),
            ("M ", FileStatus::Modified),
            ("A ", FileStatus::Added),
            (" D", FileStatus::Deleted),
            ("R ", FileStatus::Renamed),
        ] {
            assert_eq!(status_word(code), word, "{code}");
        }
    }

    #[test]
    fn a_path_outside_the_repository_is_refused_by_name() {
        for bad in ["", "/etc/passwd", "../x", "a/../b", "a\0b"] {
            assert!(
                checked_path(bad)
                    .unwrap_err()
                    .to_string()
                    .contains("not a path inside")
            );
        }
        assert_eq!(checked_path("src/a.py").unwrap(), "src/a.py");
    }
}
