//! Revocation from the CA: hoplens asks the certificate's CA itself, at the
//! addresses the certificate names — its OCSP responder (Authority
//! Information Access), else its CRL (CRL Distribution Points) — instead
//! of reading only what the server staples. The CA's answer is signed: it
//! is checked against the issuer's key (or a responder the issuer
//! certified), since it comes over plain HTTP, where anyone in between
//! could forge it.
//!
//! The CA learns which certificate was asked about and from which address:
//! the same as the phone's own certificate check may tell it.

use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use ring::digest::{digest, SHA1_FOR_LEGACY_USE_ONLY};
use rustls::pki_types::CertificateDer;
use x509_parser::asn1_rs::BitString;
use x509_parser::error::X509Error;
use x509_parser::prelude::{
    CertificateRevocationList, DistributionPointName, FromDer, GeneralName, ParsedExtension,
    X509Certificate,
};
use x509_parser::x509::{AlgorithmIdentifier, SubjectPublicKeyInfo};

use crate::der::{encode as el, generalized_time, take, tlv, whole};

/// Where the answer came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevocationSource {
    Ocsp,
    Crl,
}

impl RevocationSource {
    /// "ocsp", "crl".
    pub fn id(self) -> &'static str {
        match self {
            RevocationSource::Ocsp => "ocsp",
            RevocationSource::Crl => "crl",
        }
    }

    /// "OCSP", "CRL".
    pub fn name(self) -> &'static str {
        match self {
            RevocationSource::Ocsp => "OCSP",
            RevocationSource::Crl => "CRL",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RevocationStatus {
    Good,
    /// Revoked, at this Unix time.
    Revoked(Option<i64>),
    /// The OCSP responder does not know the certificate.
    Unknown,
    /// No answer to go by: why.
    Unavailable(String),
}

impl RevocationStatus {
    /// "good", "revoked", "unknown", "unavailable".
    pub fn id(&self) -> &'static str {
        match self {
            RevocationStatus::Good => "good",
            RevocationStatus::Revoked(_) => "revoked",
            RevocationStatus::Unknown => "unknown",
            RevocationStatus::Unavailable(_) => "unavailable",
        }
    }
}

/// What the certificate's CA says about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revocation {
    /// None when nothing answered.
    pub source: Option<RevocationSource>,
    /// The address asked last.
    pub url: Option<String>,
    pub status: RevocationStatus,
    /// The status as of this time (OCSP's thisUpdate, the CRL's) …
    pub this_update: Option<i64>,
    /// … until this one.
    pub next_update: Option<i64>,
    /// The answer's signature checked against the issuer's key (or its
    /// OCSP responder's, certified by the issuer). False only for an
    /// algorithm ring cannot check, or a CRL without the issuer at hand; a
    /// signature that does not check is no answer at all.
    pub signed: bool,
    /// What failed before the answer, or instead of one: "OCSP
    /// http://r3.o.lencr.org: no answer in 5 s".
    pub tried: Vec<String>,
    /// The delta CRL read after the full one, which revocations since it
    /// would be in (RFC 5280 5.2.4).
    pub delta: Option<String>,
}

impl Revocation {
    fn unavailable(why: impl Into<String>, tried: Vec<String>) -> Revocation {
        Revocation {
            source: None,
            url: None,
            status: RevocationStatus::Unavailable(why.into()),
            this_update: None,
            next_update: None,
            signed: false,
            tried,
            delta: None,
        }
    }

