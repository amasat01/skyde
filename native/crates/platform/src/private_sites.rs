//! The site hosts the user allowed on their private network, kept in `private_sites.json` next
//! to the trust list: a web theme or site on such a host is read only after the user said yes
//! for that host. The file has the trust list's form and care (a sorted JSON list, replaced
//! atomically, private to the user), so it is one store of keys with two files, not a second
//! mechanism.

use std::collections::BTreeSet;
use std::path::PathBuf;

use skyde_core::shared;

use crate::trust::Trust;

/// The allowed host names, lower case and without a port.
#[derive(Debug)]
pub(crate) struct PrivateSites(Trust);

impl PrivateSites {
    /// The allowed hosts kept in the file `path` (created at the first grant).
    pub(crate) fn new(path: PathBuf) -> Self {
        Self(Trust::new(path))
    }

    /// Allow `host`: only the user's answer in the app's dialog calls this (through the guarded
    /// route).
    ///
    /// # Errors
    /// `host` is not a host name or address, or the file cannot be written.
    pub(crate) fn grant(&self, host: &str) -> std::io::Result<()> {
        let host = host.to_ascii_lowercase();
        let fits = !host.is_empty()
            && host
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'));
        if !fits {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!("{host:?} is not a host name"),
            ));
        }
        self.0.insert(host)
    }
}

impl shared::PrivateSites for PrivateSites {
    fn allowed(&self) -> BTreeSet<String> {
        self.0.load()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use std::fs;

    use skyde_core::shared::PrivateSites as _;

    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("skyde-private-sites-{name}-{}", std::process::id()));
        drop(fs::remove_dir_all(&folder));
        folder
    }

    #[test]
    fn a_grant_is_kept_lower_case_and_survives_a_new_store_instance() {
        let folder = scratch("keep");
        let file = folder.join("private_sites.json");
        assert!(PrivateSites::new(file.clone()).allowed().is_empty());
        PrivateSites::new(file.clone())
            .grant("NAS.Example")
            .unwrap();
        PrivateSites::new(file.clone()).grant("10.0.0.5").unwrap();
        let again = PrivateSites::new(file.clone());
        assert_eq!(
            again.allowed(),
            BTreeSet::from(["10.0.0.5".to_owned(), "nas.example".to_owned()])
        );
        assert_eq!(
            fs::read_to_string(file).unwrap(),
            r#"["10.0.0.5", "nas.example"]"#
        );
        drop(fs::remove_dir_all(&folder));
    }

    #[test]
    fn a_string_that_is_no_host_is_refused() {
        let folder = scratch("bad");
        let sites = PrivateSites::new(folder.join("private_sites.json"));
        for bad in ["", "a b", "http://x", "x/y", "x@y", "x?y"] {
            assert!(sites.grant(bad).is_err(), "{bad:?}");
        }
        assert!(sites.allowed().is_empty());
        drop(fs::remove_dir_all(&folder));
    }
}
