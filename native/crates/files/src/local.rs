//! The workspace root: files of the open folder on this Mac, read and written directly. Paths
//! are relative to the folder and never lead out of it, symbolic links included.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

use sha2::{Digest, Sha256};
use skyde_core::error::{Error, Result};
use skyde_core::protocol::Root;
use skyde_core::protocol::events::{Dir, DirEntry, File as FileEvent, Match};

use crate::types::{
    BINARY_PROBE, DIR_CAP, FILE_CAP, SEARCH_FILE_CAP, SEARCH_LINE_CAP, SEARCH_MATCHES,
};
use crate::versions;

/// Folders a search and a trust hash never enter, by name.
const SKIPPED_NAMES: [&str; 4] = [".git", "node_modules", "__pycache__", ".versions"];
/// Folders the host mirror and a search never enter, relative to the workspace.
const SKIPPED_PATHS: [&str; 2] = [".git", ".skyde/renders"];

/// What a file looked like when it was last hashed: modification time (ns) and size.
pub type Stamp = (u128, u64);
/// Per path, the stamp and hash of the last read, so a check of unchanged files hashes nothing.
pub type SeenCache = HashMap<String, (Stamp, String)>;

/// `path` with every symbolic link resolved as far as it exists; the missing rest is joined
/// lexically (`..` removes the component before it).
#[must_use]
pub fn real_path(path: &Path) -> PathBuf {
    let mut prefix = path.to_path_buf();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let resolved = loop {
        if let Ok(real) = fs::canonicalize(&prefix) {
            break real;
        }
        // `..` is a component too (it has no `file_name`)
        let Some(name) = prefix
            .components()
            .next_back()
            .map(|c| c.as_os_str().to_owned())
        else {
            break prefix;
        };
        if !prefix.pop() {
            break prefix;
        }
        tail.push(name);
    };
    let mut result = resolved;
    for name in tail.into_iter().rev() {
        if name == ".." {
            result.pop();
        } else {
            result.push(name);
        }
    }
    result
}

/// `path` made absolute and with `.` and `..` resolved by name; symbolic links are not followed.
///
pub fn normalize(path: &Path) -> PathBuf {
    let mut normal = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                normal.pop();
            }
            Component::CurDir => {}
            other => normal.push(other),
        }
    }
    normal
}

/// The real path of `path` (relative to the real folder `folder`), refused when it leaves
/// `folder`.
///
/// # Errors
/// The path leads out of the folder.
pub fn inside(folder: &Path, path: &str) -> Result<PathBuf> {
    let full = real_path(&folder.join(path));
    if full.starts_with(folder) {
        Ok(full)
    } else {
        let shown = if path.is_empty() { "." } else { path };
        Err(Error::refused(format!(
            "{shown}: outside the workspace folder"
        )))
    }
}

/// True when the first bytes of a file hold a NUL, the test every text read uses.
#[must_use]
pub fn is_binary(head: &[u8]) -> bool {
    head[..head.len().min(BINARY_PROBE)].contains(&0)
}

/// The SHA-256 of the file's bytes, as hex.
///
/// # Errors
/// The file cannot be read.
pub fn file_hash(path: &Path) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let mut digest = Sha256::new();
    let mut block = vec![0u8; 1 << 16];
    loop {
        let n = file.read(&mut block)?;
        if n == 0 {
            return Ok(format!("{:x}", digest.finalize()));
        }
        digest.update(&block[..n]);
    }
}

/// The `dir` event of a workspace folder: folders first, hidden entries skipped.
///
/// # Errors
/// The path leaves the workspace or is not a folder in it.
pub fn listing(folder: &Path, path: &str) -> Result<Dir> {
    let full = inside(folder, path)?;
    if !full.is_dir() {
        let shown = if path.is_empty() { "." } else { path };
        return Err(Error::refused(format!(
            "folder not found in the workspace: {shown}"
        )));
    }
    let mut entries: Vec<(bool, String)> = Vec::new();
    for entry in fs::read_dir(&full)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with('.') {
            entries.push((fs::metadata(entry.path()).is_ok_and(|m| m.is_dir()), name));
        }
    }
    entries.sort_by_key(|(dir, name)| (!dir, name.to_lowercase(), name.clone()));
    let here = full
        .strip_prefix(folder)
        .map_or(String::new(), |p| p.to_string_lossy().into());
    let parent = here
        .rsplit_once('/')
        .map_or(String::new(), |(up, _)| up.to_owned());
    Ok(Dir {
        root: Root::Workspace,
        host: "local".into(),
        path: here,
        folder: Some(folder.to_string_lossy().into_owned()),
        parent,
        truncated: entries.len() > DIR_CAP,
        entries: entries
            .into_iter()
            .take(DIR_CAP)
            .map(|(dir, name)| DirEntry { name, dir })
            .collect(),
        tag: None,
    })
}