    /// The answer in a sentence, lowercase first: "not revoked, says its
    /// CA's OCSP responder (as of 2026-12-21)".
    pub fn summary(&self) -> String {
        let by = match self.source {
            Some(RevocationSource::Ocsp) => "its CA's OCSP responder",
            Some(RevocationSource::Crl) if self.delta.is_some() => {
                "its CA's revocation list (CRL) and its delta"
            }
            Some(RevocationSource::Crl) => "its CA's revocation list (CRL)",
            None => "its CA",
        };
        let as_of = self
            .this_update
            .map(|t| format!(" (as of {})", crate::date(t)))
            .unwrap_or_default();
        let unsigned = if self.signed {
            ""
        } else {
            "; its signature could not be checked"
        };
        match &self.status {
            RevocationStatus::Good => format!("not revoked, says {by}{as_of}{unsigned}"),
            RevocationStatus::Revoked(at) => format!(
                "revoked{}, says {by}{unsigned}",
                at.map(|t| format!(" on {}", crate::date(t)))
                    .unwrap_or_default()
            ),
            RevocationStatus::Unknown => {
                format!("{by} does not know the certificate{unsigned}")
            }
            RevocationStatus::Unavailable(why) => format!("not known: {why}"),
        }
    }
}

/// The largest CRL downloaded: big CAs' lists run to megabytes.
const MAX_CRL: usize = 12 << 20;
const MAX_OCSP: usize = 64 << 10;

/// Asks the CA of `chain`'s first certificate (as the server sent it, its
/// own first) whether it was revoked: its OCSP responder, then its CRL.
/// `timeout` is for each connection and each read.
pub fn revocation(chain: &[CertificateDer<'_>], timeout: Duration) -> Revocation {
    let mut tried = Vec::new();
    let Some(leaf_der) = chain.first() else {
        return Revocation::unavailable("no certificate", tried);
    };
    let Ok((_, leaf)) = X509Certificate::from_der(leaf_der) else {
        return Revocation::unavailable("the certificate cannot be read", tried);
    };
    if leaf.subject().as_raw() == leaf.issuer().as_raw() {
        return Revocation::unavailable("a self-signed certificate: no CA to ask", tried);
    }
    let (ocsp, crls, ca_issuers) = addresses(&leaf);
    if ocsp.is_empty() && crls.is_empty() {
        return Revocation::unavailable(
            "the certificate names no OCSP responder or revocation list",
            tried,
        );
    }
    // The issuer: the next certificate sent, else the one the certificate
    // says where to fetch.
    let mut fetched = Vec::new();
    let mut issuer_der: Option<&[u8]> = chain[1..]
        .iter()
        .map(|c| c.as_ref())
        .find(|c| issued(&leaf, c));
    if issuer_der.is_none() {
        for url in ca_issuers.iter().take(1) {
            match fetch(url, None, MAX_OCSP, timeout) {
                Ok(der) if issued(&leaf, &der) => fetched = der,
                Ok(_) => tried.push(format!("issuer {url}: not the issuer's certificate")),
                Err(e) => tried.push(format!("issuer {url}: {e}")),
            }
        }
        if !fetched.is_empty() {
            issuer_der = Some(&fetched);
        }
    }
    let issuer = issuer_der.and_then(|d| X509Certificate::from_der(d).ok().map(|(_, c)| c));

    if let Some(url) = ocsp.first() {
        match &issuer {
            None => tried.push("OCSP: the issuer's certificate is missing".into()),
            Some(issuer) => match ask_ocsp(url, &leaf, issuer, timeout) {
                Ok(r) => return Revocation { tried, ..r },
                Err(e) => tried.push(format!("OCSP {url}: {e}")),
            },
        }
    }
    for url in crls.iter().take(2) {
        match ask_crl(url, &leaf, issuer.as_ref(), timeout) {
            Ok(r) => {
                tried.extend(r.tried.iter().cloned());
                return Revocation { tried, ..r };
            }
            Err(e) => tried.push(format!("CRL {url}: {e}")),
        }
    }
    let why = if tried.len() == 1 {
        tried[0].clone()
    } else {
        "neither OCSP nor the CRL answered".to_owned()
    };
    Revocation::unavailable(why, tried)
}

/// Whether `der` is the certificate that signed `leaf`.
fn issued(leaf: &X509Certificate<'_>, der: &[u8]) -> bool {
    X509Certificate::from_der(der).is_ok_and(|(_, c)| {
        c.subject().as_raw() == leaf.issuer().as_raw()
            && leaf.verify_signature(Some(c.public_key())).is_ok()
    })
}

/// The certificate's OCSP responders, CRLs and issuer certificates: plain
/// `http://` addresses only.
fn addresses(leaf: &X509Certificate<'_>) -> (Vec<String>, Vec<String>, Vec<String>) {
    const OCSP: &str = "1.3.6.1.5.5.7.48.1";
    const CA_ISSUERS: &str = "1.3.6.1.5.5.7.48.2";
    let (mut ocsp, mut crls, mut issuers) = (Vec::new(), Vec::new(), Vec::new());
    let http = |n: &GeneralName<'_>| match n {
        GeneralName::URI(u) if u.to_ascii_lowercase().starts_with("http://") => {
            Some((*u).to_owned())
        }
        _ => None,
    };
    for e in leaf.extensions() {
        match e.parsed_extension() {
            ParsedExtension::AuthorityInfoAccess(aia) => {
                for d in aia.iter() {
                    let Some(url) = http(&d.access_location) else {
                        continue;
                    };
                    match d.access_method.to_id_string().as_str() {
                        OCSP => ocsp.push(url),
                        CA_ISSUERS => issuers.push(url),
                        _ => {}
                    }
                }
            }
            ParsedExtension::CRLDistributionPoints(points) => {
                for p in points.iter() {
                    if let Some(DistributionPointName::FullName(names)) = &p.distribution_point {
                        crls.extend(names.iter().filter_map(http));
                    }
                }
            }
            _ => {}
        }
    }
    (ocsp, crls, issuers)
}

