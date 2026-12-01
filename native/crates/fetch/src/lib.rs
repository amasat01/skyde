//! Connections to public web hosts, and to the private-network hosts the user allowed, for the
//! code that reads a site on the user's behalf (the theme import and the web proxy's sites).
//!
//! A host name is resolved ONCE, every answer must be a public address (never loopback,
//! link-local, unspecified, multicast or reserved), and the connection goes to that address with
//! TLS under the host's name: nothing resolves the name a second time, so DNS cannot rebind it
//! to an inside address. A host the user allowed may also answer with an address of a private
//! range (RFC 1918, RFC 6598 shared space, RFC 4193 unique local); a host that is not allowed is
//! refused for one with a [`PrivateSite`], so a caller can ask the user.

use std::collections::BTreeSet;
use std::future::Future;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;

use rustls::ClientConfig;
use rustls::pki_types::ServerName;
use rustls_platform_verifier::BuilderVerifierExt;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

/// How long a connection may take to open (resolution aside).
const CONNECT_SECONDS: u64 = 20;

/// A boxed future, as the `Network` methods return.
pub type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// A fetch the caller will not make, with the reason in words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused(pub String);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refused {}

/// A host on a private network that the user has not allowed, and the address it resolved to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrivateSite {
    /// The host name as the URL wrote it.
    pub host: String,
    /// The private address.
    pub address: IpAddr,
}

/// Why a connection to a host is not made: the user may still allow it ([`PrivateSite`]), or it is
/// refused outright.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Blocked {
    /// The host is on a private network and not allowed.
    PrivateSite(PrivateSite),
    /// Any other refusal.
    Refused(Refused),
}

impl std::fmt::Display for Blocked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PrivateSite(PrivateSite { host, address }) => write!(
                f,
                "{host} resolves to {address}: not a public address (it is on a private network \
                 and was not allowed)"
            ),
            Self::Refused(refused) => refused.fmt(f),
        }
    }
}

impl std::error::Error for Blocked {}

impl From<Refused> for Blocked {
    fn from(refused: Refused) -> Self {
        Self::Refused(refused)
    }
}

impl From<Blocked> for Refused {
    fn from(blocked: Blocked) -> Self {
        match blocked {
            Blocked::Refused(refused) => refused,
            private @ Blocked::PrivateSite(_) => Self(private.to_string()),
        }
    }
}

/// An open byte stream, plain or under TLS.
pub trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

/// The parts of an http(s) URL a request needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// True for `https`.
    pub https: bool,
    /// The host name or literal address, without brackets.
    pub host: String,
    /// The port, defaulted by the scheme.
    pub port: u16,
    /// What the `Host` header says (the URL's authority).
    pub authority: String,
    /// The path and query for the request line (`/` for none).
    pub path: String,
}

impl Target {
    /// Split `url`.
    ///
    /// # Errors
    /// The URL is not http(s) with a host.
    pub fn parse(url: &str) -> Result<Self, Refused> {
        let not_http = || {
            Refused(format!(
                "not an http(s) URL: {}",
                url.chars().take(80).collect::<String>()
            ))
        };
        let (scheme, rest) = url.split_once("://").ok_or_else(not_http)?;
        let https = match scheme.to_ascii_lowercase().as_str() {
            "https" => true,
            "http" => false,
            _ => return Err(not_http()),
        };
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (authority, tail) = rest.split_at(end);
        let authority = authority.rsplit('@').next().unwrap_or_default();
        let (host, port) = split_host_port(authority);
        if host.is_empty() {
            return Err(not_http());
        }
        let tail = tail.split('#').next().unwrap_or_default();
        let path = if tail.starts_with('/') {
            tail.to_owned()
        } else {
            format!("/{tail}")
        };
        Ok(Self {
            https,
            host: host.to_owned(),
            port: port.unwrap_or(if https { 443 } else { 80 }),
            authority: authority.to_owned(),
            path,
        })
    }
}

