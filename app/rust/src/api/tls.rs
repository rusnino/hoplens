//! TLS check API for Dart — an adapter over `hoplens-tls`.

use std::io;
use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

use anyhow::anyhow;
use hoplens_tls as tls;

use super::probe::{probe_error, IpFamily};

/// For each step: connecting, the handshake, the HTTP answer.
const TIMEOUT: Duration = Duration::from_secs(5);

/// One certificate, as the server sent it.
pub struct TlsCert {
    /// Its common name, else its organization.
    pub subject: String,
    pub issuer: String,
    /// Subject alternative names: DNS names and IP addresses.
    pub names: Vec<String>,
    /// Unix times, in seconds.
    pub not_before: i64,
    pub not_after: i64,
    /// "EC 256-bit", "RSA 2048-bit", "Ed25519".
    pub key: String,
    pub self_signed: bool,
    /// SHA-256 of the certificate, lowercase hex.
    pub sha256: String,
    /// Embedded Certificate Transparency timestamps (signatures not
    /// checked).
    pub scts: Vec<TlsSct>,
    /// The certificate itself (DER), for asking its CA ([tls_revocation]).
    pub der: Vec<u8>,
}

/// A log's promise to publish the certificate.
pub struct TlsSct {
    /// The log's ID (SHA-256 of its key), base64.
    pub log_id: String,
    /// When the log saw it, Unix seconds.
    pub logged: i64,
}

/// The OCSP answer the server stapled to the handshake (signature not
/// checked).
pub struct TlsOcsp {
    /// "good", "revoked", "unknown", "unreadable".
    pub status: String,
    /// When it was revoked, Unix seconds.
    pub revoked: Option<i64>,
    pub produced: Option<i64>,
    pub this_update: Option<i64>,
    pub next_update: Option<i64>,
    /// Signed by the certificate's CA (or a responder it certified) and
    /// about this certificate (`hoplens_tls::stapled_signed`); none when
    /// that cannot be told (no issuer sent, an unusual algorithm).
    pub signed: Option<bool>,
}

/// The answer to `GET /` over the connection.
pub struct TlsHttp {
    pub status: u16,
    pub server: Option<String>,
    pub location: Option<String>,
}

/// What a TLS check found.
pub struct TlsReport {
    pub host: String,
    /// The name sent and checked.
    pub sni: String,
    pub address: String,
    pub port: u16,
    /// Name lookup; none for an address.
    pub dns_ms: Option<f64>,
    pub tcp_ms: f64,
    pub starttls_ms: Option<f64>,
    pub tls_ms: Option<f64>,
    /// From the HTTP request to the answer's first byte.
    pub first_byte_ms: Option<f64>,
    /// "TLS 1.3".
    pub version: Option<String>,
    pub cipher: Option<String>,
    pub key_exchange: Option<String>,
    pub alpn: Option<String>,
    /// The server's own certificate first.
    pub chain: Vec<TlsCert>,
    /// Valid for the public web (Mozilla's roots); none without a
    /// certificate.
    pub public_trusted: Option<bool>,
    /// "yes", or why not: "unknown_issuer", "expired", "wrong_name"…
    pub public_trust: Option<String>,
    /// Why not, for a person: "unknown issuer", "issued for another name"…
    pub public_problem: Option<String>,
    /// Valid for this phone (its own verifier: the CAs it ships and the ones
    /// a profile or the user installed); none when the phone was not asked.
    pub device_trusted: Option<bool>,
    /// Why not, for a person.
    pub device_problem: Option<String>,
    pub http: Option<TlsHttp>,
    /// "SMTP", when the connection was upgraded with STARTTLS.
    pub starttls: Option<String>,
    /// "smtp", "imap", "pop3", "ldap", "ftp", "postgres".
    pub starttls_id: Option<String>,
    /// The server's plain-text greeting before the upgrade.
    pub starttls_banner: Option<String>,
    /// None when the server staples no OCSP answer.
    pub ocsp: Option<TlsOcsp>,
    /// "ok", "expires_soon", "intercepted", "untrusted", "expired",
    /// "not_yet_valid", "wrong_name", "invalid", "handshake_failed",
    /// "revoked", "starttls_refused", "starttls_stripped", "starttls_failed".
    pub verdict: String,
    /// The verdict in a sentence, lowercase first.
    pub summary: String,
    /// The product that intercepts, for "intercepted".
    pub interceptor: Option<String>,
    /// Whole days until the server's certificate expires (negative: since).
    pub days_left: Option<i64>,
    /// The CA at the top of the chain as sent.
    pub root_issuer: Option<String>,
}

