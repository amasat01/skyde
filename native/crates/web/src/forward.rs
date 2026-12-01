//! Forwarding one request of a proxied item to its app through the live connection's tunnel.

use std::sync::Arc;

use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;
use http_body_util::BodyExt;
use hyper_util::rt::TokioIo;
use tokio_util::sync::CancellationToken;

use crate::proxy::WebProxy;

/// Bytes of one proxied response.
const CAP: usize = 64 * 1024 * 1024;
/// The request headers an app may see; everything else (cookies, tokens, Origin) stays behind.
const REQUEST_HEADERS: [&str; 5] = [
    "content-type",
    "accept",
    "accept-language",
    "range",
    "content-length",
];
/// The response headers passed on to the page.
const RESPONSE_HEADERS: [&str; 6] = [
    "content-type",
    "cache-control",
    "etag",
    "location",
    "content-range",
    "accept-ranges",
];
/// The extra request headers of a WebSocket handshake, sent on to the app.
const UPGRADE_HEADERS: [&str; 5] = [
    "upgrade",
    "connection",
    "sec-websocket-key",
    "sec-websocket-version",
    "sec-websocket-protocol",
];
/// The response headers of a WebSocket handshake, sent back to the page.
const UPGRADED_HEADERS: [&str; 4] = [
    "upgrade",
    "connection",
    "sec-websocket-accept",
    "sec-websocket-protocol",
];

fn bad_gateway(text: String) -> Response {
    (StatusCode::BAD_GATEWAY, text).into_response()
}

/// Copy the headers named in `names` from `from` into a new map.
fn picked(from: &HeaderMap, names: &[&str]) -> HeaderMap {
    let mut out = HeaderMap::new();
    for name in names {
        if let (Ok(key), Some(value)) = (HeaderName::from_bytes(name.as_bytes()), from.get(*name)) {
            out.insert(key, value.clone());
        }
    }
    out
}

fn is_websocket(headers: &HeaderMap) -> bool {
    headers
        .get(header::UPGRADE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("websocket"))
}

/// Forward `request` to port `port` of the target as `target` (path and query), and answer with
/// the app's response, streamed. A WebSocket upgrade is passed through as bytes both ways.
pub async fn forward(
    proxy: &Arc<WebProxy>,
    mut request: Request,
    port: u16,
    target: &str,
) -> Response {
    let connection = proxy.host.upgrade().and_then(|host| {
        host.connection
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    });
    let Some(connection) = connection else {
        return bad_gateway(format!(
            "the host app on port {port} is not reachable: connect first"
        ));
    };
    let streams = match connection.transport.tunnel(port).await {
        Ok(streams) => streams,
        Err(error) => {
            return bad_gateway(format!(
                "the host app on port {port} did not answer: {error}"
            ));
        }
    };
    let websocket = is_websocket(request.headers());
    let mut upstream = hyper::Request::builder()
        .method(request.method().clone())
        .uri(target);
    if let Some(headers) = upstream.headers_mut() {
        headers.insert(
            header::HOST,
            HeaderValue::from_str(&format!("127.0.0.1:{port}"))
                .unwrap_or(HeaderValue::from_static("127.0.0.1")),
        );
        headers.extend(picked(request.headers(), &REQUEST_HEADERS));
        if websocket {
            headers.extend(picked(request.headers(), &UPGRADE_HEADERS));
        }
    }
    let downstream = websocket.then(|| hyper::upgrade::on(&mut request));
    let Ok(upstream) = upstream.body(request.into_body()) else {
        return bad_gateway(format!(
            "the host app on port {port} did not answer: bad request"
        ));
    };
    let (reader, writer) = streams;
    let io = TokioIo::new(tokio::io::join(reader, writer));
    let (mut sender, driver) = match hyper::client::conn::http1::handshake(io).await {
        Ok(parts) => parts,
        Err(error) => {
            return bad_gateway(format!(
                "the host app on port {port} did not answer: {error}"
            ));
        }
    };
    let stop = proxy.stop.clone();
    let driving = stop.clone();
    tokio::spawn(async move {
        tokio::select! {
            // the app's connection ends with the response, or with the stop
            _ = driver.with_upgrades() => {}
            () = driving.cancelled() => {}
        }
    });
    let mut answer = match sender.send_request(upstream).await {
        Ok(answer) => answer,
        Err(error) => {
            return bad_gateway(format!(
                "the host app on port {port} did not answer: {error}"
            ));
        }
    };
    if let (Some(downstream), StatusCode::SWITCHING_PROTOCOLS) = (downstream, answer.status()) {
        return upgraded(&mut answer, downstream, stop);
    }
    streamed(answer, &stop)
}

