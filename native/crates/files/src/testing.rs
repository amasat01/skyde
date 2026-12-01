//! Test support: a host that has no plugins, no page and no connection, keeping its state under
//! a folder the test owns.

use std::path::Path;
use std::sync::Arc;

use skyde_core::{Config, Host, Registry};

/// A host whose state folder is `state`.
pub fn host(state: &Path) -> Arc<Host> {
    let config = Config {
        frontend: "frontend".into(),
        token: "t".into(),
        state_dir: state.to_owned(),
        deck: None,
        plugins: "plugins".into(),
        share_bind: None,
        appearance: false,
        open_window: false,
        python: "python3".into(),
    };
    Host::new(config, Registry::default())
}
