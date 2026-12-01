//! A page's ordered ops (keystrokes) run one after another in the order the page sent them, and
//! never hold back its other ops.
#![allow(clippy::unwrap_used, reason = "a broken fixture fails the test loudly")]

use std::sync::Arc;
use std::time::Duration;

use futures::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use skyde_core::protocol::Op;
use skyde_core::{Config, Host, Registry};
use tokio_tungstenite::tungstenite::Message;

const TOKEN: &str = "tok";

/// An ordered op that waits `wait_ms`, then announces `name`.
#[derive(Deserialize)]
struct Step {
    name: String,
    wait_ms: u64,
}

impl Op for Step {
    const NAME: &'static str = "test_step";
}

/// An ordinary op that announces `name` at once.
#[derive(Deserialize)]
struct Quick {
    name: String,
}

impl Op for Quick {
    const NAME: &'static str = "test_quick";
}

fn announce(host: &Host, name: &str) {
    host.emit(&json!({"ev": "step", "name": name}));
}

fn host() -> Arc<Host> {
    let config = Config {
        frontend: std::env::temp_dir(),
        token: TOKEN.into(),
        state_dir: std::env::temp_dir(),
        deck: None,
        plugins: std::env::temp_dir(),
        share_bind: None,
        appearance: false,
        open_window: false,
        python: "python3".into(),
    };
    let mut registry = Registry::default();
    registry.ordered_op(|op: Step, call| async move {
        tokio::time::sleep(Duration::from_millis(op.wait_ms)).await;
        announce(&call.host, &op.name);
        Ok(())
    });
    registry.op(|op: Quick, call| async move {
        announce(&call.host, &op.name);
        Ok(())
    });
    Host::new(config, registry)
}

#[tokio::test]
async fn ordered_ops_keep_their_order_and_other_ops_overtake_them() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(skyde_core::server::serve(
        host(),
        listener,
        std::future::pending(),
    ));
    let url = format!("ws://{address}/ws?token={TOKEN}");
    let (mut socket, _) = tokio_tungstenite::connect_async(url).await.unwrap();
    for message in [
        json!({"op": "test_step", "name": "first", "wait_ms": 200}),
        json!({"op": "test_step", "name": "second", "wait_ms": 0}),
        json!({"op": "test_quick", "name": "quick"}),
    ] {
        socket
            .send(Message::text(message.to_string()))
            .await
            .unwrap();
    }
    let mut names = Vec::new();
    while names.len() < 3 {
        if let Message::Text(text) = socket.next().await.unwrap().unwrap() {
            let event: Value = serde_json::from_str(&text).unwrap();
            if event["ev"] == "step" {
                names.push(event["name"].as_str().unwrap().to_owned());
            }
        }
    }
    assert_eq!(names, ["quick", "first", "second"]);
}
