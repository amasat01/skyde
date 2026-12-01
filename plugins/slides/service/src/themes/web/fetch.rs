//! What the importer downloads (a logo, fonts, a stylesheet's text): http(s) addresses that are
//! public, or private when the user allowed their host, for a URL theme, plus local files for a
//! folder theme. A refusal or a failure is noted by name
//! and answers "nothing", never an error: the theme is built without that asset.

use std::collections::BTreeSet;
use std::sync::Mutex;
use std::time::Duration;

use http_body_util::{BodyExt, Empty, Limited};
use hyper::body::Bytes;
use hyper::header;
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use skyde_fetch::{Boxed, Network, Refused, System, Target};

use super::url;

/// Largest asset (a logo, a font) taken.
pub(super) const MAX_ASSET: usize = 2 * 1024 * 1024;
/// Largest stylesheet read as text.
pub(super) const MAX_CSS: usize = 8 * 1024 * 1024;
/// Redirects followed by hand: every hop is resolved, checked and pinned.
const MAX_REDIRECTS: usize = 5;
/// Seconds one GET may take in all.
const GET_SECONDS: u64 = 60;
/// How many refused or failed fetches are listed in the theme.
const MAX_NOTES: usize = 20;

/// One response of a GET that was not followed: its status, `Location` and body.
#[derive(Debug, Clone, Default)]
pub struct Got {
    /// The HTTP status.
    pub status: u16,
    /// The `Location` header, when there is one.
    pub location: Option<String>,
    /// The body (at most the limit asked for).
    pub body: Vec<u8>,
}

/// One GET of an http(s) URL, redirects not followed.
pub trait Http: Send + Sync {
    /// The response of `url`, its body at most `limit` bytes.
    fn get<'a>(&'a self, url: &'a str, limit: usize) -> Boxed<'a, Result<Got, Refused>>;
}

/// The real GET: the host is resolved once, checked public (or private when the user allowed
/// that host), and the connection goes to that address (see `skyde-fetch`), so a name cannot be
/// rebound to an inside address.
pub struct Public<'a> {
    net: &'a dyn Network,
    allowed: &'a dyn Allowed,
}

/// The hosts the user allowed on their private network, read at each request: the user may allow
/// one while a build runs (the page asks as it opens the site), and the assets that follow count it.
pub trait Allowed: Send + Sync {
    /// The allowed hosts as they are now; the reason when they cannot be read.
    fn hosts(&self) -> Boxed<'_, Result<BTreeSet<String>, Refused>>;
}

/// A fixed list.
impl Allowed for BTreeSet<String> {
    fn hosts(&self) -> Boxed<'_, Result<BTreeSet<String>, Refused>> {
        Box::pin(async move { Ok(self.clone()) })
    }
}

impl<'a> Public<'a> {
    /// The real GET over the system's network, a private host fetched when `allowed` lists it.
    #[must_use]
    pub fn system(allowed: &'a dyn Allowed) -> Self {
        Self {
            net: &System,
            allowed,
        }
    }

    async fn request(&self, url: &str, limit: usize) -> Result<Got, Refused> {
        let target = Target::parse(url)?;
        let allowed = self.allowed.hosts().await?;
        let stream = skyde_fetch::connect(&target, self.net, &allowed).await?;
        let (mut sender, driver) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
            .await
            .map_err(|error| Refused(format!("{}: {error}", target.authority)))?;
        let driving = tokio::spawn(driver);
        let request = hyper::Request::builder()
            .uri(&target.path)
            .header(header::HOST, &target.authority)
            .header(header::ACCEPT_ENCODING, "identity")
            .header(header::USER_AGENT, "skyde-theme-import")
            .body(Empty::<Bytes>::new())
            .map_err(|error| Refused(format!("bad request: {error}")))?;
        let answer = sender
            .send_request(request)
            .await
            .map_err(|error| Refused(format!("{}: {error}", target.authority)));
        let result = match answer {
            Ok(answer) => read(answer, limit).await,
            Err(refused) => Err(refused),
        };
        driving.abort();
        result
    }
}

/// The status, `Location` and (limited) body of `answer`.
async fn read(
    answer: hyper::Response<hyper::body::Incoming>,
    limit: usize,
) -> Result<Got, Refused> {
    let (parts, body) = answer.into_parts();
    let text = |name| parts.headers.get(name).and_then(|v| v.to_str().ok());
    let declared: usize = text(header::CONTENT_LENGTH)
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let over = || Refused(format!("response over {limit} bytes"));
    if declared > limit {
        return Err(over());
    }
    let collected = Limited::new(body, limit)
        .collect()
        .await
        .map_err(|_| over())?;
    Ok(Got {
        status: parts.status.as_u16(),
        location: text(header::LOCATION).map(str::to_owned),
        body: collected.to_bytes().to_vec(),
    })
}

impl Http for Public<'_> {
    fn get<'a>(&'a self, url: &'a str, limit: usize) -> Boxed<'a, Result<Got, Refused>> {
        Box::pin(async move {
            let within = Duration::from_secs(GET_SECONDS);
            tokio::time::timeout(within, self.request(url, limit))
                .await
                .map_err(|_| Refused(format!("{url} took too long")))?
        })
    }
}

