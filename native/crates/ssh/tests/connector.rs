//! The connector opens a local transport for a `local` target and refuses an `ssh` target that
//! names no host.
#![allow(clippy::unwrap_used, reason = "a broken fixture fails the test loudly")]

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::json;
use skyde_core::protocol::Target;
use skyde_core::shared::Connector;
use skyde_core::transport::RUN_TIMEOUT;
use skyde_core::{Config, Host, Registry};
use skyde_ssh::auth::Asker;
use skyde_ssh::connector::Machines;
use skyde_ssh::prompts::Prompts;

fn machines(home: PathBuf) -> Machines {
    let config = Config {
        frontend: std::env::temp_dir(),
        token: "t".into(),
        state_dir: std::env::temp_dir(),
        deck: None,
        plugins: std::env::temp_dir(),
        share_bind: None,
        appearance: false,
        open_window: false,
        python: "python3".into(),
    };
    let host = Host::new(config, Registry::default());
    Machines::new(home, Asker::new(Arc::new(Prompts::default()), &host))
}

#[tokio::test]
async fn a_local_target_gets_a_transport_on_the_home_folder() {
    let home = tempfile::tempdir().unwrap().keep().canonicalize().unwrap();
    let target: Target = serde_json::from_value(json!({"kind": "local"})).unwrap();
    let transport = machines(home.clone()).open(&target).await.unwrap();
    let out = transport.run("pwd", None, RUN_TIMEOUT).await.unwrap();
    assert_eq!(out.stdout.trim(), home.to_str().unwrap());
    std::fs::remove_dir_all(home).unwrap();
}

#[tokio::test]
async fn an_ssh_target_without_an_alias_is_refused_by_name() {
    let target: Target = serde_json::from_value(json!({"kind": "ssh"})).unwrap();
    let error = machines("/".into()).open(&target).await.err().unwrap();
    assert!(
        error.to_string().contains("needs the alias of a host"),
        "{error}"
    );
}
