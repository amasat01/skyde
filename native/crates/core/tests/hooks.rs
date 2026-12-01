//! The session hooks the parts register: connect, disconnect and opened run in registration
//! order, each with the host (and the connection that started or ended).
#![allow(clippy::unwrap_used, reason = "a broken fixture fails the test loudly")]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::future::BoxFuture;
use futures::stream::BoxStream;
use serde_json::json;
use skyde_core::protocol::Target;
use skyde_core::shared::Connection;
use skyde_core::transport::{Child, Progress, Pty, Reader, RunOutput, Transport, Writer};
use skyde_core::{Config, Error, Host, Registry};

/// A transport that refuses everything: the hooks under test never use it.
struct Refusing;

fn refused<'a, T: Send + 'a>() -> BoxFuture<'a, skyde_core::error::Result<T>> {
    Box::pin(async { Err(Error::refused("not a real transport")) })
}

impl Transport for Refusing {
    fn run<'a>(
        &'a self,
        _: &'a str,
        _: Option<&'a str>,
        _: Duration,
    ) -> BoxFuture<'a, skyde_core::error::Result<RunOutput>> {
        refused()
    }
    fn spawn<'a>(&'a self, _: &'a str) -> BoxFuture<'a, skyde_core::error::Result<Child>> {
        refused()
    }
    fn stream_lines<'a>(
        &'a self,
        _: &'a str,
    ) -> BoxFuture<'a, skyde_core::error::Result<BoxStream<'static, String>>> {
        refused()
    }
    fn forward(&self, _: u16) -> BoxFuture<'_, skyde_core::error::Result<u16>> {
        refused()
    }
    fn tunnel(&self, _: u16) -> BoxFuture<'_, skyde_core::error::Result<(Reader, Writer)>> {
        refused()
    }
    fn get<'a>(
        &'a self,
        _: &'a str,
        _: &'a std::path::Path,
        _: f64,
    ) -> BoxFuture<'a, skyde_core::error::Result<()>> {
        refused()
    }
    fn send<'a>(
        &'a self,
        _: &'a std::path::Path,
        _: &'a str,
        _: Option<Progress<'a>>,
    ) -> BoxFuture<'a, skyde_core::error::Result<()>> {
        refused()
    }
    fn pty<'a>(
        &'a self,
        _: &'a str,
        _: u16,
        _: u16,
    ) -> BoxFuture<'a, skyde_core::error::Result<Box<dyn Pty>>> {
        refused()
    }
    fn close(&self) -> BoxFuture<'_, skyde_core::error::Result<()>> {
        refused()
    }

    fn lost(&self) -> BoxFuture<'_, ()> {
        Box::pin(std::future::pending())
    }
}

fn config() -> Config {
    Config {
        frontend: std::env::temp_dir(),
        token: "tok".into(),
        state_dir: std::env::temp_dir(),
        deck: None,
        plugins: std::env::temp_dir(),
        share_bind: None,
        appearance: false,
        open_window: false,
        python: "python3".into(),
    }
}

#[tokio::test]
async fn the_session_hooks_run_in_registration_order_with_their_connection() {
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let mut registry = Registry::default();
    for name in ["first", "second"] {
        let log = Arc::clone(&seen);
        registry.on_connect(Arc::new(move |_host, connection: Connection| {
            let log = Arc::clone(&log);
            Box::pin(async move {
                let cwd = connection.target.cwd.unwrap_or_default();
                log.lock().unwrap().push(format!("connect {name} {cwd}"));
                Ok(())
            })
        }));
        let log = Arc::clone(&seen);
        registry.on_disconnect(Arc::new(move |_host, connection: Connection| {
            let log = Arc::clone(&log);
            Box::pin(async move {
                let cwd = connection.target.cwd.unwrap_or_default();
                log.lock().unwrap().push(format!("disconnect {name} {cwd}"));
            })
        }));
        let log = Arc::clone(&seen);
        registry.on_opened(Arc::new(move |_host| {
            let log = Arc::clone(&log);
            Box::pin(async move { log.lock().unwrap().push(format!("opened {name}")) })
        }));
    }
    let host = Host::new(config(), registry);
    let target: Target = serde_json::from_value(json!({"kind": "local", "cwd": "/w"})).unwrap();
    let connection = Connection {
        target,
        transport: Arc::new(Refusing),
    };
    host.connected(&connection).await.unwrap();
    host.opened_changed().await;
    host.disconnected(&connection).await;
    assert_eq!(
        *seen.lock().unwrap(),
        [
            "connect first /w",
            "connect second /w",
            "opened first",
            "opened second",
            "disconnect first /w",
            "disconnect second /w",
        ]
    );
}