/// The `file` event of a workspace text file.
///
/// # Errors
/// The path leaves the workspace, is not a file, or is binary.
pub fn read(folder: &Path, path: &str) -> Result<FileEvent> {
    let full = inside(folder, path)?;
    if !full.is_file() {
        return Err(Error::refused(format!(
            "file not found in the workspace: {path}"
        )));
    }
    let mut raw = Vec::new();
    File::open(&full)?
        .take(FILE_CAP as u64)
        .read_to_end(&mut raw)?;
    if is_binary(&raw) {
        return Err(Error::refused(format!("not a text file: {path}")));
    }
    let size = fs::metadata(&full)?.len();
    Ok(FileEvent {
        root: Root::Workspace,
        host: "local".into(),
        path: path.into(),
        text: String::from_utf8_lossy(&raw).into_owned(),
        size,
        hash: file_hash(&full)?,
        truncated: size > FILE_CAP as u64,
        tag: None,
    })
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Replace the file `path` with `bytes` through a temporary name in its folder, so a failure
/// leaves the previous file; an existing file keeps its permissions.
///
/// # Errors
/// The file cannot be written or renamed into place.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let temporary = parent.join(format!(".skyde-save-{}-{n}", std::process::id()));
    let written = fs::write(&temporary, bytes).and_then(|()| {
        if let Ok(old) = fs::metadata(path) {
            fs::set_permissions(&temporary, old.permissions())?;
        }
        fs::rename(&temporary, path)
    });
    if written.is_err() {
        // the temporary may not exist (the write itself failed): nothing left to remove then
        let _ = fs::remove_file(&temporary);
    }
    written
}

/// What [`replace`] did: the new hash, and why the old content could not be kept as a version
/// when that failed (the file is written all the same).
#[derive(Debug)]
pub struct Replaced {
    /// The SHA-256 of the file now.
    pub hash: String,
    /// The reason no version of the old content was kept, when that failed.
    pub version_error: Option<String>,
}

/// Write `text` to the workspace file `path` through a temporary name in its folder, keeping
/// the file's permissions; the old content is first kept as a version and the write is entered
/// in the save journal, `caller` naming who asked (see `versions`); neither blocks the write. Nothing is written unless the file's hash is still `base` (`None`:
/// the file must not exist). This is the one write path of a user's file.
///
/// # Errors
/// The path leaves the workspace, is a folder, its folder is missing, or the file changed.
pub fn replace(
    folder: &Path,
    path: &str,
    bytes: &[u8],
    base: Option<&str>,
    caller: &str,
) -> Result<Replaced> {
    let full = inside(folder, path)?;
    if full.is_dir() {
        return Err(Error::refused(format!("{path}: is a folder")));
    }
    if full.parent().is_none_or(|p| !p.is_dir()) {
        return Err(Error::refused(format!(
            "{path}: folder not found in the workspace"
        )));
    }
    let current = if full.is_file() {
        Some(file_hash(&full)?)
    } else {
        None
    };
    if current.as_deref() != base {
        return Err(Error::Changed(format!(
            "{path}: changed on disk; reload it or keep your version"
        )));
    }
    let before = fs::metadata(&full).ok().map(|stat| stat.len());
    let kept = versions::keep(&full, bytes);
    write_atomic(&full, bytes)?;
    let version_error = kept
        .and(versions::journal(&full, before, bytes.len(), caller))
        .err()
        .map(|e| e.to_string());
    Ok(Replaced {
        hash: file_hash(&full)?,
        version_error,
    })
}