/// The 101 answer of a WebSocket handshake, and the task that pipes both sides until either ends.
fn upgraded(
    answer: &mut hyper::Response<hyper::body::Incoming>,
    page: hyper::upgrade::OnUpgrade,
    stop: CancellationToken,
) -> Response {
    let app = hyper::upgrade::on(&mut *answer);
    let headers = picked(answer.headers(), &UPGRADED_HEADERS);
    tokio::spawn(async move {
        let (Ok(page), Ok(app)) = (page.await, app.await) else {
            return;
        };
        let (mut page, mut app) = (TokioIo::new(page), TokioIo::new(app));
        tokio::select! {
            // either side went away mid-stream: that is how a socket ends
            _ = tokio::io::copy_bidirectional(&mut page, &mut app) => {}
            () = stop.cancelled() => {}
        }
    });
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::SWITCHING_PROTOCOLS;
    response.headers_mut().extend(headers);
    response
}

/// The app's answer streamed to the page, cut (never ended as if complete) when the app breaks
/// mid-response, the response passes the cap, or the host stops.
fn streamed(answer: hyper::Response<hyper::body::Incoming>, stop: &CancellationToken) -> Response {
    let (parts, body) = answer.into_parts();
    let too_big = parts
        .headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok())
        .is_some_and(|length| length > CAP);
    if too_big {
        return bad_gateway("the host app's response is too large".to_owned());
    }
    let stream = futures::stream::unfold(
        (body, 0usize, stop.clone(), false),
        |(mut body, sent, stop, done)| async move {
            if done {
                return None;
            }
            let frame = tokio::select! {
                () = stop.cancelled() => return Some((Err(std::io::Error::other("the host is stopping")), (body, sent, stop, true))),
                frame = body.frame() => frame,
            };
            let data: Option<Bytes> = match frame {
                None => return None,
                Some(Err(error)) => {
                    return Some((Err(std::io::Error::other(error)), (body, sent, stop, true)));
                }
                Some(Ok(frame)) => frame.into_data().ok(),
            };
            let Some(data) = data else {
                return Some((Ok(Bytes::new()), (body, sent, stop, false)));
            };
            let sent = sent + data.len();
            let past_cap = sent > CAP;
            let item = if past_cap {
                Err(std::io::Error::other("past the response cap"))
            } else {
                Ok(data)
            };
            Some((item, (body, sent, stop, past_cap)))
        },
    );
    let mut response = Response::new(Body::from_stream(stream));
    *response.status_mut() = parts.status;
    response
        .headers_mut()
        .extend(picked(&parts.headers, &RESPONSE_HEADERS));
    response
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use std::sync::Arc;

    use skyde_core::protocol::{Target, TargetKind};
    use skyde_core::shared::Connection;

    use super::*;
    use crate::probe::{Tunnelled, host};

    #[tokio::test]
    async fn an_ssh_web_forward_reaches_the_host_port_through_a_tunnel_and_binds_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let host = host(folder.path());
        let transport = Arc::new(Tunnelled::default());
        let target = Target {
            kind: TargetKind::Ssh,
            host: Some("remote".into()),
            ..Target::default()
        };
        *host.connection.lock().unwrap() = Some(Connection {
            target,
            transport: Arc::clone(&transport) as _,
        });
        let proxy = WebProxy::new(Arc::downgrade(&host));

        let request = Request::builder().uri("/page").body(Body::empty()).unwrap();
        let response = forward(&proxy, request, 8000, "/page").await;

        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), 1024)
            .await
            .unwrap();
        assert_eq!(&body[..], b"hello");
        assert_eq!(transport.tunnelled(), [8000]);
        // `forward` is the method that opens a local listener: the web path never calls it
        assert_eq!(transport.forwards(), 0);
    }
}
