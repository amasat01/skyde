//! The platform's routes through the host's real router: the guard, the plugin listing, a
//! plugin's page files, the route to its service, trust and the page's answers.

#![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use skyde_core::{Config, Host, Registry};
use tower::ServiceExt;

const TOKEN: &str = "tok";

/// A host over a scratch folder that holds one plugin, `sample`, with a page and a service.
struct Site {
    folder: PathBuf,
    host: Arc<Host>,
}

impl Site {
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("skyde-routes-{name}-{}", std::process::id()));
        drop(fs::remove_dir_all(&folder));
        let plugin = folder.join("plugins/sample");
        fs::create_dir_all(plugin.join("page")).unwrap();
        fs::create_dir_all(plugin.join("service")).unwrap();
        fs::write(plugin.join("page/index.js"), "export {};\n").unwrap();
        fs::write(plugin.join("page/style.css"), "a{}\n").unwrap();
        fs::write(plugin.join("service/s.py"), "1\n").unwrap();
        fs::write(folder.join("secret.txt"), "private").unwrap();
        fs::create_dir_all(folder.join("plugins/plain")).unwrap();
        fs::write(
            folder.join("plugins/plain/manifest.json"),
            r#"{"id": "plain", "contract": 1, "version": "1", "name": "Plain"}"#,
        )
        .unwrap();
        fs::write(
            plugin.join("manifest.json"),
            r#"{"id": "sample", "contract": 1, "version": "3", "name": "Sample",
                "service": {"placement": "local", "command": ["python", "s.py"]}}"#,
        )
        .unwrap();
        let config = Config {
            frontend: folder.clone(),
            token: TOKEN.into(),
            state_dir: folder.join("state"),
            deck: None,
            plugins: folder.join("plugins"),
            share_bind: None,
            appearance: false,
            open_window: false,
            python: "python3".into(),
        };
        let mut registry = Registry::default();
        skyde_platform::register(&mut registry, &config, &[]);
        Self {
            folder,
            host: Host::new(config, registry),
        }
    }

    /// The status and JSON (or `Null`) body of a request to the host's router.
    async fn send(
        &self,
        method: Method,
        path: &str,
        origin: bool,
        body: &str,
    ) -> (StatusCode, Value, String) {
        let mut request = Request::builder()
            .method(method)
            .uri(format!(
                "{path}{}token={TOKEN}",
                if path.contains('?') { "&" } else { "?" }
            ))
            .header(header::HOST, "127.0.0.1:1");
        if origin {
            request = request.header(header::ORIGIN, "http://127.0.0.1:1");
        }
        let response = skyde_core::server::router(&self.host)
            .oneshot(request.body(Body::from(body.to_owned())).unwrap())
            .await
            .unwrap();
        let (status, allow) = (
            response.status(),
            response
                .headers()
                .get(header::ALLOW)
                .map(|v| v.to_str().unwrap().to_owned()),
        );
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (
            status,
            json,
            allow.unwrap_or_else(|| String::from_utf8_lossy(&bytes).into_owned()),
        )
    }
}

impl Drop for Site {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.folder));
    }
}

#[tokio::test]
async fn the_listing_names_the_plugin_and_whether_it_has_a_page() {
    let site = Site::new("listing");
    let (status, body, _) = site.send(Method::GET, "/api/plugins", false, "").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["plugins"][1]["id"], "sample");
    assert_eq!(body["plugins"][1]["page"], true);
    assert_eq!(body["skipped"], json!([]));
}

#[tokio::test]
async fn a_page_file_is_served_and_nothing_outside_page_is() {
    let site = Site::new("pages");
    let (status, _, text) = site
        .send(Method::GET, "/plugins/sample/page/style.css", false, "")
        .await;
    assert_eq!((status, text.as_str()), (StatusCode::OK, "a{}\n"));
    for escape in [
        "/plugins/sample/page/..%2fmanifest.json",
        "/plugins/sample/page/..%2f..%2f..%2fsecret.txt",
        "/plugins/sample/page/missing.js",
        "/plugins/nobody/page/index.js",
    ] {
        let (status, ..) = site.send(Method::GET, escape, false, "").await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{escape}");
    }
}