/// The SHA-256 of `path`, hashed again only when its stamp differs from the one `seen` holds
/// under `key`.
///
/// # Errors
/// The file cannot be read.
pub fn stamped_hash(path: &Path, key: &str, seen: &mut SeenCache) -> std::io::Result<String> {
    let stat = fs::metadata(path)?;
    let nanos = stat
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    let stamp = (nanos, stat.len());
    if let Some((_, hash)) = seen.get(key).filter(|(old, _)| *old == stamp) {
        return Ok(hash.clone());
    }
    let hash = file_hash(path)?;
    seen.insert(key.to_owned(), (stamp, hash.clone()));
    Ok(hash)
}

/// The hash of each workspace file in `paths` (`None` when missing or not a regular file),
/// hashing again only the files whose stamp differs from `seen`.
///
/// # Errors
/// A path leaves the workspace.
pub fn hashes(
    folder: &Path,
    paths: &[String],
    seen: &mut SeenCache,
) -> Result<Vec<Option<String>>> {
    let mut found = Vec::with_capacity(paths.len());
    for path in paths {
        let full = inside(folder, path)?;
        if fs::metadata(&full).is_ok_and(|stat| stat.is_file()) {
            found.push(Some(stamped_hash(&full, path, seen)?));
        } else {
            seen.remove(path);
            found.push(None);
        }
    }
    Ok(found)
}

/// True for a folder a search never enters (`relative` is its path from the searched root).
fn skipped(name: &str, relative: &Path) -> bool {
    SKIPPED_NAMES.contains(&name) || SKIPPED_PATHS.iter().any(|p| relative == Path::new(p))
}

/// Plain-text search of the workspace: at most [`SEARCH_MATCHES`] matches, and whether there
/// were more. Skips the folders [`skipped`] names, links, files over [`SEARCH_FILE_CAP`] and
/// binary files; the files of a folder come before its sub-folders, each sorted by name.
///
/// # Errors
/// A folder cannot be read.
pub fn search(folder: &Path, query: &str, case: bool) -> Result<(Vec<Match>, bool)> {
    let needle = if case {
        query.to_owned()
    } else {
        query.to_lowercase()
    };
    let mut matches = Vec::new();
    let truncated = search_in(folder, Path::new(""), &needle, case, &mut matches)?;
    Ok((matches, truncated))
}

fn search_in(
    root: &Path,
    relative: &Path,
    needle: &str,
    case: bool,
    matches: &mut Vec<Match>,
) -> Result<bool> {
    let mut files = Vec::new();
    let mut folders = Vec::new();
    for entry in fs::read_dir(root.join(relative))? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        match entry.file_type()? {
            kind if kind.is_dir() && !skipped(&name, &relative.join(&name)) => folders.push(name),
            kind if kind.is_file() => files.push(name),
            _ => {}
        }
    }
    files.sort();
    folders.sort();
    for name in files {
        let full = root.join(relative).join(&name);
        if fs::metadata(&full)?.len() > SEARCH_FILE_CAP {
            continue;
        }
        let raw = fs::read(&full)?;
        if is_binary(&raw) {
            continue;
        }
        let shown = relative.join(&name).to_string_lossy().into_owned();
        for (number, line) in String::from_utf8_lossy(&raw).lines().enumerate() {
            let hit = if case {
                line.contains(needle)
            } else {
                line.to_lowercase().contains(needle)
            };
            if !hit {
                continue;
            }
            if matches.len() == SEARCH_MATCHES {
                return Ok(true);
            }
            matches.push(Match {
                path: shown.clone(),
                line: u32::try_from(number + 1).unwrap_or(u32::MAX),
                text: line.chars().take(SEARCH_LINE_CAP).collect(),
            });
        }
    }
    for name in folders {
        if search_in(root, &relative.join(name), needle, case, matches)? {
            return Ok(true);
        }
    }
    Ok(false)
}
/// Every file of a source tree as (path relative to `folder` with `/`, absolute path), never
/// entering a folder a trust hash and a search skip by name; folders come in the order of their
/// sorted paths, files sorted within each.
///
/// # Errors
/// A folder cannot be read.
pub fn tree_files(folder: &Path) -> std::io::Result<Vec<(String, PathBuf)>> {
    let mut found = Vec::new();
    let mut pending = vec![String::new()];
    while let Some(relative) = pending.pop() {
        let (mut files, mut folders) = (Vec::new(), Vec::new());
        for entry in fs::read_dir(folder.join(&relative))? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = if relative.is_empty() {
                name.clone()
            } else {
                format!("{relative}/{name}")
            };
            let metadata = fs::metadata(entry.path())?;
            if metadata.is_dir() && !SKIPPED_NAMES.contains(&name.as_str()) {
                folders.push(path);
            } else if metadata.is_file() {
                files.push((path, entry.path()));
            }
        }
        files.sort();
        folders.sort_by(|a, b| b.cmp(a)); // a stack: the smallest path is taken next
        found.extend(files);
        pending.extend(folders);
    }
    Ok(found)
}