/// The importer's downloads of one theme build, and the list of what it did not take.
pub struct Fetcher<'a> {
    http: &'a dyn Http,
    url_theme: bool,
    dropped: Mutex<Vec<Value>>,
}

impl<'a> Fetcher<'a> {
    /// A fetcher over `http`; a URL theme may fetch public http(s) only, a folder theme also its
    /// own local files.
    pub fn new(http: &'a dyn Http, url_theme: bool) -> Self {
        Self {
            http,
            url_theme,
            dropped: Mutex::default(),
        }
    }

    /// Record by name what the import did not take (it ends up in the theme as
    /// `assets_dropped`).
    pub fn note(&self, url: &str, reason: &str) {
        let mut dropped = self
            .dropped
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if dropped.len() < MAX_NOTES {
            let cut = |text: &str| text.chars().take(200).collect::<String>();
            dropped.push(json!({"url": cut(url), "reason": cut(reason)}));
        }
    }

    /// What was refused or could not be fetched, in order.
    pub fn dropped(&self) -> Vec<Value> {
        self.dropped
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// The bytes of an asset URL (`file:` for folder themes, public http(s) for all), or `None`
    /// with the reason noted when the fetch is refused, fails or is over `limit`.
    pub async fn fetch(&self, url: &str, limit: usize) -> Option<Vec<u8>> {
        let mut at = url.to_owned();
        let found = self.read(&mut at, limit).await;
        match found {
            Ok(data) if data.len() > limit => {
                self.note(&at, &format!("over {limit} bytes"));
                None
            }
            Ok(data) => Some(data),
            Err(reason) => {
                self.note(&at, &reason);
                None
            }
        }
    }

    /// `url` read, redirects walked by hand (`url` ends as the last hop); the reason when not.
    async fn read(&self, url: &mut String, limit: usize) -> Result<Vec<u8>, String> {
        let scheme = url::scheme_of(url);
        match scheme.as_deref() {
            Some("file") if !self.url_theme => {
                let path = url::unquote(url::path_of(url));
                std::fs::read(&path).map_err(|error| format!("{}: {error}", error.kind()))
            }
            Some("http" | "https") => {
                for _ in 0..=MAX_REDIRECTS {
                    let got = self
                        .http
                        .get(url, limit)
                        .await
                        .map_err(|refused| refused.0)?;
                    match got.location.filter(|_| (300..400).contains(&got.status)) {
                        Some(next) => *url = url::join(url, &next),
                        None if (200..300).contains(&got.status) => return Ok(got.body),
                        None => return Err(format!("the server answered {}", got.status)),
                    }
                }
                Err("too many redirects".to_owned())
            }
            _ if self.url_theme => Err("not an http(s) URL".to_owned()),
            _ => Err("unsupported URL".to_owned()),
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use std::net::{IpAddr, SocketAddr};

    use tokio::net::TcpStream;

    use super::*;

    /// A GET answered from a list of (URL part, response); anything else goes to the real GET,
    /// which refuses a non-public address before it dials.
    pub struct Canned(pub Vec<(&'static str, Got)>);

    impl Http for Canned {
        fn get<'a>(&'a self, url: &'a str, limit: usize) -> Boxed<'a, Result<Got, Refused>> {
            match self.0.iter().find(|(part, _)| url.contains(part)) {
                Some((_, got)) => Box::pin(async move { Ok(got.clone()) }),
                None => Box::pin(async move {
                    let none = BTreeSet::new();
                    Public::system(&none).get(url, limit).await
                }),
            }
        }
    }

    fn ok(body: &[u8]) -> Got {
        Got {
            status: 200,
            location: None,
            body: body.to_vec(),
        }
    }

    #[tokio::test]
    async fn fetch_refuses_loopback_file_and_redirects_into_private_and_says_why() {
        let redirect = Got {
            status: 302,
            location: Some("http://169.254.169.254/latest/x.png".into()),
            body: vec![],
        };
        let canned = Canned(vec![("theme.example", redirect)]);
        let fetcher = Fetcher::new(&canned, true);
        assert!(
            fetcher
                .fetch("http://127.0.0.1:9/x.png", MAX_ASSET)
                .await
                .is_none()
        );
        assert!(
            fetcher
                .fetch("file:///etc/hosts", MAX_ASSET)
                .await
                .is_none()
        );
        assert!(
            fetcher
                .fetch("https://theme.example/a.png", MAX_ASSET)
                .await
                .is_none()
        );
        let reasons: Vec<String> = fetcher
            .dropped()
            .iter()
            .map(|d| d["reason"].as_str().unwrap().to_owned())
            .collect();
        assert!(reasons.iter().any(|r| r.contains("not a public address")));
        assert!(reasons.iter().any(|r| r.contains("not an http(s) URL")));
    }

    #[tokio::test]
    async fn an_error_answer_is_no_asset_and_is_noted() {
        let http = Canned(vec![(
            "gone.test/a.css",
            Got {
                status: 503,
                location: None,
                body: b"<html>down</html>".to_vec(),
            },
        )]);
        let fetcher = Fetcher::new(&http, true);
        assert!(
            fetcher
                .fetch("https://gone.test/a.css", 100)
                .await
                .is_none()
        );
        assert!(
            fetcher.dropped()[0]["reason"]
                .as_str()
                .unwrap()
                .contains("503")
        );
    }

    #[tokio::test]
    async fn a_folder_theme_still_reads_its_own_files() {
        let path = std::env::temp_dir().join(format!("skyde-fetch-{}.png", std::process::id()));
        std::fs::write(&path, b"png").unwrap();
        let url = format!("file://{}", path.display());
        let canned = Canned(vec![]);
        let found = Fetcher::new(&canned, false).fetch(&url, MAX_ASSET).await;
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            found.as_deref(),
            Some(&b"png"[..]),
            "not a URL theme: unchanged"
        );
    }

    #[tokio::test]
    async fn a_redirect_is_followed_and_an_oversize_body_is_noted() {
        let hop = Got {
            status: 301,
            location: Some("/b.png".into()),
            body: vec![],
        };
        let canned = Canned(vec![("/a.png", hop), ("/b.png", ok(b"0123456789"))]);
        let fetcher = Fetcher::new(&canned, true);
        let found = fetcher.fetch("https://h.example/a.png", 100).await;
        assert_eq!(found.as_deref(), Some(&b"0123456789"[..]));
        assert!(fetcher.fetch("https://h.example/b.png", 5).await.is_none());
        assert_eq!(fetcher.dropped()[0]["reason"], "over 5 bytes");
    }

    /// A network that resolves every name to one address and dials a local test server instead,
    /// recording the address it was asked to dial.
    struct Played {
        answer: IpAddr,
        server: SocketAddr,
        dialled: Mutex<Vec<SocketAddr>>,
    }

    impl Network for Played {
        fn resolve<'a>(&'a self, _host: &'a str) -> Boxed<'a, std::io::Result<Vec<IpAddr>>> {
            Box::pin(async move { Ok(vec![self.answer]) })
        }

        fn dial(&self, address: SocketAddr) -> Boxed<'_, std::io::Result<TcpStream>> {
            Box::pin(async move {
                self.dialled.lock().unwrap().push(address);
                TcpStream::connect(self.server).await
            })
        }
    }

    /// A one-answer HTTP server on loopback: its address.
    async fn serve_once() -> SocketAddr {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request).await.unwrap();
            let answer = "HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\nabc";
            stream.write_all(answer.as_bytes()).await.unwrap();
        });
        address
    }