/// `host` and the explicit port of an authority; an IPv6 literal keeps its brackets off.
fn split_host_port(authority: &str) -> (&str, Option<u16>) {
    if let Some(inner) = authority.strip_prefix('[') {
        let (host, after) = inner.split_once(']').unwrap_or((inner, ""));
        return (host, after.strip_prefix(':').and_then(|p| p.parse().ok()));
    }
    match authority.rsplit_once(':') {
        Some((host, port)) => (host, port.parse().ok()),
        None => (authority, None),
    }
}

/// True when `ip` is a global unicast address: not loopback, private, link-local, shared,
/// documentation, benchmarking, multicast, unspecified or otherwise reserved.
#[must_use]
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => v6
            .to_ipv4_mapped()
            .map_or_else(|| is_public_v6(v6), is_public_v4),
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_multicast()
        || ip.is_documentation()
        || a == 0
        || (a == 100 && (64..128).contains(&b)) // shared address space
        || (a == 192 && b == 0 && c == 0) // IETF protocol assignments
        || (a == 198 && (18..20).contains(&b)) // benchmarking
        || a >= 240) // reserved
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    let first = ip.segments()[0];
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_multicast()
        || (first & 0xfe00) == 0xfc00 // unique local
        || (first & 0xffc0) == 0xfe80 // link-local
        || (first == 0x2001 && ip.segments()[1] == 0x0db8)) // documentation
}

/// True when `ip` is in a private range a user may allow: RFC 1918 (10/8, 172.16/12,
/// 192.168/16), RFC 6598 shared address space (100.64/10) or RFC 4193 unique local (`fc00::/7`).
/// Loopback, link-local (RFC 3927, cloud metadata included), unspecified, multicast, broadcast
/// and reserved addresses are in none of them.
fn is_private_network(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_private_network_v4(v4),
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or_else(
            || (v6.segments()[0] & 0xfe00) == 0xfc00,
            is_private_network_v4,
        ),
    }
}

fn is_private_network_v4(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    ip.is_private() || (a == 100 && (64..128).contains(&b))
}

/// `ips` of `host` as the addresses a connection may use: public ones, and private-network ones
/// when `host` is in `allowed` (host names, lower case).
///
/// # Errors
/// There is none, or one of them may not be used: a private-network address of a host that is
/// not allowed is a [`PrivateSite`], any other (the first such one is named) a [`Refused`].
pub fn require_public(
    host: &str,
    ips: &[IpAddr],
    allowed: &BTreeSet<String>,
) -> Result<Vec<IpAddr>, Blocked> {
    let may_be_private = allowed.contains(&host.to_ascii_lowercase());
    for &address in ips {
        if is_public(address) || (may_be_private && is_private_network(address)) {
            continue;
        }
        return Err(if is_private_network(address) {
            Blocked::PrivateSite(PrivateSite {
                host: host.to_owned(),
                address,
            })
        } else {
            Blocked::Refused(Refused(format!(
                "{host} resolves to {address}: not a public address"
            )))
        });
    }
    if ips.is_empty() {
        return Err(Refused(format!("{host} resolves to nothing: not a public address")).into());
    }
    Ok(ips.to_vec())
}

/// How names are resolved and addresses dialled; the system's own is [`System`], a test's is its.
pub trait Network: Send + Sync {
    /// The addresses of `host` (a literal answers itself).
    fn resolve<'a>(&'a self, host: &'a str) -> Boxed<'a, io::Result<Vec<IpAddr>>>;
    /// A TCP connection to `address`.
    fn dial(&self, address: SocketAddr) -> Boxed<'_, io::Result<TcpStream>>;
}

/// The operating system's resolver and TCP.
pub struct System;

impl Network for System {
    fn resolve<'a>(&'a self, host: &'a str) -> Boxed<'a, io::Result<Vec<IpAddr>>> {
        Box::pin(async move {
            if let Ok(literal) = host.parse::<IpAddr>() {
                return Ok(vec![literal]);
            }
            let found = tokio::net::lookup_host((host, 0)).await?;
            Ok(found.map(|address| address.ip()).collect())
        })
    }

