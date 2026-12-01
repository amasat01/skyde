//! Laying out a new workspace folder: what a workspace starts with, and the undo of a step that
//! fails halfway.

use std::path::{Path, PathBuf};

use serde_json::json;
use skyde_core::error::{Error, Result};

use crate::gitrun;
use crate::local::{normalize, write_atomic};
use crate::workspace::{FORMAT, MANIFEST, Workspace, expand_user};

const GITIGNORE: &str = ".skyde/outputs.json\n.skyde/renders/\n.versions/\n";
const README: &str = "# {name}

A presentation workspace: this folder is a git repository, and the deck is `{name}.md`.

- `{name}.md`: the deck. Edit it here or in the app; the app reloads it when it changes on disk.
- `scripts/`: helper scripts. The kernel puts this folder first on its import path, so a deck cell
  can `from scripts import helper`.
- `assets/`: images, video and the files the deck includes.
- `.skyde/comments.json`: comments on the slides (committed).
- `.skyde/outputs.json`: the last outputs of the cells (a cache, git-ignored).

In a kernel cell, `SKYDE_WORKSPACE` is this folder and `SKYDE_TARGET` is the folder the code runs against;
read them with `os.environ`. A version of the workspace is a git commit: the app lists them in the
Versions tab (Save version: Cmd+Shift+S).
";
/// The longest name a workspace may have.
const MAX_NAME_CHARS: usize = 60;

/// The absolute path of `folder` with `.` and `..` resolved by name (links are not followed),
/// which must not exist or be an empty folder.
///
/// # Errors
/// The path exists and is a file or a folder with content.
pub fn new_folder(folder: &str) -> Result<PathBuf> {
    let given = expand_user(folder);
    let absolute = normalize(&if given.is_absolute() {
        given
    } else {
        std::env::current_dir()?.join(given)
    });
    let busy = match std::fs::read_dir(&absolute) {
        Ok(mut entries) => entries.next().is_some(),
        Err(_) => absolute.exists(),
    };
    if busy {
        return Err(Error::refused(format!(
            "{} exists and is not an empty folder",
            absolute.display()
        )));
    }
    Ok(absolute)
}

/// Undoes a folder's making unless [`Undo::done`] is called: a folder that did not exist is
/// removed, one that existed (it was empty) is emptied. So a step that fails halfway never leaves
/// a folder that [`new_folder`] would refuse for good.
pub struct Undo {
    folder: PathBuf,
    existed: bool,
    finished: bool,
}

impl Undo {
    /// Guard the making of `folder` (from [`new_folder`]).
    #[must_use]
    pub fn new(folder: &Path) -> Self {
        Self {
            folder: folder.to_owned(),
            existed: folder.is_dir(),
            finished: false,
        }
    }

    /// The making succeeded: keep everything.
    pub fn done(mut self) {
        self.finished = true;
    }
}

impl Drop for Undo {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        // best effort: a leftover is reported by the next `new_folder`, by name
        if self.existed {
            for entry in std::fs::read_dir(&self.folder)
                .into_iter()
                .flatten()
                .flatten()
            {
                let path = entry.path();
                let is_folder = entry.file_type().is_ok_and(|t| t.is_dir());
                let _ = if is_folder {
                    std::fs::remove_dir_all(&path)
                } else {
                    std::fs::remove_file(&path)
                };
            }
        } else if self.folder.symlink_metadata().is_ok() {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }
}

/// True for a name a workspace may have: 1-60 characters, the first a letter or digit, the rest
/// letters, digits, spaces, dots, dashes, underscores or round brackets.
fn is_workspace_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && name.chars().count() <= MAX_NAME_CHARS
        && chars.all(|c| c.is_alphanumeric() || " _.()-".contains(c))
}

/// A new random UUID (version 4) as text (a workspace id).
#[must_use]
pub fn new_id() -> String {
    let mut b = [0u8; 16];
    // an id that could repeat would let two workspaces share a mirror: refuse rather than guess
    getrandom::fill(&mut b).expect("the system's random source");
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: Vec<String> = b.iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        h[..4].concat(),
        h[4..6].concat(),
        h[6..8].concat(),
        h[8..10].concat(),
        h[10..].concat()
    )
}