    /// RFC 1918 space: an asset of an allowed host is fetched from its private address, and the
    /// same host not allowed is refused before any dial.
    #[tokio::test]
    async fn an_asset_of_an_allowed_private_host_is_fetched_and_of_another_is_not() {
        let net = Played {
            answer: "10.182.17.56".parse().unwrap(),
            server: serve_once().await,
            dialled: Mutex::default(),
        };
        let refused = Public {
            net: &net,
            allowed: &BTreeSet::from(["other.example".to_owned()]),
        };
        let error = refused
            .get("http://nas.example/logo.png", 100)
            .await
            .unwrap_err();
        assert!(error.0.contains("not a public address"), "{error}");
        assert!(net.dialled.lock().unwrap().is_empty());
        let allowed = Public {
            net: &net,
            allowed: &BTreeSet::from(["nas.example".to_owned()]),
        };
        let got = allowed
            .get("http://nas.example/logo.png", 100)
            .await
            .unwrap();
        assert_eq!((got.status, got.body.as_slice()), (200, &b"abc"[..]));
        assert_eq!(
            *net.dialled.lock().unwrap(),
            ["10.182.17.56:80".parse::<SocketAddr>().unwrap()]
        );
    }

    /// The user's list as the host keeps it: it grows when the user allows a host.
    struct Granted(Mutex<BTreeSet<String>>);

    impl Allowed for Granted {
        fn hosts(&self) -> Boxed<'_, Result<BTreeSet<String>, Refused>> {
            Box::pin(async move { Ok(self.0.lock().unwrap().clone()) })
        }
    }

    /// The page asks the user while it opens the site, after the build started: the next asset
    /// of the host the user allowed then is fetched by the same fetcher.
    #[tokio::test]
    async fn a_host_allowed_while_the_build_runs_is_fetched_from_the_next_asset() {
        let net = Played {
            answer: "10.182.17.56".parse().unwrap(),
            server: serve_once().await,
            dialled: Mutex::default(),
        };
        let granted = Granted(Mutex::default());
        let public = Public {
            net: &net,
            allowed: &granted,
        };
        let before = public.get("http://nas.example/a.css", 100).await;
        assert!(before.unwrap_err().0.contains("was not allowed"));
        granted.0.lock().unwrap().insert("nas.example".to_owned());
        let after = public
            .get("http://nas.example/logo.png", 100)
            .await
            .unwrap();
        assert_eq!((after.status, after.body.as_slice()), (200, &b"abc"[..]));
    }
}
