//! The folders an earlier release kept under its old product name, and the one rule that adopts
//! them: a folder moves to its new name when nothing is there yet, so no user data is lost.

use std::io;
use std::path::Path;

/// What [`adopt`] found and did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Adoption {
    /// There was no old folder: nothing to do.
    Absent,
    /// The old folder was renamed to the new name (same volume, so nothing was copied).
    Moved,
    /// Both exist: the new one is kept as it is and the old one is left for the user to deal with.
    Kept,
}

/// Rename `old` to `new` when `old` exists and `new` does not.
///
/// # Errors
/// The rename failed (for instance the parent of `new` is not writable).
pub fn adopt(old: &Path, new: &Path) -> io::Result<Adoption> {
    if old.symlink_metadata().is_err() {
        return Ok(Adoption::Absent);
    }
    if new.symlink_metadata().is_ok() {
        return Ok(Adoption::Kept);
    }
    std::fs::rename(old, new)?;
    Ok(Adoption::Moved)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use super::*;

    #[test]
    fn an_old_folder_moves_when_the_new_name_is_free() {
        let dir = tempfile::tempdir().unwrap();
        let (old, new) = (dir.path().join("old"), dir.path().join("new"));
        std::fs::create_dir(&old).unwrap();
        std::fs::write(old.join("data"), "kept").unwrap();
        assert_eq!(adopt(&old, &new).unwrap(), Adoption::Moved);
        assert!(!old.exists());
        assert_eq!(std::fs::read_to_string(new.join("data")).unwrap(), "kept");
    }

    #[test]
    fn with_both_folders_the_new_one_is_kept_and_the_old_one_stays() {
        let dir = tempfile::tempdir().unwrap();
        let (old, new) = (dir.path().join("old"), dir.path().join("new"));
        for folder in [&old, &new] {
            std::fs::create_dir(folder).unwrap();
            std::fs::write(folder.join("data"), folder.to_string_lossy().as_bytes()).unwrap();
        }
        assert_eq!(adopt(&old, &new).unwrap(), Adoption::Kept);
        assert!(
            std::fs::read_to_string(old.join("data"))
                .unwrap()
                .ends_with("old")
        );
        assert!(
            std::fs::read_to_string(new.join("data"))
                .unwrap()
                .ends_with("new")
        );
    }

    #[test]
    fn without_an_old_folder_nothing_happens() {
        let dir = tempfile::tempdir().unwrap();
        let new = dir.path().join("new");
        assert_eq!(
            adopt(&dir.path().join("old"), &new).unwrap(),
            Adoption::Absent
        );
        assert!(!new.exists());
    }
}
