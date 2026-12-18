//! What a certificate says, for a person: names, issuer, dates, key.

use rustls::pki_types::CertificateDer;
use x509_parser::prelude::{FromDer, GeneralName, ParsedExtension, X509Certificate, X509Name};
use x509_parser::public_key::PublicKey;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertInfo {
    /// Its common name, else its organization, else the whole name.
    pub subject: String,
    pub issuer: String,
    /// Subject alternative names: DNS names and IP addresses.
    pub names: Vec<String>,
    /// Unix times.
    pub not_before: i64,
    pub not_after: i64,
    /// "EC 256-bit", "RSA 2048-bit", "Ed25519".
    pub key: String,
    pub self_signed: bool,
    /// SHA-256 of the DER, lowercase hex.
    pub sha256: String,
    /// Certificate Transparency timestamps embedded by the CA (publicly
    /// trusted certificates have two or more; a company CA or an
    /// interceptor usually none). Their signatures are not checked.
    pub scts: Vec<Sct>,
}

/// A log's promise to publish the certificate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sct {
    /// The log's ID (SHA-256 of its key), base64 as CT log lists write it.
    pub log_id: String,
    /// When the log saw it, Unix time.
    pub timestamp: i64,
}

impl CertInfo {
    pub fn parse(der: &CertificateDer<'_>) -> Option<CertInfo> {
        let (_, c) = X509Certificate::from_der(der.as_ref()).ok()?;
        let names = c
            .subject_alternative_name()
            .ok()
            .flatten()
            .map(|ext| {
                ext.value
                    .general_names
                    .iter()
                    .filter_map(|n| match n {
                        GeneralName::DNSName(d) => Some((*d).to_owned()),
                        GeneralName::IPAddress(b) => ip(b),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let key = match c.public_key().parsed() {
            Ok(PublicKey::RSA(k)) => format!("RSA {}-bit", k.key_size()),
            Ok(PublicKey::EC(k)) => format!("EC {}-bit", k.key_size()),
            Ok(PublicKey::DSA(_)) => "DSA".into(),
            Ok(PublicKey::GostR3410(_) | PublicKey::GostR3410_2012(_)) => "GOST".into(),
            Ok(PublicKey::Unknown(_)) | Err(_) => {
                match c.public_key().algorithm.algorithm.to_id_string().as_str() {
                    "1.3.101.112" => "Ed25519".into(),
                    "1.3.101.113" => "Ed448".into(),
                    other => other.to_owned(),
                }
            }
        };
        let scts = c
            .extensions()
            .iter()
            .filter_map(|e| match e.parsed_extension() {
                ParsedExtension::SCT(list) => Some(list),
                _ => None,
            })
            .flatten()
            .map(|sct| Sct {
                log_id: crate::der::base64(sct.id.key_id),
                timestamp: i64::try_from(sct.timestamp / 1000).unwrap_or(i64::MAX),
            })
            .collect();
        let digest = ring::digest::digest(&ring::digest::SHA256, der.as_ref());
        Some(CertInfo {
            subject: name(c.subject()),
            issuer: name(c.issuer()),
            names,
            not_before: c.validity().not_before.timestamp(),
            not_after: c.validity().not_after.timestamp(),
            key,
            self_signed: c.subject().as_raw() == c.issuer().as_raw(),
            sha256: digest.as_ref().iter().map(|b| format!("{b:02x}")).collect(),
            scts,
        })
    }

    /// Valid for `name`: one of its DNS names, a wildcard covering it (one
    /// label), or an IP address.
    pub fn covers(&self, name: &str) -> bool {
        let name = name.trim_end_matches('.').to_ascii_lowercase();
        self.names.iter().any(|n| {
            let n = n.to_ascii_lowercase();
            n == name
                || n.strip_prefix("*.").is_some_and(|rest| {
                    name.split_once('.')
                        .is_some_and(|(label, parent)| !label.is_empty() && parent == rest)
                })
        })
    }
}

fn name(n: &X509Name<'_>) -> String {
    let cn = n.iter_common_name().find_map(|a| a.as_str().ok());
    let org = || n.iter_organization().find_map(|a| a.as_str().ok());
    cn.or_else(org).map_or_else(|| n.to_string(), str::to_owned)
}

fn ip(b: &[u8]) -> Option<String> {
    match b.len() {
        4 => Some(std::net::Ipv4Addr::new(b[0], b[1], b[2], b[3]).to_string()),
        16 => {
            let a: [u8; 16] = b.try_into().ok()?;
            Some(std::net::Ipv6Addr::from(a).to_string())
        }
        _ => None,
    }
}