/// The OCSP request for `leaf` (RFC 6960): its issuer's name and key
/// hashed with SHA-1, as every responder accepts, and its serial.
fn ocsp_request(leaf: &X509Certificate<'_>, issuer: &X509Certificate<'_>) -> Vec<u8> {
    let sha1 = |b: &[u8]| digest(&SHA1_FOR_LEGACY_USE_ONLY, b).as_ref().to_vec();
    let algorithm = el(
        0x30,
        &[el(0x06, b"\x2b\x0e\x03\x02\x1a"), el(0x05, &[])].concat(),
    );
    let cert_id = el(
        0x30,
        &[
            algorithm,
            el(0x04, &sha1(leaf.issuer().as_raw())),
            el(0x04, &sha1(&issuer.public_key().subject_public_key.data)),
            el(0x02, leaf.raw_serial()),
        ]
        .concat(),
    );
    let request = el(0x30, &cert_id);
    let list = el(0x30, &request);
    el(0x30, &el(0x30, &list))
}

fn ask_ocsp(
    url: &str,
    leaf: &X509Certificate<'_>,
    issuer: &X509Certificate<'_>,
    timeout: Duration,
) -> Result<Revocation, String> {
    let body = fetch(url, Some(&ocsp_request(leaf, issuer)), MAX_OCSP, timeout)?;
    let basic = basic_response(&body)?;
    let signed = signed_by(&basic, issuer);
    let Some(signed) = signed else {
        return Err("its signature does not check".into());
    };
    let serial = leaf.raw_serial();
    let single = basic
        .responses
        .iter()
        .find(|r| r.serial == serial)
        .ok_or("an answer about another certificate")?;
    Ok(Revocation {
        source: Some(RevocationSource::Ocsp),
        url: Some(url.to_owned()),
        status: single.status.clone(),
        this_update: single.this_update,
        next_update: single.next_update,
        signed,
        tried: Vec::new(),
        delta: None,
    })
}