/// Check TLS to `target`: "host", "host:port", "[v6]:port" or a URL —
/// `https://host[:port][/path]`, `smtp://`, `imaps://`, `ldaps://`,
/// `postgres://`… (`hoplens_tls::Target`; port 443 by default). Mail,
/// LDAP, FTP, XMPP, PostgreSQL and MySQL ports upgrade with STARTTLS first;
/// HTTPS ports and URLs get their `GET` answer. A certificate problem is a verdict, not an error;
/// an error means no TCP connection.
pub fn tls_check(target: String, family: IpFamily) -> anyhow::Result<TlsReport> {
    let (t, ip, dns) = resolve(&target, family)?;
    let opts = t.options(TIMEOUT, tls::IpVersion::Any);
    let mut checked = tls::check_addr_chain(
        SocketAddr::new(ip, t.port),
        &t.host,
        &opts,
        &crate::device_trust::trust(),
    )
    .map_err(|e| connect_error(ip, &t, e))?;
    checked.report.timings.dns = dns;
    let mut report = tls_report(&checked.report);
    for (cert, der) in report.chain.iter_mut().zip(&checked.chain) {
        cert.der = der.to_vec();
    }
    if let (Some(ocsp), Some(stapled)) = (report.ocsp.as_mut(), &checked.stapled_ocsp) {
        ocsp.signed = tls::stapled_signed(stapled, &checked.chain);
    }
    Ok(report)
}

/// The target read as `hoplens tls` reads it, its address of the IP
/// version chosen (NAT64 on an IPv6-only network) and the lookup's time.
fn resolve(
    target: &str,
    family: IpFamily,
) -> anyhow::Result<(tls::Target, IpAddr, Option<Duration>)> {
    let t = tls::Target::parse(target).map_err(|e| anyhow!(e))?;
    let chosen = match family {
        IpFamily::Auto => hoplens_probe::Family::Auto,
        IpFamily::V4 => hoplens_probe::Family::V4,
        IpFamily::V6 => hoplens_probe::Family::V6,
    };
    let looked_up = Instant::now();
    let ip = hoplens_probe::resolve_with(&t.host, chosen)?;
    let dns = t
        .host
        .parse::<IpAddr>()
        .is_err()
        .then(|| looked_up.elapsed());
    Ok((t, ip, dns))
}

/// A cipher suite the server accepted.
pub struct TlsSuite {
    /// IANA's name, as rustls spells it: "TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256",
    /// "TLS13_AES_256_GCM_SHA384".
    pub name: String,
    /// "0xc02f".
    pub code: String,
    /// "strong", "legacy", "no_forward_secrecy", "weak".
    pub strength: String,
    /// Why it is not strong: "3DES, 64-bit blocks", "CBC".
    pub note: Option<String>,
}

/// What the server said to one protocol version.
pub struct TlsVersionAnswer {
    /// "TLS 1.2".
    pub name: String,
    /// "tls1.2".
    pub id: String,
    pub accepted: bool,
    /// SSL 3.0 (broken), TLS 1.0 and 1.1 (deprecated).
    pub outdated: bool,
    /// In the order the server chose them.
    pub suites: Vec<TlsSuite>,
    /// The server keeps an order of its own; none with fewer than two.
    pub server_order: Option<bool>,
    /// Why not ("refused: protocol_version", "answers with TLS 1.2",
    /// "closed"), or why the list may be incomplete.
    pub note: Option<String>,
}

