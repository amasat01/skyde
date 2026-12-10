//! The server's rules seen from outside: the guard, the headers, `hello` and op errors.
#![allow(clippy::unwrap_used, reason = "a broken fixture fails the test loudly")]

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use futures::{SinkExt, StreamExt};
use http_body_util::BodyExt;
use serde::Deserialize;
use serde_json::{Value, json};
use skyde_core::protocol::Op;
use skyde_core::{Config, Error, Host, Registry};
use tokio_tungstenite::tungstenite::Message;
use tower::ServiceExt;

const TOKEN: &str = "tok";

/// An op only this test registers.
#[derive(Deserialize)]
struct Fail {
    reason: String,
}

impl Op for Fail {
    const NAME: &'static str = "test_fail";
}

fn host() -> Arc<Host> {
    let frontend = std::env::temp_dir().join("skyde-core-test-frontend");
    std::fs::create_dir_all(&frontend).unwrap();
    std::fs::write(frontend.join("index.html"), "<!doctype html>page").unwrap();
    let config = Config {
        frontend,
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
    registry.op(|op: Fail, _call| async move { Err(Error::refused(op.reason)) });
    Host::new(config, registry)
}

async fn status(uri: &str, headers: &[(header::HeaderName, &str)]) -> (StatusCode, String) {
    let mut request = Request::get(uri);
    for (name, value) in headers {
        request = request.header(name, *value);
    }
    let response = skyde_core::server::router(&host())
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&body).into_owned())
}

#[tokio::test]
async fn guarded_paths_need_the_token_a_loopback_host_and_their_own_origin() {
    let local = (header::HOST, "127.0.0.1:9");
    assert_eq!(
        status("/api/hosts", std::slice::from_ref(&local)).await,
        (StatusCode::FORBIDDEN, "bad token".into())
    );
    assert_eq!(
        status("/mcp", std::slice::from_ref(&local)).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        status("/plugins/x/api/y?token=no", std::slice::from_ref(&local))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let rebound = [(header::HOST, "evil.example:9")];
    assert_eq!(
        status("/api/x?token=tok", &rebound).await,
        (StatusCode::FORBIDDEN, "bad origin".into())
    );
    let foreign = [local.clone(), (header::ORIGIN, "http://evil.example")];
    assert_eq!(status("/api/x?token=tok", &foreign).await.1, "bad origin");
    let own = [local.clone(), (header::ORIGIN, "http://127.0.0.1:9")];
    assert_eq!(
        status("/api/x?token=tok", &own).await.0,
        StatusCode::NOT_FOUND
    ); // passed the guard
    let bearer = [local, (header::AUTHORIZATION, "Bearer tok")];
    assert_eq!(status("/mcp", &bearer).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_page_is_served_without_a_token_with_the_csp_and_revalidated() {
    let response = skyde_core::server::router(&host())
        .oneshot(Request::get("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let csp = response.headers()[header::CONTENT_SECURITY_POLICY]
        .to_str()
        .unwrap();
    assert!(
        csp.starts_with("default-src 'self'; script-src 'self';"),
        "{csp}"
    );
    assert_eq!(response.headers()[header::REFERRER_POLICY], "no-referrer");
    // a browser revalidates every page file, so an upgrade never mixes old and new modules
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-cache");
}

#[tokio::test]
async fn a_page_gets_hello_then_an_error_event_for_a_failing_or_unknown_op() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(skyde_core::server::serve(
        host(),
        listener,
        std::future::pending(),
    ));
    let url = format!("ws://{address}/ws?token={TOKEN}");
    let (mut socket, _) = tokio_tungstenite::connect_async(url).await.unwrap();
    let mut next = async || loop {
        if let Message::Text(text) = socket.next().await.unwrap().unwrap() {
            break serde_json::from_str::<Value>(&text).unwrap();
        }
    };
    let hello = next().await;
    assert_eq!(hello["ev"], "hello");
    assert_eq!(hello["state"]["conn"], "disconnected");
    drop(next);
    socket
        .send(Message::text(
            json!({"op": "test_fail", "reason": "no", "tag": "t"}).to_string(),
        ))
        .await
        .unwrap();
    socket
        .send(Message::text(
            json!({"op": "execute", "cell": "c", "code": "1"}).to_string(),
        ))
        .await
        .unwrap();
    let mut events = Vec::new();
    while events.len() < 3 {
        if let Message::Text(text) = socket.next().await.unwrap().unwrap() {
            events.push(serde_json::from_str::<Value>(&text).unwrap());
        }
    }
    assert!(events.contains(&json!({"ev": "error", "msg": "no", "op": "test_fail", "tag": "t"})));
    assert!(
        events.contains(&json!({"ev": "error", "msg": "unknown op 'execute'", "op": "execute"}))
    );
    assert!(
        events.contains(
            &json!({"ev": "done", "cell": "c", "status": "error", "count": null, "ms": 0})
        )
    );
}
