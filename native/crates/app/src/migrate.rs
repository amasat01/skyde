//! What this app adopts from an earlier release at start, before anything reads the new paths:
//! the user data, cache and the webview's storage and caches moved to the product's new name.
//! The webview is created later, so its storage is moved before it can open the old one.

use std::path::Path;

use skyde_core::legacy::{Adoption, adopt};

/// The folders an earlier release used, each with its new name, relative to the home folder.
const FOLDERS: [(&str, &str); 4] = [
    (".mac_visualize", ".skyde"),
    (".cache/mac_visualize", ".cache/skyde"),
    (
        "Library/WebKit/app.mac-visualize",
        "Library/WebKit/app.skyde",
    ),
    (
        "Library/Caches/app.mac-visualize",
        "Library/Caches/app.skyde",
    ),
];

/// Move each old folder of `home` to its new name when the new one is absent. What the user
/// should be told comes back as messages for the first page: an old folder left beside a new
/// one, or a folder that could not be moved.
#[must_use]
pub fn adopt_folders(home: &Path) -> Vec<String> {
    let mut notices = Vec::new();
    for (old, new) in FOLDERS {
        let (old, new) = (home.join(old), home.join(new));
        match adopt(&old, &new) {
            Ok(Adoption::Absent | Adoption::Moved) => {}
            Ok(Adoption::Kept) => notices.push(format!(
                "{} is left over from an earlier release; {} is used and the old folder can be deleted",
                old.display(),
                new.display()
            )),
            Err(error) => notices.push(format!(
                "cannot move {} to {}: {error}",
                old.display(),
                new.display()
            )),
        }
    }
    notices
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use super::*;

    fn plant(home: &Path, relative: &str, text: &str) {
        let folder = home.join(relative);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("file"), text).unwrap();
    }

    fn text(home: &Path, relative: &str) -> String {
        std::fs::read_to_string(home.join(relative).join("file")).unwrap()
    }

    #[test]
    fn every_old_folder_moves_to_its_new_name() {
        let home = tempfile::tempdir().unwrap();
        for (old, _) in FOLDERS {
            plant(home.path(), old, old);
        }
        assert_eq!(adopt_folders(home.path()), Vec::<String>::new());
        for (old, new) in FOLDERS {
            assert!(!home.path().join(old).exists(), "{old} is still there");
            assert_eq!(text(home.path(), new), old);
        }
    }

    #[test]
    fn a_pair_with_both_folders_keeps_the_new_one_and_names_the_old_once() {
        let home = tempfile::tempdir().unwrap();
        plant(home.path(), ".mac_visualize", "old");
        plant(home.path(), ".skyde", "new");
        plant(home.path(), ".cache/mac_visualize", "cache");
        let notices = adopt_folders(home.path());
        assert_eq!(notices.len(), 1);
        assert!(notices[0].contains(".mac_visualize"));
        assert_eq!(text(home.path(), ".skyde"), "new");
        assert_eq!(text(home.path(), ".mac_visualize"), "old");
        assert_eq!(text(home.path(), ".cache/skyde"), "cache"); // the other pairs still moved
    }

    #[test]
    fn a_home_without_old_folders_is_left_alone() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(adopt_folders(home.path()), Vec::<String>::new());
        assert!(std::fs::read_dir(home.path()).unwrap().next().is_none());
    }
}