/// A TLS 1.3 key exchange group a server accepts.
pub struct TlsGroup {
    /// IANA's name: "X25519MLKEM768", "x25519".
    pub name: String,
    /// "0x11ec".
    pub code: String,
    /// ML-KEM, alone or with a classic curve.
    pub post_quantum: bool,
}

/// The versions and cipher suites a server accepts.
pub struct TlsAccepts {
    pub host: String,
    pub sni: String,
    pub address: String,
    pub port: u16,
    /// Newest first: TLS 1.3 to SSL 3.0.
    pub versions: Vec<TlsVersionAnswer>,
    /// TLS 1.3's key exchange groups it accepts, the newest kinds first.
    pub groups: Vec<TlsGroup>,
    /// The one it takes when offered all.
    pub preferred_group: Option<String>,
    /// Why the groups were not asked, or may be incomplete.
    pub groups_note: Option<String>,
    /// The groups in a sentence, lowercase first.
    pub groups_summary: String,
    /// ClientHellos sent, one connection each.
    pub hellos: u32,
    /// "ok", "dated", "weak", "none".
    pub grade: String,
    /// The versions and what to look at, lowercase first.
    pub summary: String,
}

/// Which protocol versions (SSL 3.0 to TLS 1.3) and cipher suites the
/// server at `target` accepts (`hoplens_tls::accepts_addr`): hand-built
/// ClientHellos, one connection each, STARTTLS first where the check
/// does it. An error means no TCP connection or STARTTLS refused.
pub fn tls_accepts(target: String, family: IpFamily) -> anyhow::Result<TlsAccepts> {
    let (t, ip, _) = resolve(&target, family)?;
    let opts = t.options(TIMEOUT, tls::IpVersion::Any);
    let a = tls::accepts_addr(SocketAddr::new(ip, t.port), &t.host, &opts).map_err(|e| {
        if e.to_string().starts_with("STARTTLS") {
            anyhow!("{e}")
        } else {
            connect_error(ip, &t, e)
        }
    })?;
    Ok(TlsAccepts {
        host: t.host.clone(),
        sni: a.sni.clone(),
        address: a.addr.ip().to_string(),
        port: a.addr.port(),
        versions: a
            .versions
            .iter()
            .map(|v| TlsVersionAnswer {
                name: v.protocol.name().to_owned(),
                id: v.protocol.id().to_owned(),
                accepted: v.accepted(),
                outdated: v.protocol.outdated(),
                suites: v
                    .suites
                    .iter()
                    .map(|s| TlsSuite {
                        name: s.name.to_owned(),
                        code: format!("{:#06x}", s.id),
                        strength: s.strength.id().to_owned(),
                        note: s.note().map(str::to_owned),
                    })
                    .collect(),
                server_order: v.server_order,
                note: v.note.clone(),
            })
            .collect(),
        groups: a
            .groups
            .accepted
            .iter()
            .map(|g| TlsGroup {
                name: g.name.to_owned(),
                code: format!("{:#06x}", g.id),
                post_quantum: g.post_quantum,
            })
            .collect(),
        preferred_group: a.groups.preferred.map(|g| g.name.to_owned()),
        groups_note: a.groups.note.clone(),
        groups_summary: a.groups.summary(),
        hellos: a.hellos,
        grade: a.grade().id().to_owned(),
        summary: a.summary(),
    })
}

/// What the certificate's CA says about it, asked by the app.
pub struct TlsRevocation {
    /// "ocsp", "crl"; none when nothing answered.
    pub source: Option<String>,
    /// The address asked last.
    pub url: Option<String>,
    /// "good", "revoked", "unknown", "unavailable".
    pub status: String,
    /// When it was revoked, Unix seconds.
    pub revoked: Option<i64>,
    pub this_update: Option<i64>,
    pub next_update: Option<i64>,
    /// The answer's signature checked against the issuer's key.
    pub signed: bool,
    /// Why there is no answer ("unavailable").
    pub reason: Option<String>,
    /// What failed on the way: "OCSP http://…: no answer in 5 s".
    pub tried: Vec<String>,
    /// The delta CRL read after the full one.
    pub delta: Option<String>,
    /// The answer in a sentence, lowercase first.
    pub summary: String,
}