#[tokio::test]
async fn the_plugin_route_refuses_get_without_a_tail_and_post_without_an_origin() {
    let site = Site::new("route");
    let (status, _, allow) = site
        .send(Method::GET, "/plugins/sample/api/ping?a=1", false, "")
        .await;
    assert_eq!(
        (status, allow.as_str()),
        (StatusCode::METHOD_NOT_ALLOWED, "POST")
    );
    let (status, _, text) = site
        .send(Method::POST, "/plugins/sample/api/ping", false, "{}")
        .await;
    assert_eq!(
        (status, text.as_str()),
        (StatusCode::FORBIDDEN, "origin required")
    );
    let (status, ..) = site
        .send(Method::POST, "/plugins/nobody/api/ping", true, "{}")
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_call_to_a_plugin_without_a_service_half_is_a_502_naming_it() {
    let site = Site::new("calls");
    for (method, path) in [
        (Method::POST, "/plugins/plain/api/ping"),
        (Method::GET, "/plugins/plain/api/ping/a/b"),
    ] {
        let (status, body, _) = site.send(method, path, true, "{}").await;
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        assert_eq!(body["error"], "plugin 'plain' has no service half");
    }
}

#[tokio::test]
async fn trusting_a_plugin_needs_an_origin_an_open_document_and_a_service() {
    let site = Site::new("trust");
    let ask = |origin, plugin: &str| {
        let body = json!({"plugin": plugin}).to_string();
        let site = &site;
        async move {
            site.send(Method::POST, "/api/plugins/trust", origin, &body)
                .await
        }
    };
    assert_eq!(ask(false, "sample").await.0, StatusCode::FORBIDDEN);
    assert_eq!(ask(true, "sample").await.0, StatusCode::CONFLICT);
    {
        let mut opened = site.host.opened.lock().unwrap();
        opened.root = Some(Path::new("/work").to_path_buf());
        opened.document = Some(Path::new("/work/a.md").to_path_buf());
    }
    let (status, _, text) = ask(true, "nobody").await;
    assert_eq!(
        (status, text.as_str()),
        (
            StatusCode::BAD_REQUEST,
            "plugin 'nobody' has no service half"
        )
    );
    let (status, body, _) = ask(true, "sample").await;
    assert_eq!((status, body), (StatusCode::OK, json!({"ok": true})));
    let kept = fs::read_to_string(site.folder.join("state/trust.json")).unwrap();
    assert!(
        kept.contains("plugin sample 3") && kept.contains("/work"),
        "{kept}"
    );
}

#[tokio::test]
async fn allowing_a_private_site_needs_the_token_and_an_origin_and_is_kept_for_the_next_run() {
    let site = Site::new("private-sites");
    let ask = |host: Value| {
        let (site, body) = (&site, json!({"host": host}).to_string());
        async move {
            site.send(Method::POST, "/api/private-sites", true, &body)
                .await
        }
    };
    let (no_origin, ..) = site
        .send(
            Method::POST,
            "/api/private-sites",
            false,
            r#"{"host": "nas.example"}"#,
        )
        .await;
    assert_eq!(no_origin, StatusCode::FORBIDDEN);
    // no token: the server's guard answers before the route
    let untokened = Request::builder()
        .method(Method::POST)
        .uri("/api/private-sites")
        .header(header::HOST, "127.0.0.1:1")
        .header(header::ORIGIN, "http://127.0.0.1:1")
        .body(Body::from(r#"{"host": "nas.example"}"#))
        .unwrap();
    let answer = skyde_core::server::router(&site.host)
        .oneshot(untokened)
        .await
        .unwrap();
    assert_eq!(answer.status(), StatusCode::FORBIDDEN);
    assert!(!site.folder.join("state/private_sites.json").exists());
    assert_eq!(ask(json!("a b")).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(ask(json!(null)).await.0, StatusCode::BAD_REQUEST);
    let (status, body, _) = ask(json!("NAS.example")).await;
    assert_eq!((status, body), (StatusCode::OK, json!({"ok": true})));
    // the host reads it through the fact the platform sets, and the file is what a restart reads
    let allowed = site.host.private_sites.get().unwrap().allowed();
    assert_eq!(
        allowed,
        std::collections::BTreeSet::from(["nas.example".to_owned()])
    );
    let kept = fs::read_to_string(site.folder.join("state/private_sites.json")).unwrap();
    assert_eq!(kept, r#"["nas.example"]"#);
}

#[tokio::test]
async fn an_answer_to_a_request_nobody_asked_is_404() {
    let site = Site::new("answers");
    for path in ["/api/page-request/none", "/api/page-request/none/failed"] {
        let (status, ..) = site
            .send(Method::POST, path, true, r#"{"result": 1}"#)
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
}
