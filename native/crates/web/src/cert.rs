//! The share listener's self-signed certificate (EC P-256), kept in the state folder.
//!
//! It is made on first use, and again when the listening address is not in it or it expires within
//! 30 days. A small `share.meta` beside it records the address and the expiry, so a kept certificate
//! needs no parsing. Pages pin it by its SHA-256 fingerprint, which travels in the `share` event.

use std::fs;
use std::io::Write;
use std::net::IpAddr;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rcgen::{CertificateParams, DnType, KeyPair, SanType, date_time_ymd};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use sha2::{Digest, Sha256};
use skyde_core::error::{Error, Result};

const VALID_DAYS: i64 = 365;
const RENEW_BEFORE_DAYS: i64 = 30;
const DAY: i64 = 86_400;

/// A certificate with its key and fingerprint, ready for a TLS server.
pub struct Cert {
    /// The certificate chain (one self-signed certificate).
    pub chain: Vec<CertificateDer<'static>>,
    /// The private key.
    pub key: PrivateKeyDer<'static>,
    /// SHA-256 of the certificate, as `AA:BB:...`.
    pub fingerprint: String,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
}

/// The year, month and day of a Unix time (UTC).
fn civil(seconds: i64) -> (i32, u8, u8) {
    let z = seconds.div_euclid(DAY) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (
        i32::try_from(year).unwrap_or(1970),
        u8::try_from(month).unwrap_or(1),
        u8::try_from(day).unwrap_or(1),
    )
}

fn fingerprint(der: &[u8]) -> String {
    let digest = Sha256::digest(der);
    let hex: Vec<String> = digest.iter().map(|b| format!("{b:02X}")).collect();
    hex.join(":")
}

fn read_kept(dir: &Path, ip: IpAddr) -> Option<Cert> {
    let meta = fs::read_to_string(dir.join("share.meta")).ok()?;
    let (kept_ip, expiry) = meta.split_once('\n')?;
    let fresh = expiry.trim().parse::<i64>().ok()? > now() + RENEW_BEFORE_DAYS * DAY;
    if kept_ip != ip.to_string() || !fresh {
        return None;
    }
    let chain = CertificateDer::pem_file_iter(dir.join("share.crt"))
        .ok()?
        .collect::<std::result::Result<Vec<_>, _>>()
        .ok()?;
    let key = PrivateKeyDer::from_pem_file(dir.join("share.key")).ok()?;
    let fingerprint = fingerprint(chain.first()?);
    Some(Cert {
        chain,
        key,
        fingerprint,
    })
}

/// The kept certificate for `ip`, or a new one (kept in `dir`, the key readable by this user only).
///
/// # Errors
/// The folder or the files cannot be written, or the certificate cannot be made.
pub fn load_or_make(dir: &Path, ip: IpAddr) -> Result<Cert> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    if let Some(kept) = read_kept(dir, ip) {
        return Ok(kept);
    }
    let bad = |e: rcgen::Error| Error::refused(format!("cannot make the share certificate: {e}"));
    let mut params = CertificateParams::default();
    params
        .distinguished_name
        .push(DnType::CommonName, "SkyDE share");
    let loopback = IpAddr::from([127, 0, 0, 1]);
    params.subject_alt_names = [ip, loopback]
        .into_iter()
        .collect::<Vec<_>>()
        .into_iter()
        .fold(Vec::new(), |mut sans, address| {
            if !sans.contains(&SanType::IpAddress(address)) {
                sans.push(SanType::IpAddress(address));
            }
            sans
        });
    let (start, end) = (now() - DAY, now() + VALID_DAYS * DAY);
    let (y, m, d) = civil(start);
    params.not_before = date_time_ymd(y, m, d);
    let (y, m, d) = civil(end);
    params.not_after = date_time_ymd(y, m, d);
    let key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).map_err(bad)?;
    let cert = params.self_signed(&key).map_err(bad)?;
    // created 0600 in one step: the private key is never readable by others, not even briefly
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(dir.join("share.key"))?;
    file.write_all(key.serialize_pem().as_bytes())?;
    fs::write(dir.join("share.crt"), cert.pem())?;
    fs::write(dir.join("share.meta"), format!("{ip}\n{end}\n"))?;
    let der = cert.der().clone();
    Ok(Cert {
        fingerprint: fingerprint(&der),
        chain: vec![der],
        key: PrivateKeyDer::try_from(key.serialize_der())
            .map_err(|e| Error::refused(e.to_string()))?,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failed unwrap is the test's failure")]

    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn a_certificate_is_kept_for_its_address_and_replaced_for_another() {
        let dir = tempfile::tempdir().unwrap();
        let ip: IpAddr = "192.168.1.5".parse().unwrap();
        let first = load_or_make(dir.path(), ip).unwrap();
        assert_eq!(
            load_or_make(dir.path(), ip).unwrap().fingerprint,
            first.fingerprint
        );
        let other = load_or_make(dir.path(), "10.0.0.2".parse().unwrap()).unwrap();
        assert_ne!(other.fingerprint, first.fingerprint);
        let mode = fs::metadata(dir.path().join("share.key"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn the_fingerprint_is_the_sha256_in_colon_separated_hex() {
        let text = fingerprint(b"abc");
        assert_eq!(text.len(), 32 * 3 - 1);
        assert!(text.starts_with("BA:78:16:BF"));
    }

    #[test]
    fn a_unix_time_becomes_its_calendar_day() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(1_800_000_000), (2027, 1, 15));
    }
}