/// The names a host-side search command prunes, in the same words as [`search`] skips.
#[must_use]
pub fn skipped_for_find() -> (&'static [&'static str], &'static [&'static str]) {
    (&SKIPPED_NAMES, &SKIPPED_PATHS)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use super::*;

    fn folder() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let real = fs::canonicalize(dir.path()).unwrap();
        (dir, real)
    }

    #[test]
    fn a_path_or_a_link_that_leaves_the_folder_is_refused_by_name() {
        let (_guard, root) = folder();
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), root.join("escape")).unwrap();
        for bad in ["../x", "escape/x", "a/../../x"] {
            let error = inside(&root, bad).unwrap_err().to_string();
            assert_eq!(error, format!("{bad}: outside the workspace folder"));
        }
        assert!(inside(&root, "new/dir/f.txt").is_ok());
        assert_eq!(inside(&root, "").unwrap(), root);
    }

    #[test]
    fn a_write_needs_the_hash_it_was_read_at_and_keeps_the_mode() {
        let (_guard, root) = folder();
        let first = replace(&root, "a.sh", b"one\n", None, "test").unwrap().hash;
        let expected = format!("{:x}", Sha256::digest(b"one\n"));
        assert_eq!(first, expected);
        fs::set_permissions(
            root.join("a.sh"),
            std::os::unix::fs::PermissionsExt::from_mode(0o755),
        )
        .unwrap();
        replace(&root, "a.sh", b"two\n", Some(&first), "test").unwrap();
        let mode = std::os::unix::fs::PermissionsExt::mode(
            &fs::metadata(root.join("a.sh")).unwrap().permissions(),
        );
        assert_eq!(mode & 0o777, 0o755);
        for base in [Some(first.as_str()), None] {
            let error = replace(&root, "a.sh", b"x", base, "test")
                .unwrap_err()
                .to_string();
            assert_eq!(
                error,
                "a.sh: changed on disk; reload it or keep your version"
            );
        }
        assert_eq!(fs::read_to_string(root.join("a.sh")).unwrap(), "two\n");
    }

    #[test]
    fn a_search_skips_what_the_mirror_skips_and_stops_at_the_cap() {
        let (_guard, root) = folder();
        for (name, text) in [
            ("src/a.py", "alpha\nBeta\nalpha again\n"),
            (".git/c", "alpha\n"),
            ("node_modules/p/i.js", "alpha\n"),
            (".skyde/renders/1.txt", "alpha\n"),
            ("many.txt", &"hit\n".repeat(250)),
        ] {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        fs::write(root.join("bin"), b"alpha\0").unwrap();
        let (found, cut) = search(&root, "ALPHA", false).unwrap();
        let lines: Vec<_> = found.iter().map(|m| (m.path.as_str(), m.line)).collect();
        assert_eq!(lines, [("src/a.py", 1), ("src/a.py", 3)]);
        assert!(!cut);
        let (found, cut) = search(&root, "hit", true).unwrap();
        assert_eq!((found.len(), cut), (SEARCH_MATCHES, true));
    }

    #[test]
    fn a_listing_puts_folders_first_and_hides_dot_entries() {
        let (_guard, root) = folder();
        fs::create_dir_all(root.join("b/c")).unwrap();
        fs::write(root.join("A.txt"), "").unwrap();
        fs::write(root.join(".hidden"), "").unwrap();
        let top = listing(&root, "").unwrap();
        let names: Vec<_> = top
            .entries
            .iter()
            .map(|e| (e.name.as_str(), e.dir))
            .collect();
        assert_eq!(names, [("b", true), ("A.txt", false)]);
        let sub = listing(&root, "b/c").unwrap();
        assert_eq!((sub.path.as_str(), sub.parent.as_str()), ("b/c", "b"));
    }
}
