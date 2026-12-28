//! Certificate check for `https` hosts, done before the viewer opens.
//!
//! A certificate the system trusts is simply used. For any other one (self-signed, own proxy) the
//! public key is remembered on the first connection and has to stay the same afterwards. The
//! viewer accepts only that key, so nothing changes if the connection is intercepted later on.
//! macOS is not covered: WKWebView already rejects certificates the system does not trust.

use std::collections::BTreeMap;
use std::io;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::{engine::general_purpose::STANDARD, Engine};
use native_tls::TlsConnector;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager};

use crate::models::HostConfig;

const KEYS_FILE_NAME: &str = "host-keys.json";
const TIMEOUT: Duration = Duration::from_secs(4);
/// Stored instead of a key for hosts whose certificate the system trusts. Their key may change on
/// renewal, but they must not silently fall back to an untrusted certificate.
const SYSTEM_TRUSTED: &str = "system";

/// What a host presented: the SHA-256 of its public key and whether the system trusts it.
#[derive(Debug, Clone)]
struct Presented {
    key: String,
    trusted: bool,
}

#[derive(Debug, PartialEq)]
enum Verdict {
    Known,
    Remember,
    Changed,
}

pub enum CertCheck {
    /// Key of an untrusted certificate the viewer may accept. `None` means the browser needs no
    /// exception and applies its normal rules.
    Accept(Option<String>),
    /// The host used to identify itself differently. Holds the new key.
    Changed(String),
}

fn judge(saved: Option<&str>, presented: &Presented, approved: Option<&str>) -> Verdict {
    let identity = if presented.trusted { SYSTEM_TRUSTED } else { &presented.key };
    match saved {
        Some(saved) if saved == identity => Verdict::Known,
        None => Verdict::Remember,
        _ if presented.trusted || approved == Some(identity) => Verdict::Remember,
        _ => Verdict::Changed,
    }
}

/// Splits the first DER element off `der`: (whole element, its content, the rest).
fn der_element(der: &[u8]) -> Option<(&[u8], &[u8], &[u8])> {
    let first = usize::from(*der.get(1)?);
    let (header, len) = if first < 0x80 {
        (2, first)
    } else {
        let count = first & 0x7f;
        if count == 0 || count > 4 {
            return None;
        }
        let len = der
            .get(2..2 + count)?
            .iter()
            .fold(0usize, |acc, b| (acc << 8) | usize::from(*b));
        (2 + count, len)
    };
    let end = header.checked_add(len)?;
    Some((der.get(..end)?, &der[header..end], &der[end..]))
}

/// The certificate's SubjectPublicKeyInfo, hashed the way Chromium's
/// `--ignore-certificate-errors-spki-list` expects it.
fn public_key_hash(cert: &[u8]) -> Option<String> {
    let (_, cert, _) = der_element(cert)?;
    let (_, mut fields, _) = der_element(cert)?;
    if *fields.first()? == 0xa0 {
        fields = der_element(fields)?.2; // version
    }
    // serial number, signature algorithm, issuer, validity, subject
    for _ in 0..5 {
        fields = der_element(fields)?.2;
    }
    let (key, _, _) = der_element(fields)?;
    Some(STANDARD.encode(Sha256::digest(key)))
}

fn fetch(host: &str, port: u16, trusted: bool) -> Option<Presented> {
    let host = host.trim().trim_start_matches('[').trim_end_matches(']');
    let stream = (host, port)
        .to_socket_addrs()
        .ok()?
        .find_map(|addr| TcpStream::connect_timeout(&addr, TIMEOUT).ok())?;
    stream.set_read_timeout(Some(TIMEOUT)).ok()?;
    stream.set_write_timeout(Some(TIMEOUT)).ok()?;

    // Nothing is sent over the unverified connection; it only reads the certificate.
    let connector = TlsConnector::builder()
        .danger_accept_invalid_certs(!trusted)
        .danger_accept_invalid_hostnames(!trusted)
        .build()
        .ok()?;
    let tls = connector.connect(host, stream).ok()?;
    let cert = tls.peer_certificate().ok()??.to_der().ok()?;
    let key = public_key_hash(&cert)?;
    Some(Presented { key, trusted })
}

fn load_keys(path: &Path) -> Result<BTreeMap<String, String>, String> {
    match std::fs::read_to_string(path) {
        Ok(raw) => serde_json::from_str(&raw)
            .map_err(|e| format!("Sertifika kayıtları okunamadı ({}): {e}", path.display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(format!("Sertifika kayıtları okunamadı ({}): {e}", path.display())),
    }
}

fn save_keys(path: &Path, keys: &BTreeMap<String, String>) -> Result<(), String> {
    let write = || -> io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(keys)?)?;
        std::fs::rename(&tmp, path)
    };
    write().map_err(|e| format!("Sertifika kaydedilemedi: {e}"))
}

