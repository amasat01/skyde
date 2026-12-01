//! The trust list: what the user confirmed may run code on this Mac, kept in one JSON file. The
//! hosts the user allowed on their private network are kept the same way, in a file of their own
//! (`private_sites`).
//!
//! A key names a deck, a template, a python and the SHA-256 of the template folder (or, for a
//! plugin's service, the workspace, the plugin's id and version, and the SHA-256 of its service
//! folder): changed code is not what the user trusted. The file holds a sorted list of keys,
//! written exactly as the Python host writes it (and so readable by it), replaced atomically
//! and private to the user (0600), because it decides what may execute code here.

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::pyrepr::json_string;

/// Counts the temporary files of this process, so two writes never share a name.
static WRITES: AtomicU64 = AtomicU64::new(0);

/// The persistent set of trusted keys.
#[derive(Debug)]
pub(crate) struct Trust {
    path: PathBuf,
    /// Held across a read-modify-write, so two grants never lose each other.
    writing: Mutex<()>,
}

impl Trust {
    /// The trust list kept in the file `path` (created at the first grant).
    pub(crate) fn new(path: PathBuf) -> Self {
        Self {
            path,
            writing: Mutex::new(()),
        }
    }

    /// The key of a `deck`, `template`, `python` and `conf` (the SHA-256 of the template folder,
    /// "" for none) combination: the JSON list of the four, as Python writes it.
    fn key(deck: &str, template: &str, python: &str, conf: &str) -> String {
        let parts: Vec<String> = [deck, template, python, conf].map(json_string).into();
        format!("[{}]", parts.join(", "))
    }

    /// The keys of the file; a missing or damaged file means nothing is trusted yet.
    pub(crate) fn load(&self) -> BTreeSet<String> {
        let keys = fs::read_to_string(&self.path)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok());
        match keys {
            Some(Value::Array(keys)) => keys
                .into_iter()
                .filter_map(|key| key.as_str().map(str::to_owned))
                .collect(),
            _ => BTreeSet::new(),
        }
    }

    /// True when the user already confirmed exactly this combination.
    pub(crate) fn has(&self, deck: &str, template: &str, python: &str, conf: &str) -> bool {
        self.load()
            .contains(&Self::key(deck, template, python, conf))
    }

    /// Remember the user's confirmation of this combination.
    ///
    /// # Errors
    /// The file cannot be written.
    pub(crate) fn grant(
        &self,
        deck: &str,
        template: &str,
        python: &str,
        conf: &str,
    ) -> std::io::Result<()> {
        self.insert(Self::key(deck, template, python, conf))
    }

    /// Add `key` to the file, which stays the sorted list of its keys.
    ///
    /// # Errors
    /// The file cannot be written.
    pub(crate) fn insert(&self, key: String) -> std::io::Result<()> {
        let _writing = self
            .writing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut keys = self.load();
        keys.insert(key);
        let folder = self.path.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(folder)?;
        let temporary = folder.join(format!(
            ".trust-{}-{}",
            std::process::id(),
            WRITES.fetch_add(1, Ordering::Relaxed)
        ));
        let quoted: Vec<String> = keys.iter().map(|key| json_string(key)).collect();
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)?;
        file.write_all(format!("[{}]", quoted.join(", ")).as_bytes())?;
        drop(file);
        fs::rename(&temporary, &self.path)
    }
}

/// The SHA-256 over the names and bytes of every file under `folder`, as lowercase hex: what
/// the user trusts of a plugin's service. Folders are walked in name order and `__pycache__`
/// is left out, so a compiled cache never changes it.
///
/// # Errors
/// A file or folder under `folder` cannot be read.
pub(crate) fn folder_digest(folder: &Path) -> std::io::Result<String> {
    let mut digest = Sha256::new();
    add_folder(&mut digest, folder, folder)?;
    Ok(crate::hex(&digest.finalize()))
}

fn add_folder(digest: &mut Sha256, base: &Path, folder: &Path) -> std::io::Result<()> {
    let mut entries: Vec<_> = fs::read_dir(folder)?.collect::<Result<_, _>>()?;
    entries.sort_by_key(fs::DirEntry::file_name);
    let (folders, files): (Vec<_>, Vec<_>) =
        entries.into_iter().partition(|entry| entry.path().is_dir());
    // the file names of a folder come before what lies in its sub-folders, as os.walk has it
    for entry in files {
        let path = entry.path();
        let relative = path.strip_prefix(base).unwrap_or(&path);
        digest.update(relative.to_string_lossy().as_bytes());
        digest.update([0]);
        digest.update(fs::read(&path)?);
    }
    for entry in folders {
        if entry.file_name() != "__pycache__" {
            add_folder(digest, base, &entry.path())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("skyde-trust-{name}-{}", std::process::id()));
        drop(fs::remove_dir_all(&folder));
        folder
    }

    #[test]
    fn a_grant_covers_exactly_its_combination_and_the_file_is_private() {
        let folder = scratch("grant");
        let trust = Trust::new(folder.join("trust.json"));
        assert!(!trust.has("/w/d.md", "tpl", "/py", "abc"));
        trust.grant("/w/d.md", "tpl", "/py", "abc").unwrap();
        assert!(trust.has("/w/d.md", "tpl", "/py", "abc"));
        assert!(!trust.has("/w/d.md", "other", "/py", "abc"));
        assert!(!trust.has("/w/d.md", "tpl", "/py", "changed"));
        let mode = fs::metadata(folder.join("trust.json"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        drop(fs::remove_dir_all(&folder));
    }

    #[test]
    fn the_file_is_the_sorted_json_list_the_python_host_writes() {
        let folder = scratch("format");
        let trust = Trust::new(folder.join("trust.json"));
        trust.grant("é", "b", "", "").unwrap();
        trust.grant("a", "b", "", "").unwrap();
        let text = fs::read_to_string(folder.join("trust.json")).unwrap();
        // the oracle: Python's json.dumps(sorted(keys)), where the escaped é sorts before a
        assert_eq!(
            text,
            r#"["[\"\\u00e9\", \"b\", \"\", \"\"]", "[\"a\", \"b\", \"\", \"\"]"]"#
        );
        drop(fs::remove_dir_all(&folder));
    }

    #[test]
    fn a_damaged_file_trusts_nothing() {
        let folder = scratch("damaged");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("trust.json"), "{").unwrap();
        assert!(!Trust::new(folder.join("trust.json")).has("a", "b", "c", "d"));
        drop(fs::remove_dir_all(&folder));
    }

    #[test]
    fn a_changed_file_changes_the_folder_digest_but_a_bytecode_cache_does_not() {
        let folder = scratch("digest");
        fs::create_dir_all(folder.join("__pycache__")).unwrap();
        fs::write(folder.join("a.py"), "1").unwrap();
        let first = folder_digest(&folder).unwrap();
        fs::write(folder.join("__pycache__/a.pyc"), "x").unwrap();
        assert_eq!(folder_digest(&folder).unwrap(), first);
        fs::write(folder.join("a.py"), "2").unwrap();
        assert_ne!(folder_digest(&folder).unwrap(), first);
        drop(fs::remove_dir_all(&folder));
    }
}