/// Lay out a workspace in `folder` (new or empty) named after it, git-initialised, uncommitted:
/// the manifest (with a new id), the deck (`deck_text`, default a title line), README.md,
/// scripts/, assets/ and .gitignore, and `git init` (branch main, no remote). The caller makes
/// the first version. A step that fails removes what this call made.
///
/// # Errors
/// git is missing, the folder is busy, the name is not allowed, or a file could not be written.
pub async fn start_workspace(folder: &str, deck_text: Option<&str>) -> Result<(Workspace, Undo)> {
    gitrun::ensure_installed().await?;
    let folder = new_folder(folder)?;
    let name = folder
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !is_workspace_name(&name) {
        return Err(Error::refused(format!(
            "{name:?} cannot name a workspace: 1-60 letters, digits, spaces, dots, dashes or underscores"
        )));
    }
    let undo = Undo::new(&folder);
    for sub in [".skyde", "scripts", "assets"] {
        std::fs::create_dir_all(folder.join(sub))?;
    }
    let manifest = json!({
        "format": FORMAT, "id": new_id(), "open": [format!("{name}.md")],
        "target": {"host": "local", "path": null}, "kernel": {"cwd": "target"},
    });
    let title = format!("# {name}\n");
    let files = [
        (
            MANIFEST.to_owned(),
            serde_json::to_string_pretty(&manifest)? + "\n",
        ),
        (format!("{name}.md"), deck_text.map_or(title, str::to_owned)),
        ("README.md".to_owned(), README.replace("{name}", &name)),
        (".gitignore".to_owned(), GITIGNORE.to_owned()),
        // git keeps no empty folder: a marker makes it part of a version
        ("scripts/.gitkeep".to_owned(), String::new()),
        ("assets/.gitkeep".to_owned(), String::new()),
    ];
    for (relative, text) in files {
        write_atomic(&folder.join(relative), text.as_bytes())?;
    }
    gitrun::ok(&folder, &["init", "--initial-branch=main"], None).await?;
    Ok((Workspace::load(&folder.to_string_lossy())?, undo))
}

/// Create a workspace in `folder` and save its first version.
///
/// # Errors
/// As [`start_workspace`], or git failed.
pub async fn create_workspace(folder: &str) -> Result<Workspace> {
    let (workspace, undo) = start_workspace(folder, None).await?;
    workspace.save_version("Create the workspace").await?;
    undo.done();
    Ok(workspace)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use super::*;

    #[test]
    fn names_follow_the_rule_of_the_layout() {
        for good in ["talk", "My talk (2)", "a.b-c_d", "Zürich"] {
            assert!(is_workspace_name(good), "{good}");
        }
        for bad in ["", ".hidden", "-x", " x", "a/b", &"x".repeat(61)] {
            assert!(!is_workspace_name(bad), "{bad}");
        }
    }

    #[test]
    fn an_id_is_a_version_4_uuid() {
        let id = new_id();
        let parts: Vec<_> = id.split('-').map(str::len).collect();
        assert_eq!(parts, [8, 4, 4, 4, 12]);
        assert_eq!(&id[14..15], "4");
        assert!("89ab".contains(&id[19..20]));
    }

    #[test]
    fn a_busy_folder_is_refused_and_an_empty_one_accepted() {
        let dir = tempfile::tempdir().unwrap();
        assert!(new_folder(dir.path().to_str().unwrap()).is_ok());
        std::fs::write(dir.path().join("x"), "").unwrap();
        let error = new_folder(dir.path().to_str().unwrap())
            .unwrap_err()
            .to_string();
        assert!(
            error.ends_with("exists and is not an empty folder"),
            "{error}"
        );
        let fresh = dir.path().join("a/../fresh");
        assert_eq!(
            new_folder(fresh.to_str().unwrap()).unwrap(),
            dir.path().join("fresh")
        );
    }

    #[test]
    fn a_dropped_undo_empties_or_removes_the_folder_it_guards() {
        let dir = tempfile::tempdir().unwrap();
        let made = dir.path().join("made");
        let guard = Undo::new(&made);
        std::fs::create_dir_all(made.join("sub")).unwrap();
        drop(guard);
        assert!(!made.exists());
        let kept = dir.path().join("kept");
        std::fs::create_dir(&kept).unwrap();
        let guard = Undo::new(&kept);
        std::fs::write(kept.join("f"), "").unwrap();
        drop(guard);
        assert!(kept.is_dir() && std::fs::read_dir(&kept).unwrap().next().is_none());
    }
}