/// Asks the CA of `chain`'s first certificate (DER, as [TlsCert::der])
/// whether it was revoked: its OCSP responder, else its CRL, at the
/// addresses the certificate names (`hoplens_tls::revocation`). The CA
/// learns which certificate was asked about.
pub fn tls_revocation(chain: Vec<Vec<u8>>) -> TlsRevocation {
    let certs: Vec<_> = chain
        .into_iter()
        .map(rustls::pki_types::CertificateDer::from)
        .collect();
    let r = tls::revocation(&certs, TIMEOUT);
    TlsRevocation {
        source: r.source.map(|s| s.id().to_owned()),
        url: r.url.clone(),
        status: r.status.id().to_owned(),
        revoked: match r.status {
            tls::RevocationStatus::Revoked(at) => at,
            _ => None,
        },
        this_update: r.this_update,
        next_update: r.next_update,
        signed: r.signed,
        reason: match &r.status {
            tls::RevocationStatus::Unavailable(why) => Some(why.clone()),
            _ => None,
        },
        tried: r.tried.clone(),
        delta: r.delta.clone(),
        summary: r.summary(),
    }
}

/// One SCT, checked against the browsers' log list.
pub struct TlsSctCheck {
    /// The log's ID, base64.
    pub log_id: String,
    /// "Google Argon2026h2"; none for a log not in the list.
    pub log: Option<String>,
    /// The log's operator: "Google".
    pub log_operator: Option<String>,
    /// "usable", "qualified", "readonly", "retired".
    pub log_state: Option<String>,
    /// When the log saw the certificate, Unix seconds.
    pub logged: i64,
    /// "certificate" (embedded) or "handshake" (a TLS 1.2 ServerHello).
    pub source: String,
    /// "valid", "invalid", "unknown_log", "unchecked".
    pub status: String,
    /// Why "unchecked".
    pub reason: Option<String>,
}

/// The certificate's Certificate Transparency, checked.
pub struct TlsTransparency {
    pub scts: Vec<TlsSctCheck>,
    /// The server answered a TLS 1.2 hello, so its handshake SCTs were seen
    /// (TLS 1.3 sends them encrypted).
    pub handshake_seen: bool,
    /// Valid SCTs Chrome's policy asks of it (2, or 3 embedded in a
    /// certificate valid over 180 days), from at least 2 operators.
    pub required_scts: u32,
    pub policy_met: bool,
    /// The SCTs in a sentence, lowercase first.
    pub summary: String,
    /// When the browsers' log list in the app was made.
    pub list_time: String,
}

/// The SCTs embedded in `chain`'s first certificate (DER, as
/// [TlsCert::der], its issuer next) and those the server at `target` sends
/// in a TLS 1.2 handshake, their signatures checked by the logs of
/// Chromium's list (`hoplens_tls::transparency`). Offline but for the one
/// hello to the server.
pub fn tls_transparency(target: String, family: IpFamily, chain: Vec<Vec<u8>>) -> TlsTransparency {
    let handshake = resolve(&target, family).ok().and_then(|(t, ip, _)| {
        let opts = t.options(TIMEOUT, tls::IpVersion::Any);
        tls::handshake_sct_list(SocketAddr::new(ip, t.port), &t.host, &opts)
            .ok()
            .flatten()
    });
    let certs: Vec<_> = chain
        .into_iter()
        .map(rustls::pki_types::CertificateDer::from)
        .collect();
    let t = tls::transparency(&certs, handshake.as_deref());
    TlsTransparency {
        scts: t
            .scts
            .iter()
            .map(|s| TlsSctCheck {
                log_id: s.log_id.clone(),
                log: s.log.map(str::to_owned),
                log_operator: s.operator.map(str::to_owned),
                log_state: s.log_state.map(str::to_owned),
                logged: s.timestamp,
                source: s.source.id().to_owned(),
                status: s.status.id().to_owned(),
                reason: match &s.status {
                    tls::SctStatus::Unchecked(why) => Some(why.clone()),
                    _ => None,
                },
            })
            .collect(),
        handshake_seen: handshake.is_some(),
        required_scts: t.required as u32,
        policy_met: t.policy_met,
        summary: t.summary(),
        list_time: t.list_time.to_owned(),
    }
}

