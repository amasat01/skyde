//! The registry of decks that moved into a workspace.
//!
//! It lives in the app's state folder, never beside a deck. Opening the original again then shows
//! where its workspace is, so two copies are not edited by mistake.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use skyde_core::error::Result;

use crate::local::write_atomic;

/// The deck (resolved path) to the workspace folder it was made into.
pub struct Moved(PathBuf);

impl Moved {
    /// The registry kept in the JSON file `path` (made on the first record).
    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        Self(path)
    }

    /// The map; a missing or damaged file means nothing moved.
    fn load(&self) -> HashMap<String, String> {
        std::fs::read_to_string(&self.0)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }
    /// Remember that `deck` now lives in the workspace at `workspace_folder`.
    ///
    /// # Errors
    /// The registry cannot be written.
    pub fn record(&self, deck: &Path, workspace_folder: &Path) -> Result<()> {
        let mut map = self.load();
        map.insert(
            deck.to_string_lossy().into(),
            workspace_folder.to_string_lossy().into(),
        );
        if let Some(parent) = self.0.parent() {
            std::fs::create_dir_all(parent)?;
        }
        write_atomic(&self.0, serde_json::to_string_pretty(&map)?.as_bytes())?;
        Ok(())
    }

    /// The workspace folder `deck` moved to, or `None` (also when that folder is gone).
    #[must_use]
    pub fn moved_to(&self, deck: &Path) -> Option<String> {
        self.load()
            .remove(deck.to_string_lossy().as_ref())
            .filter(|folder| Path::new(folder).is_dir())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use super::*;

    #[test]
    fn a_moved_deck_is_found_until_its_workspace_folder_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        let registry = Moved::new(dir.path().join("state/moved.json"));
        let (deck, home) = (dir.path().join("talk.md"), dir.path().join("ws"));
        assert_eq!(registry.moved_to(&deck), None);
        registry.record(&deck, &home).unwrap();
        assert_eq!(registry.moved_to(&deck), None); // the folder does not exist yet
        std::fs::create_dir(&home).unwrap();
        assert_eq!(
            registry.moved_to(&deck),
            Some(home.to_string_lossy().into())
        );
    }
}