/// Whether `issuer` signed the answer, or a responder it certified for OCSP
/// signing: `Some(true)` it checks, `Some(false)` an algorithm ring cannot
/// check, `None` it does not check.
fn signed_by(basic: &Basic<'_>, issuer: &X509Certificate<'_>) -> Option<bool> {
    fn by(key: &SubjectPublicKeyInfo<'_>, basic: &Basic<'_>) -> Option<bool> {
        match check(key, basic) {
            Ok(()) => Some(true),
            Err(X509Error::SignatureUnsupportedAlgorithm) => Some(false),
            Err(_) => None,
        }
    }
    if let Some(signed) = by(issuer.public_key(), basic) {
        return Some(signed);
    }
    basic.certs.iter().find_map(|der| {
        let (_, responder) = X509Certificate::from_der(der).ok()?;
        let certified = responder.issuer().as_raw() == issuer.subject().as_raw()
            && responder
                .verify_signature(Some(issuer.public_key()))
                .is_ok()
            && responder
                .extended_key_usage()
                .ok()
                .flatten()
                .is_some_and(|u| u.value.ocsp_signing);
        if certified {
            by(responder.public_key(), basic)
        } else {
            None
        }
    })
}

/// Whether the OCSP answer a server stapled (`ocsp`, as
/// [crate::Checked::stapled_ocsp] has it) is signed by the CA of `chain`'s
/// first certificate, or a responder it certified, and is about that
/// certificate: `Some(true)` it is, `Some(false)` its signature does not
/// check or it is about another certificate, `None` when that cannot be
/// told (no issuer sent, an algorithm ring cannot check, not readable).
pub fn stapled_signed(ocsp: &[u8], chain: &[CertificateDer<'_>]) -> Option<bool> {
    let (_, leaf) = X509Certificate::from_der(chain.first()?).ok()?;
    let issuer = chain[1..]
        .iter()
        .filter_map(|d| X509Certificate::from_der(d).ok().map(|(_, c)| c))
        .find(|c| c.subject().as_raw() == leaf.issuer().as_raw())?;
    let basic = read_basic(ocsp)?;
    match signed_by(&basic, &issuer) {
        None => Some(false),
        Some(false) => None,
        Some(true) => Some(
            basic
                .responses
                .iter()
                .any(|r| r.serial == leaf.raw_serial()),
        ),
    }
}

fn check(key: &SubjectPublicKeyInfo<'_>, b: &Basic<'_>) -> Result<(), X509Error> {
    let (_, algorithm) = AlgorithmIdentifier::from_der(b.algorithm)
        .map_err(|_| X509Error::InvalidAlgorithmIdentifier)?;
    let (&unused, bits) = b
        .signature
        .split_first()
        .ok_or(X509Error::InvalidSignatureValue)?;
    let signature = BitString::new(unused, bits);
    x509_parser::verify::verify_signature(key, &algorithm, &signature, b.signed)
}

fn ask_crl(
    url: &str,
    leaf: &X509Certificate<'_>,
    issuer: Option<&X509Certificate<'_>>,
    timeout: Duration,
) -> Result<Revocation, String> {
    let body = fetch(url, None, MAX_CRL, timeout)?;
    let (_, crl) = x509_parser::parse_x509_crl(&body).map_err(|_| "not a CRL")?;
    if crl.issuer().as_raw() != leaf.issuer().as_raw() {
        return Err("a list of another CA".into());
    }
    let signed = match issuer.map(|i| crl.verify_signature(i.public_key())) {
        Some(Ok(())) => true,
        Some(Err(X509Error::SignatureUnsupportedAlgorithm)) | None => false,
        Some(Err(_)) => return Err("its signature does not check".into()),
    };
    if crl
        .extensions()
        .iter()
        .any(|e| e.oid.to_id_string() == DELTA_INDICATOR)
    {
        return Err("a delta list, not a full one".into());
    }
    // A partitioned CRL says which certificates it covers: the one asked
    // for must be among them (RFC 5280 5.2.5).
    for e in crl.extensions() {
        if let ParsedExtension::IssuingDistributionPoint(idp) = e.parsed_extension() {
            if idp.only_contains_ca_certs || idp.only_contains_attribute_certs {
                return Err("a list of CA certificates only".into());
            }
            if idp.indirect_crl {
                return Err("an indirect list, of other CAs' revocations".into());
            }
            if idp.only_some_reasons.is_some() {
                return Err("a list of some revocation reasons only".into());
            }
            if let Some(DistributionPointName::FullName(names)) = &idp.distribution_point {
                let uris: Vec<&str> = names
                    .iter()
                    .filter_map(|n| match n {
                        GeneralName::URI(u) => Some(*u),
                        _ => None,
                    })
                    .collect();
                if !uris.is_empty() && !uris.iter().any(|u| u.eq_ignore_ascii_case(url)) {
                    return Err(format!("the partition of {}", uris[0]));
                }
            }
        }
    }
    let serial = &leaf.tbs_certificate.serial;
    let listed = crl
        .iter_revoked_certificates()
        .find(|r| r.serial() == serial);
    let mut status = match listed {
        Some(r) => RevocationStatus::Revoked(Some(r.revocation_date.timestamp())),
        None => RevocationStatus::Good,
    };
    let on_hold = listed
        .and_then(|r| r.reason_code())
        .is_some_and(|(_, r)| r.0 == 6);
    let mut tried = Vec::new();
    let mut delta = None;
    // Revocations since the full list, in its delta list (RFC 5280 5.2.4):
    // where the list or the certificate names one.
    let deltas: Vec<String> = crl
        .extensions()
        .iter()
        .chain(leaf.extensions())
        .filter(|e| e.oid.to_id_string() == FRESHEST_CRL)
        .flat_map(|e| http_uris(e.value))
        .collect();
    if let Some(delta_url) = deltas.first() {
        match ask_delta(delta_url, &crl, leaf, issuer, timeout) {
            Ok(entry) => {
                delta = Some(delta_url.clone());
                match entry {
                    Some((_, Some(8))) if on_hold => status = RevocationStatus::Good,
                    Some((_, Some(8))) | None => {}
                    Some((at, _)) => status = RevocationStatus::Revoked(Some(at)),
                }
            }
            Err(e) => tried.push(format!("delta CRL {delta_url}: {e}")),
        }
    }
    Ok(Revocation {
        source: Some(RevocationSource::Crl),
        url: Some(url.to_owned()),
        status,
        this_update: Some(crl.last_update().timestamp()),
        next_update: crl.next_update().map(|t| t.timestamp()),
        signed,
        tried,
        delta,
    })
}

const DELTA_INDICATOR: &str = "2.5.29.27";
const FRESHEST_CRL: &str = "2.5.29.46";

/// The certificate's entry in the delta list at `url` for the full list
/// `base`: when it was revoked and why (8: removeFromCRL), or none.
fn ask_delta(
    url: &str,
    base: &CertificateRevocationList<'_>,
    leaf: &X509Certificate<'_>,
    issuer: Option<&X509Certificate<'_>>,
    timeout: Duration,
) -> Result<Option<(i64, Option<u8>)>, String> {
    let body = fetch(url, None, MAX_CRL, timeout)?;
    let (_, crl) = x509_parser::parse_x509_crl(&body).map_err(|_| "not a CRL")?;
    if crl.issuer().as_raw() != base.issuer().as_raw() {
        return Err("a list of another CA".into());
    }
    if let Some(Err(e)) = issuer.map(|i| crl.verify_signature(i.public_key())) {
        if e != X509Error::SignatureUnsupportedAlgorithm {
            return Err("its signature does not check".into());
        }
    }
    let indicator = crl
        .extensions()
        .iter()
        .find(|e| e.oid.to_id_string() == DELTA_INDICATOR)
        .ok_or("not a delta list")?;
    // It applies to a full list at least as new as the one it names.
    let mut v = indicator.value;
    let needed = take(&mut v, 0x02).ok_or("not a delta list")?;
    if let Some(number) = base.crl_number() {
        let trim = |b: &[u8]| {
            let start = b.iter().position(|&x| x != 0).unwrap_or(b.len());
            b[start..].to_vec()
        };
        let (have, need) = (trim(&number.to_bytes_be()), trim(needed));
        if (have.len(), &have) < (need.len(), &need) {
            return Err("for a newer full list than the one read".into());
        }
    }
    let serial = &leaf.tbs_certificate.serial;
    let entry = crl
        .iter_revoked_certificates()
        .find(|r| r.serial() == serial)
        .map(|r| {
            (
                r.revocation_date.timestamp(),
                r.reason_code().map(|(_, c)| c.0),
            )
        });
    Ok(entry)
}

/// The `http://` URIs of a CRLDistributionPoints value (FreshestCRL has
/// the same form): distributionPoint [0] → fullName [0] → URIs [6].
fn http_uris(value: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut d = value;
    let Some(mut points) = take(&mut d, 0x30) else {
        return out;
    };
    while let Some(mut point) = take(&mut points, 0x30) {
        let Some(mut name) = take(&mut point, 0xa0) else {
            continue;
        };
        let Some(mut full) = take(&mut name, 0xa0) else {
            continue;
        };
        while let Some((tag, uri)) = tlv(&mut full) {
            if let (0x86, Ok(uri)) = (tag, std::str::from_utf8(uri)) {
                if uri.to_ascii_lowercase().starts_with("http://") {
                    out.push(uri.to_owned());
                }
            }
        }
    }
    out
}

/// The parts of a BasicOCSPResponse its signature covers and checks.
struct Basic<'a> {
    /// tbsResponseData, whole: what is signed.
    signed: &'a [u8],
    /// The signature's AlgorithmIdentifier, whole.
    algorithm: &'a [u8],
    /// The BIT STRING's contents, its unused-bits byte first.
    signature: &'a [u8],
    certs: Vec<&'a [u8]>,
    responses: Vec<Single<'a>>,
}