fn check_blocking(
    path: PathBuf,
    host: &HostConfig,
    approved: Option<&str>,
) -> Result<CertCheck, String> {
    let presented =
        fetch(&host.host, host.port, true).or_else(|| fetch(&host.host, host.port, false));
    // Without an answer nothing is accepted here, so the browser applies its normal rules.
    let Some(presented) = presented else {
        return Ok(CertCheck::Accept(None));
    };

    let address = host.socket_addr_string().to_ascii_lowercase();
    let mut keys = load_keys(&path)?;
    match judge(keys.get(&address).map(String::as_str), &presented, approved) {
        Verdict::Known => {}
        Verdict::Changed => return Ok(CertCheck::Changed(presented.key)),
        Verdict::Remember => {
            let identity = if presented.trusted { SYSTEM_TRUSTED } else { &presented.key };
            keys.insert(address, identity.to_string());
            save_keys(&path, &keys)?;
        }
    }
    Ok(CertCheck::Accept((!presented.trusted).then_some(presented.key)))
}

/// `approved` is the new key the user explicitly accepted after a warning.
pub async fn check(
    app: &AppHandle,
    host: &HostConfig,
    approved: Option<String>,
) -> Result<CertCheck, String> {
    if host.protocol != "https" {
        return Ok(CertCheck::Accept(None));
    }
    let path = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("Uygulama veri klasörü alınamadı: {e}"))?
        .join(KEYS_FILE_NAME);
    let host = host.clone();
    tauri::async_runtime::spawn_blocking(move || check_blocking(path, &host, approved.as_deref()))
        .await
        .map_err(|e| format!("Sertifika denetlenemedi: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn presented(key: &str, trusted: bool) -> Presented {
        Presented { key: key.to_string(), trusted }
    }

    #[test]
    fn remembers_the_first_key_and_reports_a_different_one() {
        let new = presented("new", false);
        assert_eq!(judge(None, &new, None), Verdict::Remember);
        assert_eq!(judge(Some("new"), &new, None), Verdict::Known);
        assert_eq!(judge(Some("old"), &new, None), Verdict::Changed);
        assert_eq!(judge(Some("old"), &new, Some("new")), Verdict::Remember);
        // Approval counts only for the key that was shown to the user.
        assert_eq!(judge(Some("old"), &new, Some("other")), Verdict::Changed);
    }

    #[test]
    fn trusted_hosts_may_renew_but_not_become_untrusted() {
        assert_eq!(judge(Some(SYSTEM_TRUSTED), &presented("b", true), None), Verdict::Known);
        assert_eq!(judge(Some("old"), &presented("b", true), None), Verdict::Remember);
        assert_eq!(judge(Some(SYSTEM_TRUSTED), &presented("b", false), None), Verdict::Changed);
    }

    #[test]
    fn hashes_the_public_key_like_openssl() {
        // openssl x509 -pubkey -noout | openssl pkey -pubin -outform der | openssl sha256 -binary | base64
        let cert = STANDARD.decode(TEST_CERT).unwrap();
        assert_eq!(public_key_hash(&cert).as_deref(), Some(TEST_KEY_HASH));
        assert_eq!(public_key_hash(&cert[..40]), None);
        assert_eq!(public_key_hash(&[]), None);
    }

    const TEST_CERT: &str = "MIIBeDCCAR2gAwIBAgIUASH69CdcAe6opW1qv5XBDgyCn+swCgYIKoZIzj0EAwIwETEPMA0GA1UEAwwGdGVzdC1hMB4XDTI2MTIyODE4MDQ0NVoXDTI3MDEyNzE4MDQ0NVowETEPMA0GA1UEAwwGdGVzdC1hMFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEICUrXAVMGf20FHxvx2RZ4xaOD5itAoC/sH4gFx4L3ySlb/mDVLl+Egb5kA13URYv4ju7EPaJSavAQczo45FrO6NTMFEwHQYDVR0OBBYEFIW1svLsC1ZIlAcqkzNsO86cbWvlMB8GA1UdIwQYMBaAFIW1svLsC1ZIlAcqkzNsO86cbWvlMA8GA1UdEwEB/wQFMAMBAf8wCgYIKoZIzj0EAwIDSQAwRgIhANwJpfVy6jKqNRGH3iiXWhvsPIqpfxbk0HDq8XzocJFcAiEAkXk8y01kD+Rf0hP5QA3XZS7RNm/n7ru5OPUcc3FZKJk=";
    const TEST_KEY_HASH: &str = "uBmYHmqWUN5vgkA9Oct6odUGoEkoKuU0SshS+/zymSA=";
}