fn connect_error(ip: IpAddr, t: &tls::Target, e: io::Error) -> anyhow::Error {
    let (host, port) = (&t.host, t.port);
    match e.kind() {
        io::ErrorKind::ConnectionRefused => {
            anyhow!("{host} refused the connection on port {port}: nothing listens there")
        }
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => anyhow!(
            "No answer from {host} on port {port}: a firewall drops the connection, or the host is down"
        ),
        io::ErrorKind::InvalidInput => anyhow!("{e}"),
        _ if e.raw_os_error().is_some() => probe_error(ip, e),
        _ => anyhow!("Cannot connect to {host} port {port}: {e}"),
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

pub(crate) fn tls_report(r: &tls::Report) -> TlsReport {
    let (public_trusted, public_problem) = match &r.public {
        None => (None, None),
        Some(tls::Trusted::Yes) => (Some(true), None),
        Some(tls::Trusted::No(p)) => (Some(false), Some(p.text())),
    };
    let (device_trusted, device_problem) = match &r.system {
        None => (None, None),
        Some(tls::Trusted::Yes) => (Some(true), None),
        Some(tls::Trusted::No(p)) => (Some(false), Some(p.text())),
    };
    TlsReport {
        host: r.host.clone(),
        sni: r.sni.clone(),
        address: r.addr.ip().to_string(),
        port: r.addr.port(),
        dns_ms: r.timings.dns.map(ms),
        tcp_ms: ms(r.timings.tcp),
        starttls_ms: r.timings.starttls.map(ms),
        tls_ms: r.timings.tls.map(ms),
        first_byte_ms: r.timings.first_byte.map(ms),
        version: r.version.clone(),
        cipher: r.cipher.clone(),
        key_exchange: r.key_exchange.clone(),
        alpn: r.alpn.clone(),
        chain: r
            .chain
            .iter()
            .map(|c| TlsCert {
                subject: c.subject.clone(),
                issuer: c.issuer.clone(),
                names: c.names.clone(),
                not_before: c.not_before,
                not_after: c.not_after,
                key: c.key.clone(),
                self_signed: c.self_signed,
                sha256: c.sha256.clone(),
                scts: c
                    .scts
                    .iter()
                    .map(|t| TlsSct {
                        log_id: t.log_id.clone(),
                        logged: t.timestamp,
                    })
                    .collect(),
                der: Vec::new(),
            })
            .collect(),
        public_trusted,
        public_trust: r.public.as_ref().map(|t| t.id().to_owned()),
        public_problem,
        device_trusted,
        device_problem,
        http: r.http.as_ref().map(|h| TlsHttp {
            status: h.status,
            server: h.server.clone(),
            location: h.location.clone(),
        }),
        starttls: r.starttls.as_ref().map(|s| s.protocol.name().to_owned()),
        starttls_id: r.starttls.as_ref().map(|s| s.protocol.id().to_owned()),
        starttls_banner: r.starttls.as_ref().and_then(|s| s.banner.clone()),
        ocsp: r.ocsp.as_ref().map(|o| TlsOcsp {
            status: o.status.id().to_owned(),
            revoked: match o.status {
                tls::OcspStatus::Revoked(at) => at,
                _ => None,
            },
            produced: o.produced,
            this_update: o.this_update,
            next_update: o.next_update,
            signed: None,
        }),
        verdict: r.verdict.id().to_owned(),
        summary: r.summary(),
        interceptor: match &r.verdict {
            tls::Verdict::Intercepted { by } => Some(by.clone()),
            _ => None,
        },
        days_left: r.days_left(),
        root_issuer: r.root_issuer().map(str::to_owned),
    }
}
