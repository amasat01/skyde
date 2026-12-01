//! Paths as the deck files name them: symbolic links resolved, the folder a path lies in, and the
//! text forms of `dirname`, `basename`, `normpath` and `relpath` that the host's clients expect.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

/// Links followed before a path is given up on as a loop (the limit of the operating system).
const MAX_LINKS: usize = 40;

/// `path` made absolute with every symbolic link resolved; components that do not exist are kept
/// as written, so the real path of a file about to be created is also answered.
#[must_use]
pub fn realpath(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut pending: Vec<OsString> = names_of(&absolute);
    let mut resolved = PathBuf::from("/");
    let mut links = 0;
    while let Some(name) = pending.pop() {
        if name == ".." {
            resolved.pop();
        } else if name != "." {
            let next = resolved.join(&name);
            match std::fs::read_link(&next) {
                Ok(target) if links < MAX_LINKS => {
                    links += 1;
                    if target.is_absolute() {
                        resolved = PathBuf::from("/");
                    }
                    pending.extend(names_of(&target));
                }
                _ => resolved = next,
            }
        }
    }
    resolved
}

/// The components of `path` after its root, last first (a stack to pop from).
fn names_of(path: &Path) -> Vec<OsString> {
    let mut names: Vec<OsString> = path
        .components()
        .filter_map(|part| match part {
            Component::Normal(name) => Some(name.to_os_string()),
            Component::ParentDir => Some("..".into()),
            _ => None,
        })
        .collect();
    names.reverse();
    names
}

/// True when `path`, symbolic links resolved, is the folder `base` or lies inside it.
#[must_use]
pub fn is_inside(base: &Path, path: &Path) -> bool {
    realpath(path).starts_with(realpath(base))
}

/// `path` as text, the way a client reads it.
#[must_use]
pub fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// The folder part of `path` (empty for a bare name; the root stays the root).
#[must_use]
pub fn dirname(path: &str) -> &str {
    let head = path.rfind('/').map_or("", |at| &path[..=at]);
    if head.bytes().all(|b| b == b'/') {
        head
    } else {
        head.trim_end_matches('/')
    }
}

/// The last component of `path` (empty when it ends in a slash).
#[must_use]
pub fn basename(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

/// `path` with `.`, empty and `x/..` components folded away; a relative path that folds to nothing
/// is ".".
#[must_use]
pub fn normpath(path: &str) -> String {
    let absolute = path.starts_with('/');
    let mut kept: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." if kept.last().is_some_and(|last| *last != "..") => {
                kept.pop();
            }
            ".." if absolute => {}
            _ => kept.push(part),
        }
    }
    let joined = kept.join("/");
    match (absolute, joined.is_empty()) {
        (true, _) => format!("/{joined}"),
        (false, true) => ".".to_owned(),
        (false, false) => joined,
    }
}

/// The path of `target` seen from the folder `start`, both absolute and already normal.
#[must_use]
pub fn relpath(target: &Path, start: &Path) -> String {
    let (target, start): (Vec<_>, Vec<_>) =
        (target.components().collect(), start.components().collect());
    let shared = target
        .iter()
        .zip(&start)
        .take_while(|(a, b)| a == b)
        .count();
    let mut out: PathBuf = std::iter::repeat_n("..", start.len() - shared).collect();
    out.extend(&target[shared..]);
    if out.as_os_str().is_empty() {
        ".".to_owned()
    } else {
        text(&out)
    }
}
