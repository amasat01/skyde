//! Scratch space under the app's transfer folder, and the random names it and the download links
//! use.

use std::fmt::Write;
use std::path::PathBuf;

use skyde_core::Config;

/// A folder under the transfer area, removed when dropped (the body of an upload, a pulled
/// download or a file being sent to a mirror lives there).
pub struct Scratch(pub PathBuf);

impl Scratch {
    /// A new, not yet created, folder under `<state dir>/transfer`; the area itself is made.
    ///
    /// # Errors
    /// The transfer area cannot be made.
    pub fn new(config: &Config) -> std::io::Result<Self> {
        let area = config.state_dir.join("transfer");
        std::fs::create_dir_all(&area)?;
        Ok(Self(area.join(format!("t-{}", nonce()))))
    }

    /// Make the folder.
    ///
    /// # Errors
    /// The folder cannot be made.
    pub fn create(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.0)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // the folder may never have been made; a leftover costs only disk space
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// 16 random bytes as hex.
#[must_use]
pub fn nonce() -> String {
    let mut bytes = [0u8; 16];
    // without a random source a link could be guessed: refuse rather than hand one out
    getrandom::fill(&mut bytes).expect("the system's random source");
    bytes.iter().fold(String::new(), |mut hex, b| {
        let _ = write!(hex, "{b:02x}"); // writing to a String cannot fail
        hex
    })
}