struct Single<'a> {
    serial: &'a [u8],
    status: RevocationStatus,
    this_update: Option<i64>,
    next_update: Option<i64>,
}

fn basic_response(der: &[u8]) -> Result<Basic<'_>, String> {
    read_basic(der).ok_or_else(|| {
        // responseStatus, if that much can be read.
        let mut d = der;
        let status = take(&mut d, 0x30).and_then(|mut r| take(&mut r, 0x0a));
        match status {
            Some([1]) => "the responder says the request was malformed".into(),
            Some([2]) => "the responder had an internal error".into(),
            Some([3]) => "the responder asks to try later".into(),
            Some([5]) => "the responder wants a signed request".into(),
            Some([6]) => "the responder does not answer for this CA".into(),
            _ => "not an OCSP answer".into(),
        }
    })
}

fn read_basic(der: &[u8]) -> Option<Basic<'_>> {
    let mut d = der;
    let mut response = take(&mut d, 0x30)?;
    if take(&mut response, 0x0a)? != [0] {
        return None;
    }
    let mut bytes = take(&mut take(&mut response, 0xa0)?, 0x30)?;
    if take(&mut bytes, 0x06)? != b"\x2b\x06\x01\x05\x05\x07\x30\x01\x01" {
        return None;
    }
    let mut basic = take(&mut take(&mut bytes, 0x04)?, 0x30)?;
    let signed = whole(&mut basic, 0x30)?;
    let algorithm = whole(&mut basic, 0x30)?;
    let signature = take(&mut basic, 0x03)?;
    let mut certs = Vec::new();
    if let Some(mut list) = take(&mut basic, 0xa0).and_then(|mut l| take(&mut l, 0x30)) {
        while let Some(c) = whole(&mut list, 0x30) {
            certs.push(c);
        }
    }

    let mut data = signed;
    let mut data = take(&mut data, 0x30)?;
    let _version = take(&mut data, 0xa0);
    let (id, _) = tlv(&mut data)?; // responderID
    if id != 0xa1 && id != 0xa2 {
        return None;
    }
    let _produced = take(&mut data, 0x18)?;
    let mut list = take(&mut data, 0x30)?;
    let mut responses = Vec::new();
    while let Some(mut single) = take(&mut list, 0x30) {
        let mut cert_id = take(&mut single, 0x30)?;
        let _algorithm = take(&mut cert_id, 0x30)?;
        let _name = take(&mut cert_id, 0x04)?;
        let _key = take(&mut cert_id, 0x04)?;
        let serial = take(&mut cert_id, 0x02)?;
        let status = match tlv(&mut single)? {
            (0x80, _) => RevocationStatus::Good,
            (0xa1, mut revoked) => {
                RevocationStatus::Revoked(take(&mut revoked, 0x18).and_then(generalized_time))
            }
            (0x82, _) => RevocationStatus::Unknown,
            _ => return None,
        };
        let this_update = take(&mut single, 0x18).and_then(generalized_time);
        let next_update = take(&mut single, 0xa0)
            .and_then(|mut n| take(&mut n, 0x18))
            .and_then(generalized_time);
        responses.push(Single {
            serial,
            status,
            this_update,
            next_update,
        });
    }
    Some(Basic {
        signed,
        algorithm,
        signature,
        certs,
        responses,
    })
}

