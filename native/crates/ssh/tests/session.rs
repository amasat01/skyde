//! The part's host-facing facts over this Mac: login prompts and the Pythons of a host.
#![allow(clippy::unwrap_used, reason = "a broken fixture fails the test loudly")]

mod support;

use std::sync::Arc;

use serde_json::json;
use skyde_core::protocol::events::AuthLine;
use skyde_core::shared::Connection;
use skyde_ssh::local::Local;
use skyde_ssh::prompts::Prompts;
use support::Fixture;

/// The fixture's host with the session connected to this Mac, home folder `home`.
fn on_this_mac(page: &Fixture, home: &std::path::Path) -> Connection {
    let target = serde_json::from_value(json!({"kind": "local", "host": "local"})).unwrap();
    let connection = Connection {
        target,
        transport: Arc::new(Local::new(home.to_owned())),
    };
    *page.host.connection.lock().unwrap() = Some(connection.clone());
    connection
}

#[tokio::test]
async fn a_prompt_is_asked_by_id_and_answered_by_auth_reply() {
    let mut page = Fixture::start(false).await;
    let prompts = Arc::new(Prompts::default());
    let asking = Arc::clone(&prompts);
    let host = Arc::clone(&page.host);
    let line = AuthLine {
        text: "Password:".into(),
        echo: false,
    };
    let asked = tokio::spawn(async move { asking.ask(&host, "box", "Password", vec![line]).await });
    let prompt = page.next("auth_prompt").await;
    assert_eq!(prompt["title"], "Password");
    assert_eq!(
        prompt["prompts"],
        json!([{"text": "Password:", "echo": false}])
    );
    prompts.reply(prompt["id"].as_u64().unwrap(), vec!["s3cret".into()]);
    assert_eq!(
        asked.await.unwrap().unwrap(),
        Some(vec!["s3cret".to_owned()])
    );
}

#[tokio::test]
async fn an_empty_reply_declines_a_withdrawn_prompt_fails_and_each_id_is_new() {
    let mut page = Fixture::start(false).await;
    let prompts = Arc::new(Prompts::default());
    let mut ids = Vec::new();
    for withdrawn in [false, true] {
        let (asking, host) = (Arc::clone(&prompts), Arc::clone(&page.host));
        let asked = tokio::spawn(async move { asking.ask(&host, "box", "Code", Vec::new()).await });
        let id = page.next("auth_prompt").await["id"].as_u64().unwrap();
        ids.push(id);
        if withdrawn {
            prompts.cancel_for(&page.host, "box");
            let error = asked.await.unwrap().unwrap_err();
            assert_eq!(error.to_string(), "the login to box was cancelled");
            assert_eq!(page.next("auth_cancel").await["id"].as_u64(), Some(id));
        } else {
            prompts.reply(id, Vec::new());
            assert_eq!(asked.await.unwrap().unwrap(), None);
        }
    }
    prompts.reply(ids[0], vec!["late".into()]); // an answered id is ignored
    assert_ne!(ids[0], ids[1]);
}

#[tokio::test]
async fn list_pythons_names_each_environment_of_the_host_once() {
    let mut page = Fixture::start(false).await;
    let home = tempfile::tempdir().unwrap();
    let venv = home.path().join(".venvs/plain");
    let made = std::process::Command::new("python3")
        .args(["-m", "venv", "--without-pip"])
        .arg(&venv)
        .status()
        .unwrap();
    assert!(made.success());
    on_this_mac(&page, home.path());
    page.op(json!({"op": "list_pythons", "target": {"kind": "local", "host": "local"}}))
        .await;
    let found = page.next("pythons").await;
    assert_eq!(found["host"], "local");
    let items = found["items"].as_array().unwrap();
    let plain = items.iter().find(|i| i["label"] == "venv plain").unwrap();
    assert_eq!(plain["ipykernel"], false);
    assert!(
        plain["path"]
            .as_str()
            .unwrap()
            .ends_with("/.venvs/plain/bin/python")
    );
    let paths: std::collections::HashSet<_> = items.iter().map(|i| i["path"].clone()).collect();
    assert_eq!(paths.len(), items.len());
}