    fn dial(&self, address: SocketAddr) -> Boxed<'_, io::Result<TcpStream>> {
        Box::pin(async move {
            let limit = std::time::Duration::from_secs(CONNECT_SECONDS);
            tokio::time::timeout(limit, TcpStream::connect(address))
                .await
                .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "the connection timed out"))?
        })
    }
}

/// The TLS client settings: the platform's own trust store (the system's on macOS and iOS).
fn tls_config() -> Result<ClientConfig, Refused> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let built = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .and_then(BuilderVerifierExt::with_platform_verifier);
    built
        .map(rustls::ConfigBuilder::<ClientConfig, _>::with_no_client_auth)
        .map_err(|error| Refused(format!("TLS is not available: {error}")))
}

/// Resolve `host` once and check every answer (see [`require_public`]): the addresses a
/// connection to it may use.
///
/// # Errors
/// The host does not resolve, or an answer may not be used.
pub async fn resolve_checked(
    host: &str,
    net: &dyn Network,
    allowed: &BTreeSet<String>,
) -> Result<Vec<IpAddr>, Blocked> {
    let ips = net
        .resolve(host)
        .await
        .map_err(|error| Refused(format!("{host} does not resolve: {error}")))?;
    require_public(host, &ips, allowed)
}

/// Open a stream to `target`: its host resolved once and checked, dialled at that address, under
/// TLS with the host's name for `https`.
///
/// # Errors
/// The host does not resolve, resolves to an address it may not use, or cannot be reached.
pub async fn connect(
    target: &Target,
    net: &dyn Network,
    allowed: &BTreeSet<String>,
) -> Result<Box<dyn Io>, Blocked> {
    let pinned = resolve_checked(&target.host, net, allowed).await?[0];
    let tcp = net
        .dial(SocketAddr::new(pinned, target.port))
        .await
        .map_err(|error| Refused(format!("{}: {error}", target.authority)))?;
    if !target.https {
        return Ok(Box::new(tcp));
    }
    let name = ServerName::try_from(target.host.clone())
        .map_err(|_| Refused(format!("{} is not a valid host name", target.host)))?;
    let secured = TlsConnector::from(Arc::new(tls_config()?))
        .connect(name, tcp)
        .await
        .map_err(|error| Refused(format!("{}: {error}", target.authority)))?;
    Ok(Box::new(secured))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use std::sync::Mutex;

    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn literal_non_public_addresses_are_refused() {
        for host in [
            "127.0.0.1",
            "::1",
            "10.0.0.5",
            "169.254.169.254",
            "192.168.1.1",
            "0.0.0.0",
            "::ffff:127.0.0.1",
            "fd00::1",
            "100.64.0.1",
        ] {
            let refused = require_public(host, &[ip(host)], &BTreeSet::new()).unwrap_err();
            assert!(
                refused.to_string().contains("not a public address"),
                "{host}"
            );
        }
        assert!(is_public(ip("93.184.216.34")) && is_public(ip("2606:2800:220:1::1")));
    }

    #[test]
    fn a_name_that_resolves_to_loopback_or_private_is_refused_even_among_public_answers() {
        let mixed = [ip("93.184.216.34"), ip("127.0.0.1")];
        assert!(
            require_public("rebind.example", &mixed, &BTreeSet::new())
                .unwrap_err()
                .to_string()
                .contains("127.0.0.1")
        );
        assert_eq!(
            require_public("docs.example", &[ip("93.184.216.34")], &BTreeSet::new()).unwrap(),
            [ip("93.184.216.34")]
        );
    }

    /// A resolver that answers public first and loopback after (a rebinding one), and a dialler
    /// that records the address and stops.
    #[derive(Default)]
    struct Rebinding {
        resolved: Mutex<u32>,
        dialled: Mutex<Vec<SocketAddr>>,
    }

    impl Network for Rebinding {
        fn resolve<'a>(&'a self, _host: &'a str) -> Boxed<'a, io::Result<Vec<IpAddr>>> {
            Box::pin(async move {
                let mut count = self.resolved.lock().unwrap();
                *count += 1;
                Ok(vec![ip(if *count == 1 {
                    "93.184.216.34"
                } else {
                    "127.0.0.1"
                })])
            })
        }

        fn dial(&self, address: SocketAddr) -> Boxed<'_, io::Result<TcpStream>> {
            Box::pin(async move {
                self.dialled.lock().unwrap().push(address);
                Err(io::Error::other("stop here"))
            })
        }
    }

    #[tokio::test]
    async fn the_connection_goes_to_the_address_that_was_checked_not_to_a_second_resolution() {
        let net = Rebinding::default();
        let target = Target::parse("http://rebind.example/x.png").unwrap();
        assert!(connect(&target, &net, &BTreeSet::new()).await.is_err());
        assert_eq!(*net.resolved.lock().unwrap(), 1);
        assert_eq!(
            *net.dialled.lock().unwrap(),
            [SocketAddr::new(ip("93.184.216.34"), 80)]
        );
    }

    #[test]
    fn a_url_is_split_into_what_a_request_needs() {
        let target = Target::parse("https://user@Docs.example:8443/a/b?q=1#frag").unwrap();
        assert_eq!(
            (
                target.https,
                target.host.as_str(),
                target.port,
                target.path.as_str()
            ),
            (true, "Docs.example", 8443, "/a/b?q=1")
        );
        assert_eq!(Target::parse("http://[::1]/").unwrap().host, "::1");
        assert_eq!(Target::parse("http://h?x=1").unwrap().path, "/?x=1");
        for bad in ["file:///etc/hosts", "ftp://h/", "https:///x", "nohost"] {
            assert!(Target::parse(bad).is_err(), "{bad}");
        }
    }

    fn allowing(host: &str) -> BTreeSet<String> {
        BTreeSet::from([host.to_owned()])
    }

    /// The oracles are the RFCs' own ranges: RFC 1918 (10/8, 172.16/12, 192.168/16), RFC 6598
    /// (100.64/10) and RFC 4193 (`fc00::/7`); the ends of each range are probed too.
    #[test]
    fn an_allowed_host_may_resolve_to_the_private_ranges() {
        let allowed = allowing("nas.example");
        for text in [
            "10.0.0.1",
            "10.255.255.254",
            "172.16.0.1",
            "172.31.255.254",
            "192.168.1.1",
            "100.64.0.1",
            "100.127.255.254",
            "fd00::1",
            "fc00::1",
            "::ffff:10.1.2.3",
        ] {
            assert_eq!(
                require_public("nas.example", &[ip(text)], &allowed).unwrap(),
                [ip(text)],
                "{text}"
            );
        }
        // the name is compared as the URL's lower-case form
        assert!(require_public("NAS.Example", &[ip("10.0.0.1")], &allowed).is_ok());
    }

    /// The ranges just outside RFC 1918 and RFC 6598 are public addresses, so they never needed
    /// the allowance; the allowance of one host does not reach another.
    #[test]
    fn the_allowance_is_for_its_host_and_the_private_ranges_only() {
        let allowed = allowing("nas.example");
        assert!(require_public("172.32.0.1", &[ip("172.32.0.1")], &BTreeSet::new()).is_ok());
        assert!(require_public("x.example", &[ip("100.128.0.1")], &BTreeSet::new()).is_ok());
        assert!(matches!(
            require_public("other.example", &[ip("10.0.0.1")], &allowed),
            Err(Blocked::PrivateSite(_))
        ));
    }

    /// RFC 3927 link-local (the cloud metadata address included), loopback, unspecified,
    /// multicast and broadcast stay refused for an allowed host.
    #[test]
    fn an_allowed_host_is_still_refused_loopback_link_local_and_the_rest() {
        let allowed = allowing("nas.example");
        for text in [
            "127.0.0.1",
            "169.254.169.254",
            "::1",
            "fe80::1",
            "0.0.0.0",
            "::",
            "224.0.0.1",
            "ff02::1",
            "255.255.255.255",
            "::ffff:127.0.0.1",
        ] {
            let refused = require_public("nas.example", &[ip(text)], &allowed).unwrap_err();
            assert!(matches!(refused, Blocked::Refused(_)), "{text}");
        }
        // one forbidden answer among allowed ones refuses the whole set
        let mixed = [ip("10.0.0.1"), ip("169.254.169.254")];
        assert!(require_public("nas.example", &mixed, &allowed).is_err());
    }

    #[test]
    fn a_private_address_of_a_host_not_allowed_is_a_typed_refusal_naming_host_and_address() {
        let refused = require_public("nas.example", &[ip("192.168.1.20")], &BTreeSet::new());
        assert_eq!(
            refused,
            Err(Blocked::PrivateSite(PrivateSite {
                host: "nas.example".into(),
                address: ip("192.168.1.20"),
            }))
        );
    }

    /// A resolver that answers its list in order, one answer per resolution, and a dialler that
    /// records the address and stops.
    struct Sequence {
        answers: Mutex<Vec<&'static str>>,
        dialled: Mutex<Vec<SocketAddr>>,
    }

    impl Sequence {
        fn new(answers: &[&'static str]) -> Self {
            Self {
                answers: Mutex::new(answers.iter().rev().copied().collect()),
                dialled: Mutex::default(),
            }
        }
    }

    impl Network for Sequence {
        fn resolve<'a>(&'a self, _host: &'a str) -> Boxed<'a, io::Result<Vec<IpAddr>>> {
            Box::pin(async move {
                let next = self.answers.lock().unwrap().pop().unwrap();
                Ok(vec![ip(next)])
            })
        }

        fn dial(&self, address: SocketAddr) -> Boxed<'_, io::Result<TcpStream>> {
            Box::pin(async move {
                self.dialled.lock().unwrap().push(address);
                Err(io::Error::other("stop here"))
            })
        }
    }

    #[tokio::test]
    async fn a_host_that_rebinds_to_a_private_address_is_refused_unless_allowed() {
        let target = Target::parse("http://rebind.example/x").unwrap();
        let net = Sequence::new(&["93.184.216.34", "10.0.0.7", "10.0.0.7"]);
        let none = BTreeSet::new();
        // the first resolution is public: dialled, the dialler's stop is the only failure
        assert!(connect(&target, &net, &none).await.is_err());
        // the second is private: refused before any dial
        let refused = connect(&target, &net, &none).await.err().unwrap();
        assert!(matches!(refused, Blocked::PrivateSite(_)));
        assert_eq!(net.dialled.lock().unwrap().len(), 1);
        // allowed, the same answer is dialled, at the checked address
        let allowed = allowing("rebind.example");
        assert!(connect(&target, &net, &allowed).await.is_err());
        assert_eq!(
            net.dialled.lock().unwrap()[1],
            SocketAddr::new(ip("10.0.0.7"), 80)
        );
    }

    #[tokio::test]
    async fn an_allowed_host_rebinding_to_loopback_or_metadata_is_refused() {
        let target = Target::parse("http://rebind.example/x").unwrap();
        let net = Sequence::new(&["10.0.0.7", "127.0.0.1", "169.254.169.254"]);
        let allowed = allowing("rebind.example");
        assert!(connect(&target, &net, &allowed).await.is_err());
        for _ in 0..2 {
            let refused = connect(&target, &net, &allowed).await.err().unwrap();
            assert!(matches!(refused, Blocked::Refused(_)));
        }
        assert_eq!(net.dialled.lock().unwrap().len(), 1);
    }
}
