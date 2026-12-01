//! Source trees as a trust decision sees them: their files in a fixed order and one hash.

use std::fs;
use std::path::{Component, Path, PathBuf};

use sha2::{Digest, Sha256};

/// Folders a trust hash ignores: version control and caches that are rebuilt.
pub(crate) const TRUST_TREE_SKIP: [&str; 3] = [".git", "node_modules", "__pycache__"];

/// Every file under `root` as a path relative to it, never entering a folder named in `skip`.
/// Folders come in the order of their sorted paths, files sorted within each; a link to a
/// folder is not entered.
pub(crate) fn tree_files(root: &Path, skip: &[&str]) -> Vec<String> {
    let mut folders: Vec<(String, Vec<String>)> = Vec::new();
    let mut open = vec![root.to_path_buf()];
    while let Some(folder) = open.pop() {
        let mut files = Vec::new();
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                let linked = entry.file_type().is_ok_and(|kind| kind.is_symlink());
                if !linked && !skip.contains(&name.as_str()) {
                    open.push(path);
                }
            } else {
                files.push(name);
            }
        }
        files.sort();
        folders.push((folder.to_string_lossy().into_owned(), files));
    }
    folders.sort();
    let mut listed = Vec::new();
    for (folder, files) in folders {
        for name in files {
            let full = Path::new(&folder).join(name);
            listed.push(
                full.strip_prefix(root)
                    .unwrap_or(&full)
                    .to_string_lossy()
                    .into_owned(),
            );
        }
    }
    listed
}

/// The SHA-256 over the names and contents of every file under `root` a trust decision covers:
/// the whole folder, a prebuilt `_build` too, except [`TRUST_TREE_SKIP`].
///
/// # Errors
/// A file cannot be read.
pub(crate) fn tree_hash(root: &Path) -> std::io::Result<String> {
    let mut digest = Sha256::new();
    for relative in tree_files(root, &TRUST_TREE_SKIP) {
        digest.update(relative.as_bytes());
        digest.update([0]);
        digest.update(Sha256::digest(fs::read(root.join(&relative))?));
    }
    Ok(crate::hex(&digest.finalize()))
}

/// `path` with its links resolved as far as it exists (the rest, such as a deck not yet
/// written, is kept as given) and `.` and `..` folded away.
pub(crate) fn realpath(path: &Path) -> PathBuf {
    let mut resolved = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                resolved.pop();
            }
            Component::CurDir => {}
            Component::Normal(name) => {
                resolved.push(name);
                if let Ok(real) = fs::canonicalize(&resolved) {
                    resolved = real;
                }
            }
            other => resolved.push(other),
        }
    }
    resolved
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("skyde-tree-{name}-{}", std::process::id()));
        drop(fs::remove_dir_all(&folder));
        fs::create_dir_all(folder.join("_ext")).unwrap();
        fs::create_dir_all(folder.join("node_modules")).unwrap();
        fs::write(folder.join("conf.py"), "x").unwrap();
        fs::write(folder.join("_ext/helper.py"), "1").unwrap();
        fs::write(folder.join("node_modules/p.js"), "1").unwrap();
        folder
    }

    #[test]
    fn a_skipped_folder_is_not_listed_and_a_changed_file_changes_the_hash() {
        let root = scratch("hash");
        assert_eq!(
            tree_files(&root, &TRUST_TREE_SKIP),
            ["conf.py", "_ext/helper.py"]
        );
        let first = tree_hash(&root).unwrap();
        fs::write(root.join("node_modules/p.js"), "2").unwrap();
        assert_eq!(tree_hash(&root).unwrap(), first);
        fs::write(root.join("_ext/helper.py"), "2").unwrap();
        assert_ne!(tree_hash(&root).unwrap(), first);
        assert_eq!(
            tree_files(&root, &["_ext"]),
            ["conf.py", "node_modules/p.js"]
        );
        drop(fs::remove_dir_all(&root));
    }

    #[test]
    fn a_path_that_does_not_exist_is_resolved_as_far_as_it_does() {
        let root = scratch("real");
        let real = fs::canonicalize(&root).unwrap();
        assert_eq!(realpath(&root.join("a/../d.md")), real.join("d.md"));
        drop(fs::remove_dir_all(&root));
    }
}