/// `GET url`, or `POST` of an OCSP request: the body of a 200 answer, at
/// most `max` bytes, following two redirects to `http://`.
fn fetch(url: &str, ocsp: Option<&[u8]>, max: usize, timeout: Duration) -> Result<Vec<u8>, String> {
    let mut url = url.to_owned();
    for _ in 0..3 {
        match fetch_once(&url, ocsp, max, timeout)? {
            Fetched::Body(b) => return Ok(b),
            Fetched::Moved(to) if to.to_ascii_lowercase().starts_with("http://") => url = to,
            Fetched::Moved(to) => return Err(format!("redirected to {to}")),
        }
    }
    Err("too many redirects".into())
}

enum Fetched {
    Body(Vec<u8>),
    Moved(String),
}

fn fetch_once(
    url: &str,
    ocsp: Option<&[u8]>,
    max: usize,
    timeout: Duration,
) -> Result<Fetched, String> {
    let rest = url
        .get(7..)
        .filter(|_| url[..7].eq_ignore_ascii_case("http://"))
        .ok_or("not an http:// address")?;
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if !h.ends_with(']') || authority.starts_with('[') => match p.parse() {
            Ok(p) => (h, p),
            Err(_) => (authority, 80),
        },
        _ => (authority, 80),
    };
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let addrs: Vec<_> = (bare, port)
        .to_socket_addrs()
        .map_err(|e| format!("{bare}: {e}"))?
        .collect();
    let mut sock = None;
    let mut last = String::from("no address");
    for a in addrs.iter().take(2) {
        match TcpStream::connect_timeout(a, timeout) {
            Ok(s) => {
                sock = Some(s);
                break;
            }
            Err(e) => last = io_text(&e, timeout),
        }
    }
    let mut sock = sock.ok_or(last)?;
    sock.set_read_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    sock.set_write_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    let mut request = format!(
        "{} {path} HTTP/1.1\r\nHost: {authority}\r\nUser-Agent: hoplens/{}\r\nAccept: */*\r\nConnection: close\r\n",
        if ocsp.is_some() { "POST" } else { "GET" },
        env!("CARGO_PKG_VERSION")
    )
    .into_bytes();
    if let Some(body) = ocsp {
        request.extend(
            format!(
                "Content-Type: application/ocsp-request\r\nContent-Length: {}\r\n",
                body.len()
            )
            .bytes(),
        );
    }
    request.extend(b"\r\n");
    request.extend(ocsp.unwrap_or_default());
    sock.write_all(&request).map_err(|e| io_text(&e, timeout))?;

    // The whole answer within a few times the timeout, however it trickles.
    let deadline = Instant::now() + timeout * 4;
    let mut answer = Vec::new();
    let mut buf = vec![0u8; 64 << 10];
    let head_end = loop {
        if let Some(i) = answer.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        if answer.len() > 32 << 10 {
            return Err("not an HTTP answer".into());
        }
        let n = read_some(&mut sock, &mut buf, deadline, timeout)?;
        if n == 0 {
            return Err("closed before answering".into());
        }
        answer.extend_from_slice(&buf[..n]);
    };
    let head = String::from_utf8_lossy(&answer[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let status: u16 = lines
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse().ok())
        .ok_or("not an HTTP answer")?;
    let header = |name: &str| {
        head.split("\r\n").skip(1).find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim()
                .eq_ignore_ascii_case(name)
                .then(|| v.trim().to_owned())
        })
    };
    if matches!(status, 301 | 302 | 303 | 307 | 308) {
        if let Some(to) = header("location") {
            return Ok(Fetched::Moved(to));
        }
    }
    if status != 200 {
        return Err(format!("HTTP {status}"));
    }
    let length: Option<usize> = header("content-length").and_then(|v| v.parse().ok());
    if length.is_some_and(|n| n > max) {
        return Err(format!("larger than {} MB", max >> 20));
    }
    let chunked =
        header("transfer-encoding").is_some_and(|v| v.to_ascii_lowercase().contains("chunked"));
    let mut body = answer[head_end..].to_vec();
    loop {
        if length.is_some_and(|n| body.len() >= n) {
            body.truncate(length.unwrap_or(0));
            break;
        }
        if body.len() > max + (64 << 10) {
            return Err(format!("larger than {} MB", max >> 20));
        }
        let n = read_some(&mut sock, &mut buf, deadline, timeout)?;
        if n == 0 {
            if length.is_some() {
                return Err("cut short".into());
            }
            break;
        }
        body.extend_from_slice(&buf[..n]);
    }
    if chunked {
        body = dechunk(&body).ok_or("a broken chunked answer")?;
    }
    if body.len() > max {
        return Err(format!("larger than {} MB", max >> 20));
    }
    Ok(Fetched::Body(body))
}

