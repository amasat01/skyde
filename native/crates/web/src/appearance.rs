//! The Mac's appearance settings, read from its defaults and sent to the pages as `appearance`.
//!
//! Three values drive the Glass theme: the Liquid Glass choice (Clear or Tinted), Reduce
//! transparency and the accent colour. They exist only on macOS; elsewhere, or when the host was
//! started without reading them, no event is sent.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};
use skyde_core::Host;
use tokio::process::Command;

/// Seconds between two reads while a page is open (`defaults` is three short processes).
const POLL: Duration = Duration::from_secs(3);
/// Seconds a `defaults` run may take before the read is given up.
const READ_TIMEOUT: Duration = Duration::from_secs(5);
/// The global `AppleAccentColor` values (absent means blue) and the colours macOS shows for them.
const ACCENTS: [(&str, &str); 8] = [
    ("-1", "#8C8C8C"),
    ("0", "#FF5257"),
    ("1", "#F7821B"),
    ("2", "#FFC600"),
    ("3", "#62BA46"),
    ("4", "#007AFF"),
    ("5", "#953DFF"),
    ("6", "#F74F9E"),
];

/// The value of `key` in `domain` (`NSGlobalDomain` for the global one); `None` when unset.
async fn read_default(domain: &str, key: &str) -> std::io::Result<Option<String>> {
    let mut defaults = Command::new("defaults");
    defaults.args(["read", domain, key]).kill_on_drop(true);
    let out = tokio::time::timeout(READ_TIMEOUT, defaults.output())
        .await
        .map_err(|_| {
            std::io::Error::new(std::io::ErrorKind::TimedOut, "`defaults` did not answer")
        })??;
    Ok(out
        .status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned()))
}

/// The `appearance` event for the settings now. Fields: `glass` (`clear` or `tinted`),
/// `reduce_transparency` (bool) and `accent` (`#RRGGBB`), each null when the Mac does not say.
async fn snapshot() -> std::io::Result<Value> {
    let reduce = read_default("com.apple.universalaccess", "reduceTransparency").await?;
    let glass = read_default("NSGlobalDomain", "NSGlassDiffusionSetting").await?;
    let accent = read_default("NSGlobalDomain", "AppleAccentColor").await?;
    let accent = accent.unwrap_or_else(|| "4".to_owned());
    Ok(json!({
        "ev": "appearance",
        "glass": glass.as_deref().and_then(|g| match g { "0" => Some("clear"), "1" => Some("tinted"), _ => None }),
        "reduce_transparency": reduce.map(|r| r == "1"),
        "accent": ACCENTS.iter().find(|(code, _)| *code == accent).map(|(_, colour)| *colour),
    }))
}

/// Keeps the Mac's appearance event up to date.
pub struct Appearance {
    enabled: bool,
    failing: Mutex<bool>,
}

impl Appearance {
    /// A reader that works when `enabled` and the machine is a Mac.
    #[must_use]
    pub fn new(enabled: bool) -> Arc<Self> {
        Arc::new(Self {
            enabled: enabled && cfg!(target_os = "macos"),
            failing: Mutex::new(false),
        })
    }

    /// The event for what the settings are now; `None` when they are not read, or cannot be. Only
    /// the watcher keeps the last value it broadcast, so a page that connects never hides a
    /// change from the pages already open.
    pub async fn current(&self) -> Option<Value> {
        if !self.enabled {
            return None;
        }
        let read = snapshot().await;
        let mut failing = self.failing.lock().unwrap_or_else(PoisonError::into_inner);
        match read {
            Ok(event) => {
                *failing = false;
                Some(event)
            }
            Err(error) => {
                if !*failing {
                    // said once per outage, not every poll
                    eprintln!("skyde-host: appearance settings cannot be read: {error}");
                }
                *failing = true;
                None
            }
        }
    }

    /// Compare the settings every [`POLL`] while a page is open and broadcast a change. A poll that
    /// cannot read the settings is skipped: the watcher keeps its last value and tries again.
    pub async fn watch(self: Arc<Self>, host: Arc<Host>) {
        if !self.enabled {
            return;
        }
        let mut last = self.current().await;
        loop {
            tokio::time::sleep(POLL).await;
            if host.pages.all().is_empty() {
                continue;
            }
            let Some(event) = self.current().await else {
                continue;
            };
            if last.as_ref().is_some_and(|before| *before != event) {
                host.emit(&event);
            }
            last = Some(event);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_host_started_without_the_option_sends_nothing() {
        assert_eq!(Appearance::new(false).current().await, None);
    }

    #[test]
    fn every_accent_code_has_its_own_colour() {
        let colours: std::collections::HashSet<_> =
            ACCENTS.iter().map(|(_, colour)| *colour).collect();
        assert_eq!(colours.len(), ACCENTS.len());
    }
}
