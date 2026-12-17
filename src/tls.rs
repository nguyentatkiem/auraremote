use anyhow::Result;
use rcgen::{CertificateParams, DnType, KeyPair, SanType};
use std::net::IpAddr;
use std::path::PathBuf;

pub struct TlsMaterial {
    pub cert_pem: Vec<u8>,
    pub key_pem: Vec<u8>,
}

fn tls_dir() -> PathBuf {
    let base = std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."));
    base.join(".auraremote").join("tls")
}

/// Generates (or loads cached) self-signed TLS cert covering localhost, LAN IP, and Tailscale IP.
/// Enables HTTPS/WSS so mobile browsers allow Web Speech API (Voice-to-Action) & Clipboard API.
pub fn ensure_tls_cert(extra_hosts: &[String]) -> Result<TlsMaterial> {
    let dir = tls_dir();
    let cert_path = dir.join("cert.pem");
    let key_path = dir.join("key.pem");

    // Generate fresh cert including current LAN/Tailscale IPs so SAN always matches
    let mut sans = vec![
        SanType::DnsName("localhost".try_into()?),
        SanType::IpAddress("127.0.0.1".parse::<IpAddr>()?),
    ];

    for h in extra_hosts {
        if let Ok(ip) = h.parse::<IpAddr>() {
            if !sans.iter().any(|s| matches!(s, SanType::IpAddress(a) if a == &ip)) {
                sans.push(SanType::IpAddress(ip));
            }
        } else if let Ok(dns) = h.clone().try_into() {
            sans.push(SanType::DnsName(dns));
        }
    }

    let mut params = CertificateParams::default();
    params.subject_alt_names = sans;
    params
        .distinguished_name
        .push(DnType::CommonName, "AuraRemote Local P2P Host");

    let key_pair = KeyPair::generate()?;
    let cert = params.self_signed(&key_pair)?;
    let cert_pem = cert.pem().into_bytes();
    let key_pem = key_pair.serialize_pem().into_bytes();

    if std::fs::create_dir_all(&dir).is_ok() {
        let _ = std::fs::write(&cert_path, &cert_pem);
        let _ = std::fs::write(&key_path, &key_pem);
    }

    Ok(TlsMaterial { cert_pem, key_pem })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ensure_tls_cert_generates_valid_pem() {
        let mat = ensure_tls_cert(&["192.168.1.50".to_string(), "100.64.0.10".to_string()]).unwrap();
        let cert_str = String::from_utf8(mat.cert_pem).unwrap();
        let key_str = String::from_utf8(mat.key_pem).unwrap();
        assert!(cert_str.contains("BEGIN CERTIFICATE"));
        assert!(key_str.contains("BEGIN PRIVATE KEY"));
    }
}