fn read_some(
    sock: &mut TcpStream,
    buf: &mut [u8],
    deadline: Instant,
    timeout: Duration,
) -> Result<usize, String> {
    if Instant::now() > deadline {
        return Err("too slow".into());
    }
    sock.read(buf).map_err(|e| io_text(&e, timeout))
}

fn io_text(e: &io::Error, timeout: Duration) -> String {
    match e.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => {
            format!("no answer in {} s", timeout.as_secs_f64())
        }
        io::ErrorKind::ConnectionRefused => "connection refused".into(),
        _ => e.to_string(),
    }
}

/// A `Transfer-Encoding: chunked` body, joined.
fn dechunk(mut b: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let eol = b.windows(2).position(|w| w == b"\r\n")?;
        let size_text = std::str::from_utf8(&b[..eol]).ok()?;
        let size = usize::from_str_radix(size_text.split(';').next()?.trim(), 16).ok()?;
        b = &b[eol + 2..];
        if size == 0 {
            return Some(out);
        }
        out.extend_from_slice(b.get(..size)?);
        b = b.get(size + 2..)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks() {
        assert_eq!(
            dechunk(b"3\r\nabc\r\n2;x=1\r\nde\r\n0\r\n\r\n").unwrap(),
            b"abcde"
        );
        assert_eq!(dechunk(b"5\r\nab"), None);
    }

    #[test]
    fn elements_whole() {
        let mut d: &[u8] = b"\x30\x03\x02\x01\x05\x04\x00";
        assert_eq!(whole(&mut d, 0x30), Some(&b"\x30\x03\x02\x01\x05"[..]));
        assert_eq!(whole(&mut d, 0x04), Some(&b"\x04\x00"[..]));
        assert_eq!(el(0x04, &[0; 300])[..4], [0x04, 0x82, 0x01, 0x2c]);
    }

    #[test]
    fn statuses_said() {
        let mut r = Revocation::unavailable("x", Vec::new());
        r.source = Some(RevocationSource::Ocsp);
        r.signed = true;
        r.status = RevocationStatus::Good;
        r.this_update = Some(1_797_552_000);
        assert_eq!(
            r.summary(),
            "not revoked, says its CA's OCSP responder (as of 2026-12-18)"
        );
        r.status = RevocationStatus::Revoked(Some(1_796_083_200));
        r.source = Some(RevocationSource::Crl);
        r.signed = false;
        assert_eq!(
            r.summary(),
            "revoked on 2026-12-01, says its CA's revocation list (CRL); its signature could not be checked"
        );
    }
}
