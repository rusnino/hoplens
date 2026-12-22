//! TLS check: what a client meets when it opens a TLS connection to a host.
//! The protocol and cipher it gets, the certificate chain the server sends,
//! whether that chain is valid for the public web (Mozilla's roots) and for
//! this system (its own trust store), the times of each step and, for a web
//! server, the first byte of the answer. See docs/tls.md.
//!
//! The two trust stores tell interception apart. A chain the system trusts
//! but the public web does not was issued by a CA installed on this device:
//! a company CA (normal for internal services) or HTTPS interception by an
//! antivirus, a corporate proxy or a TLS-inspecting firewall, which issue a
//! certificate of their own for every site.
//!
//! The handshake always completes (the verifier records its verdicts and
//! accepts), so a bad certificate is reported, not an error. Plain TCP and
//! rustls: it works inside a phone's app sandbox, where the system trust
//! store is not readable (`system` is then `None`).
//!
//! Mail, LDAP, FTP, XMPP, PostgreSQL and MySQL ports that upgrade a plain
//! connection (STARTTLS) get their plain-text exchange first
//! ([`StartTls`]). The leaf certificate's embedded Certificate Transparency
//! timestamps and a stapled OCSP answer are read for what they say; neither
//! signature is checked.

use std::io::{self, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::WebPkiServerVerifier;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{
    CertificateError, ClientConfig, ClientConnection, DigitallySignedStruct, RootCertStore,
    SignatureScheme,
};

mod accepts;
mod cert;
#[rustfmt::skip]
mod ct_logs;
mod der;
mod ocsp;
mod revocation;
mod starttls;
mod target;
mod transparency;

pub use accepts::{
    accepts, accepts_addr, handshake_sct_list, handshake_scts, Accepts, Grade, Group, Groups,
    Protocol, Strength, Suite, VersionAnswer, GROUPS,
};
pub use cert::{CertInfo, Sct};
pub use ocsp::{Ocsp, OcspStatus};
pub use revocation::{revocation, stapled_signed, Revocation, RevocationSource, RevocationStatus};
pub use starttls::StartTls;
pub use target::{Mode, Target, SCHEMES};
pub use transparency::{transparency, CheckedSct, SctSource, SctStatus, Transparency};

/// Days before expiry that count as soon (Let's Encrypt renews at 30).
pub const EXPIRES_SOON_DAYS: i64 = 14;

/// Ports that speak TLS from the first byte (no STARTTLS; those are
/// [`StartTls::for_port`]).
pub const TLS_PORTS: &[u16] = &[443, 465, 563, 636, 853, 990, 993, 995, 3269, 5061, 8443];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IpVersion {
    #[default]
    Any,
    V4,
    V6,
}

#[derive(Debug, Clone)]
pub struct Options {
    /// For the connection, the handshake and the HTTP answer each.
    pub timeout: Duration,
    /// The name to send (SNI) and to check the certificate against, if not
    /// the host's.
    pub sni: Option<String>,
    /// After the handshake, `GET path` over HTTP/1.1: the first byte's time,
    /// the status and the server.
    pub http: Option<String>,
    pub ip: IpVersion,
    /// Upgrade a plain connection first (mail, LDAP, FTP, PostgreSQL);
    /// `None`: TLS from the first byte. No HTTP request follows it.
    pub starttls: Option<StartTls>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(5),
            sni: None,
            http: None,
            ip: IpVersion::Any,
            starttls: None,
        }
    }
}

/// What one trust store says about the chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trusted {
    Yes,
    No(Problem),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// No path to a root in this store: self-signed, a private CA, a
    /// captive portal's or an interceptor's certificate.
    UnknownIssuer,
    Expired,
    NotYetValid,
    /// Not issued for the name asked for.
    WrongName,
    BadSignature,
    /// Not a certificate for TLS servers.
    WrongPurpose,
    Other(String),
}

impl Trusted {
    /// "yes", or the problem's id.
    pub fn id(&self) -> &'static str {
        match self {
            Trusted::Yes => "yes",
            Trusted::No(p) => p.id(),
        }
    }
}

impl Problem {
    /// unknown_issuer, expired, not_yet_valid, wrong_name, bad_signature,
    /// wrong_purpose, other: `hoplens-tls/1`'s trust values.
    pub fn id(&self) -> &'static str {
        match self {
            Problem::UnknownIssuer => "unknown_issuer",
            Problem::Expired => "expired",
            Problem::NotYetValid => "not_yet_valid",
            Problem::WrongName => "wrong_name",
            Problem::BadSignature => "bad_signature",
            Problem::WrongPurpose => "wrong_purpose",
            Problem::Other(_) => "other",
        }
    }

    pub fn text(&self) -> String {
        match self {
            Problem::UnknownIssuer => "unknown issuer".into(),
            Problem::Expired => "expired".into(),
            Problem::NotYetValid => "not valid yet".into(),
            Problem::WrongName => "issued for another name".into(),
            Problem::BadSignature => "bad signature".into(),
            Problem::WrongPurpose => "not a TLS server certificate".into(),
            Problem::Other(s) => s.clone(),
        }
    }

    fn of(e: &rustls::Error) -> Problem {
        use CertificateError as C;
        match e {
            rustls::Error::InvalidCertificate(c) => match c {
                C::UnknownIssuer => Problem::UnknownIssuer,
                C::Expired | C::ExpiredContext { .. } => Problem::Expired,
                C::NotValidYet | C::NotValidYetContext { .. } => Problem::NotYetValid,
                C::NotValidForName | C::NotValidForNameContext { .. } => Problem::WrongName,
                C::BadSignature
                | C::UnsupportedSignatureAlgorithmContext { .. }
                | C::UnsupportedSignatureAlgorithmForPublicKeyContext { .. } => {
                    Problem::BadSignature
                }
                C::InvalidPurpose | C::InvalidPurposeContext { .. } => Problem::WrongPurpose,
                other => Problem::Other(format!("{other:?}")),
            },
            other => Problem::Other(other.to_string()),
        }
    }
}

/// The outcome, for a person: the first thing worth knowing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Valid for the public web and this system.
    Ok,
    /// Valid, but it expires within [`EXPIRES_SOON_DAYS`].
    ExpiresSoon {
        days: i64,
    },
    /// Issued by a known interceptor (antivirus, TLS-inspecting proxy).
    Intercepted {
        by: String,
    },
    /// Valid for this system only: a company CA, or interception.
    SystemOnly {
        issuer: String,
    },
    /// Valid nowhere: self-signed, a private CA not installed here, a
    /// captive portal.
    Untrusted {
        issuer: String,
    },
    Expired,
    NotYetValid,
    WrongName,
    /// Another certificate problem.
    Invalid(Problem),
    /// The handshake did not complete: reset, closed, an alert, a timeout.
    HandshakeFailed(String),
    /// The server's own stapled OCSP answer says its certificate is
    /// revoked (at this Unix time).
    Revoked(Option<i64>),
    /// STARTTLS: the server answered in plain text but offers or allows no
    /// TLS.
    StartTlsRefused(String),
    /// STARTTLS was masked on the way: a firewall's SMTP inspection (Cisco
    /// ASA and FTD's `inspect esmtp`) overwrites it with X's.
    StartTlsStripped(String),
    /// The plain-text exchange before TLS broke off, or the server speaks
    /// another protocol.
    StartTlsFailed(String),
}

impl Verdict {
    /// Nothing to look at.
    pub fn is_ok(&self) -> bool {
        matches!(self, Verdict::Ok)
    }

    /// The handshake was answered in plain text: no TLS on that port (a
    /// web server without it, a service that upgrades with STARTTLS).
    pub fn is_plain_text(&self) -> bool {
        matches!(self, Verdict::HandshakeFailed(e) if e == PLAIN_TEXT)
    }

    pub fn id(&self) -> &'static str {
        match self {
            Verdict::Ok => "ok",
            Verdict::ExpiresSoon { .. } => "expires_soon",
            Verdict::Intercepted { .. } => "intercepted",
            Verdict::SystemOnly { .. } => "system_only",
            Verdict::Untrusted { .. } => "untrusted",
            Verdict::Expired => "expired",
            Verdict::NotYetValid => "not_yet_valid",
            Verdict::WrongName => "wrong_name",
            Verdict::Invalid(_) => "invalid",
            Verdict::HandshakeFailed(_) => "handshake_failed",
            Verdict::Revoked(_) => "revoked",
            Verdict::StartTlsRefused(_) => "starttls_refused",
            Verdict::StartTlsStripped(_) => "starttls_stripped",
            Verdict::StartTlsFailed(_) => "starttls_failed",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Timings {
    /// Name lookup (none for an IP address).
    pub dns: Option<Duration>,
    pub tcp: Duration,
    /// The handshake, from the first byte sent to the last received.
    pub tls: Option<Duration>,
    /// From the HTTP request to the answer's first byte.
    pub first_byte: Option<Duration>,
    /// The plain-text exchange, from the connection to the server's go
    /// ahead (or its refusal).
    pub starttls: Option<Duration>,
}

/// The plain-text phase of a STARTTLS connection.
#[derive(Debug, Clone)]
pub struct StartTlsInfo {
    pub protocol: StartTls,
    /// The server's greeting, without its code: "mx.example.com ESMTP
    /// Postfix". Who answered in plain text, which may be a filter.
    pub banner: Option<String>,
}

#[derive(Debug, Clone)]
pub struct HttpAnswer {
    pub status: u16,
    pub server: Option<String>,
    pub location: Option<String>,
    /// The `Date` header as sent: the server's clock.
    pub date: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Report {
    pub host: String,
    /// The name sent and checked.
    pub sni: String,
    pub addr: SocketAddr,
    pub timings: Timings,
    /// "TLS 1.3".
    pub version: Option<String>,
    /// "TLS13_AES_256_GCM_SHA384".
    pub cipher: Option<String>,
    /// "X25519".
    pub key_exchange: Option<String>,
    pub alpn: Option<String>,
    /// As the server sent it, its own certificate first.
    pub chain: Vec<CertInfo>,
    /// Mozilla's roots.
    pub public: Option<Trusted>,
    /// This system's store; `None` where it cannot be read (phones) or is
    /// empty.
    pub system: Option<Trusted>,
    pub http: Option<HttpAnswer>,
    pub starttls: Option<StartTlsInfo>,
    /// The OCSP answer the server stapled to the handshake, if any.
    pub ocsp: Option<Ocsp>,
    pub verdict: Verdict,
}

impl Report {
    /// The CA at the top of the chain: the issuer of its last certificate
    /// (the root itself is usually not sent).
    pub fn root_issuer(&self) -> Option<&str> {
        self.chain.last().map(|c| c.issuer.as_str())
    }

    /// Whole days until the server's certificate expires (negative: since).
    pub fn days_left(&self) -> Option<i64> {
        self.chain
            .first()
            .map(|c| (c.not_after - now_secs()).div_euclid(86_400))
    }

    /// The verdict in a sentence.
    pub fn summary(&self) -> String {
        let leaf = self.chain.first();
        let until = leaf.map(|c| date(c.not_after)).unwrap_or_default();
        match &self.verdict {
            Verdict::Ok => format!(
                "a valid certificate for {}, from {} (publicly trusted)",
                self.sni,
                self.root_issuer().unwrap_or("?")
            ),
            Verdict::ExpiresSoon { days } => {
                format!("valid, but it expires in {days} day{} ({until})", if *days == 1 { "" } else { "s" })
            }
            Verdict::Intercepted { by } => format!(
                "intercepted: the certificate comes from {by} ({}), not from the site: HTTPS scanning by an antivirus or a TLS-inspecting proxy",
                self.root_issuer().unwrap_or("?")
            ),
            Verdict::SystemOnly { issuer } => format!(
                "valid for this system only: issued by {issuer}, a CA installed on this device: a company CA, or HTTPS interception (antivirus, corporate proxy, TLS-inspecting firewall)"
            ),
            Verdict::Untrusted { issuer } => {
                let nobody = if self.system.is_some() {
                    "neither the public web nor this system trusts"
                } else {
                    "the public web does not trust"
                };
                format!("not trusted: issued by {issuer}, which {nobody} (self-signed, a private CA or a captive portal)")
            }
            Verdict::Expired => format!("the certificate expired on {until} (or this device's clock is wrong)"),
            Verdict::NotYetValid => format!(
                "the certificate is valid only from {}: this device's clock is behind",
                leaf.map(|c| date(c.not_before)).unwrap_or_default()
            ),
            Verdict::WrongName => format!(
                "the certificate is for {}, not {}",
                leaf.map(|c| if c.names.is_empty() { c.subject.clone() } else { c.names.join(", ") })
                    .unwrap_or_default(),
                self.sni
            ),
            Verdict::Invalid(p) => format!("the certificate is invalid: {}", p.text()),
            Verdict::HandshakeFailed(e) if e == PLAIN_TEXT => format!(
                "the TLS handshake failed: {e} (no TLS on this port, or it starts in plain text and upgrades with STARTTLS)"
            ),
            Verdict::HandshakeFailed(e) => format!(
                "the TLS handshake failed: {e} (a filter or DPI cutting it, or no TLS on this port)"
            ),
            Verdict::StartTlsRefused(why) => format!(
                "{} without TLS: {why}",
                self.starttls.as_ref().map_or("the service", |s| s.protocol.name())
            ),
            Verdict::StartTlsStripped(why) => format!(
                "STARTTLS is stripped on the way: {why}: a firewall inspecting SMTP (Cisco ASA or FTD's inspect esmtp) hides it, and mail goes unencrypted"
            ),
            Verdict::StartTlsFailed(why) => format!("STARTTLS failed: {why}"),
            Verdict::Revoked(at) => format!(
                "revoked: the OCSP answer the server staples says its certificate was revoked{}",
                at.map(|t| format!(" on {}", date(t))).unwrap_or_default()
            ),
        }
    }
}

/// The trust stores a chain is checked against.
#[derive(Clone)]
pub struct Trust {
    pub public: Arc<RootCertStore>,
    pub system: Option<Arc<RootCertStore>>,
    /// This device's own verifier, in place of [Trust::system]: on a phone,
    /// where an app cannot read the trust store, the platform's (iOS
    /// `SecTrust`, Android's `X509TrustManager`, through
    /// `rustls-platform-verifier`, which the app passes in — this crate does
    /// not depend on it). It also knows the CAs a profile or the user
    /// installed. Its answer is reported as `system`.
    pub device: Option<Arc<dyn ServerCertVerifier>>,
}

impl std::fmt::Debug for Trust {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Trust")
            .field("public", &self.public.len())
            .field("system", &self.system.as_ref().map(|s| s.len()))
            .field("device", &self.device.is_some())
            .finish()
    }
}

impl Trust {
    /// Mozilla's roots, and this system's store (read once per process).
    pub fn load() -> Trust {
        static TRUST: OnceLock<Trust> = OnceLock::new();
        TRUST
            .get_or_init(|| Trust {
                public: Arc::new(RootCertStore {
                    roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
                }),
                system: system_roots().map(Arc::new),
                device: None,
            })
            .clone()
    }

    /// [Trust::load] with this device's own verifier for the `system`
    /// answer (see [Trust::device]).
    pub fn with_device(device: Arc<dyn ServerCertVerifier>) -> Trust {
        Trust {
            device: Some(device),
            ..Trust::load()
        }
    }
}

#[cfg(feature = "system-trust")]
fn system_roots() -> Option<RootCertStore> {
    let found = rustls_native_certs::load_native_certs();
    let mut store = RootCertStore::empty();
    let (added, _) = store.add_parsable_certificates(found.certs);
    (added > 0).then_some(store)
}

/// Built without `system-trust` (the app: phones do not let it read theirs).
#[cfg(not(feature = "system-trust"))]
fn system_roots() -> Option<RootCertStore> {
    None
}

/// Ports where TLS carries HTTP, so the check asks for `/` too.
pub fn is_https_port(port: u16) -> bool {
    matches!(port, 443 | 4443 | 5001 | 6443 | 8443 | 9443)
}

/// `GET path` over plain HTTP/1.1 to `addr`, with `host` in the `Host`
/// header: the status, `Server` and `Location`. What an open web port says
/// about itself; the body is not read.
pub fn http_get(
    addr: SocketAddr,
    host: &str,
    path: &str,
    timeout: Duration,
) -> io::Result<HttpAnswer> {
    let mut sock = TcpStream::connect_timeout(&addr, timeout)?;
    sock.set_read_timeout(Some(timeout))?;
    sock.set_write_timeout(Some(timeout))?;
    let _ = sock.set_nodelay(true);
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: {}\r\nUser-Agent: hoplens/{}\r\nAccept: */*\r\nConnection: close\r\n\r\n",
        host_header(host, addr.port(), 80),
        env!("CARGO_PKG_VERSION")
    );
    sock.write_all(request.as_bytes())?;
    let (_, answer) = read_head(&mut sock, Instant::now())?;
    answer.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "not an HTTP answer"))
}

/// The `Host` header: brackets around an IPv6 address, the port unless it
/// is the scheme's own.
fn host_header(host: &str, port: u16, default: u16) -> String {
    let host = if host.contains(':') {
        format!("[{host}]")
    } else {
        host.to_owned()
    };
    if port == default {
        host
    } else {
        format!("{host}:{port}")
    }
}

/// Resolves `host` with the system resolver, connects to `port` (trying up
/// to three addresses) and runs [`check_addr`] with [`Trust::load`].
pub fn check(host: &str, port: u16, opts: &Options) -> io::Result<Report> {
    check_trusting(host, port, opts, &Trust::load())
}

/// [check] against the given trust (a phone's own verifier: see
/// [Trust::device]).
pub fn check_trusting(host: &str, port: u16, opts: &Options, trust: &Trust) -> io::Result<Report> {
    let bare = host.trim().trim_start_matches('[').trim_end_matches(']');
    let (addrs, dns) = match bare.parse::<IpAddr>() {
        Ok(ip) => (vec![SocketAddr::new(ip, port)], None),
        Err(_) => {
            let started = Instant::now();
            let all: Vec<SocketAddr> = (bare, port).to_socket_addrs()?.collect();
            (all, Some(started.elapsed()))
        }
    };
    let addrs: Vec<SocketAddr> = addrs
        .into_iter()
        .filter(|a| match opts.ip {
            IpVersion::Any => true,
            IpVersion::V4 => a.is_ipv4(),
            IpVersion::V6 => a.is_ipv6(),
        })
        .collect();
    if addrs.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{bare} has no address of that IP version"),
        ));
    }
    let mut last = None;
    for addr in addrs.iter().take(3) {
        match check_addr(*addr, bare, opts, trust) {
            Ok(mut r) => {
                r.timings.dns = dns;
                return Ok(r);
            }
            Err(e) => last = Some(e),
        }
    }
    Err(last.expect("at least one address was tried"))
}

/// One connection to `addr`, for `host` (the SNI unless `opts.sni` says
/// otherwise). Fails only when TCP does not connect; a handshake that breaks
/// off is a [`Verdict::HandshakeFailed`].
pub fn check_addr(
    addr: SocketAddr,
    host: &str,
    opts: &Options,
    trust: &Trust,
) -> io::Result<Report> {
    check_addr_chain(addr, host, opts, trust).map(|c| c.report)
}

/// [check_addr_chain]'s answer: the report and what it was made from.
#[derive(Debug, Clone)]
pub struct Checked {
    pub report: Report,
    /// The certificates as the server sent them, its own first: for
    /// [revocation] and [transparency].
    pub chain: Vec<CertificateDer<'static>>,
    /// The OCSP answer the server stapled, as sent: for [stapled_signed].
    pub stapled_ocsp: Option<Vec<u8>>,
}

/// [check_addr], with the certificates and the stapled OCSP answer as the
/// server sent them.
pub fn check_addr_chain(
    addr: SocketAddr,
    host: &str,
    opts: &Options,
    trust: &Trust,
) -> io::Result<Checked> {
    let sni = opts.sni.clone().unwrap_or_else(|| host.to_owned());
    let name = ServerName::try_from(sni.clone()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("not a host name: {sni}"),
        )
    })?;

    let started = Instant::now();
    let mut sock = TcpStream::connect_timeout(&addr, opts.timeout)?;
    let tcp = started.elapsed();
    sock.set_read_timeout(Some(opts.timeout))?;
    sock.set_write_timeout(Some(opts.timeout))?;
    let _ = sock.set_nodelay(true);

    let mut report = Report {
        host: host.to_owned(),
        sni: sni.clone(),
        addr,
        timings: Timings {
            tcp,
            ..Timings::default()
        },
        version: None,
        cipher: None,
        key_exchange: None,
        alpn: None,
        chain: Vec::new(),
        public: None,
        system: None,
        http: None,
        starttls: None,
        ocsp: None,
        verdict: Verdict::HandshakeFailed(String::new()),
    };

    if let Some(protocol) = opts.starttls {
        let client = starttls::client_literal(&sock);
        let plain = Instant::now();
        let peers = starttls::Peers {
            client: &client,
            server: &sni,
            port: addr.port(),
        };
        let exchange = starttls::upgrade(protocol, &mut sock, &peers);
        report.timings.starttls = Some(plain.elapsed());
        report.starttls = Some(StartTlsInfo {
            protocol,
            banner: exchange.banner,
        });
        if let Some(refusal) = exchange.refusal {
            report.verdict = match refusal {
                starttls::Refusal::Refused(s) => Verdict::StartTlsRefused(s),
                starttls::Refusal::Stripped(s) => Verdict::StartTlsStripped(s),
                starttls::Refusal::Failed(s) => Verdict::StartTlsFailed(s),
            };
            return Ok(Checked {
                report,
                chain: Vec::new(),
                stapled_ocsp: None,
            });
        }
    }

    let crypto = Arc::new(crypto_provider());
    let recorder = Arc::new(Recorder::new(Arc::clone(&crypto), trust));
    let mut config = ClientConfig::builder_with_provider(Arc::clone(&crypto))
        .with_safe_default_protocol_versions()
        .map_err(io::Error::other)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::clone(&recorder) as Arc<dyn ServerCertVerifier>)
        .with_no_client_auth();
    let http = opts.http.as_ref().filter(|_| opts.starttls.is_none());
    if http.is_some() {
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
    }
    let mut conn = ClientConnection::new(Arc::new(config), name).map_err(io::Error::other)?;

    let handshake = Instant::now();
    while conn.is_handshaking() {
        if let Err(e) = conn.complete_io(&mut sock) {
            report.verdict = Verdict::HandshakeFailed(handshake_error(&e));
            return Ok(Checked {
                report,
                chain: Vec::new(),
                stapled_ocsp: None,
            });
        }
    }
    report.timings.tls = Some(handshake.elapsed());
    report.version = conn
        .protocol_version()
        .map(|v| version_name(&format!("{v:?}")));
    report.cipher = conn
        .negotiated_cipher_suite()
        .map(|s| format!("{:?}", s.suite()));
    report.key_exchange = conn
        .negotiated_key_exchange_group()
        .map(|g| format!("{:?}", g.name()));
    report.alpn = conn
        .alpn_protocol()
        .map(|p| String::from_utf8_lossy(p).into_owned());
    let certs: Vec<CertificateDer<'static>> = conn
        .peer_certificates()
        .unwrap_or_default()
        .iter()
        .map(|c| c.clone().into_owned())
        .collect();
    report.chain = certs.iter().filter_map(CertInfo::parse).collect();
    let seen = recorder
        .seen
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .clone();
    if let Some((public, system)) = seen {
        report.public = Some(public);
        report.system = system;
    }
    let stapled = std::mem::take(&mut *recorder.ocsp.lock().unwrap_or_else(|p| p.into_inner()));
    report.ocsp = (!stapled.is_empty()).then(|| ocsp::parse(&stapled));
    let stapled_ocsp = (!stapled.is_empty()).then_some(stapled);
    report.verdict = verdict(&report);

    if let Some(path) = http {
        let mut tls = rustls::Stream::new(&mut conn, &mut sock);
        let request = format!(
            "GET {path} HTTP/1.1\r\nHost: {}\r\nUser-Agent: hoplens/{}\r\nAccept: */*\r\nConnection: close\r\n\r\n",
            host_header(&sni, addr.port(), 443),
            env!("CARGO_PKG_VERSION")
        );
        let sent = Instant::now();
        if tls.write_all(request.as_bytes()).is_ok() {
            if let Ok((first, answer)) = read_head(&mut tls, sent) {
                report.timings.first_byte = Some(first);
                report.http = answer;
            }
        }
    }
    Ok(Checked {
        report,
        chain: certs,
        stapled_ocsp,
    })
}

/// ring, like the rest of the tree. rustls marks its ring provider
/// deprecated because ring has no post-quantum key exchange: the server then
/// agrees X25519 or a NIST curve with us, which is all a check needs, but
/// `key_exchange` is what it agreed with hoplens, not necessarily with a
/// browser.
#[allow(deprecated)]
pub fn crypto_provider() -> CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// The verdict from the trust stores' answers, the dates and a stapled
/// OCSP answer.
fn verdict(r: &Report) -> Verdict {
    let trusted = trust_verdict(r);
    match (&trusted, r.ocsp.as_ref().map(|o| &o.status)) {
        (
            Verdict::Ok | Verdict::ExpiresSoon { .. } | Verdict::SystemOnly { .. },
            Some(OcspStatus::Revoked(at)),
        ) => Verdict::Revoked(*at),
        _ => trusted,
    }
}

fn trust_verdict(r: &Report) -> Verdict {
    let issuer = r.root_issuer().unwrap_or("?").to_owned();
    let interceptor = r.chain.iter().find_map(|c| interceptor(&c.issuer));
    match (&r.public, &r.system) {
        (Some(Trusted::Yes), _) => match r.days_left() {
            Some(d) if d <= EXPIRES_SOON_DAYS => Verdict::ExpiresSoon { days: d },
            _ => Verdict::Ok,
        },
        (Some(Trusted::No(Problem::UnknownIssuer)), system) => match (interceptor, system) {
            (Some(by), _) => Verdict::Intercepted { by: by.to_owned() },
            (None, Some(Trusted::Yes)) => Verdict::SystemOnly { issuer },
            (None, _) => Verdict::Untrusted { issuer },
        },
        (Some(Trusted::No(Problem::Expired)), _) => Verdict::Expired,
        (Some(Trusted::No(Problem::NotYetValid)), _) => Verdict::NotYetValid,
        (Some(Trusted::No(Problem::WrongName)), _) => Verdict::WrongName,
        (Some(Trusted::No(p)), _) => Verdict::Invalid(p.clone()),
        (None, _) => Verdict::Invalid(Problem::Other("no certificate".into())),
    }
}

/// Makers of products that issue their own certificate for every site:
/// antivirus HTTPS scanning, TLS-inspecting proxies and firewalls,
/// debugging proxies. Matched in the issuer's name.
const INTERCEPTORS: &[&str] = &[
    "Kaspersky",
    "ESET",
    "Avast",
    "AVG ",
    "Bitdefender",
    "Norton",
    "McAfee",
    "Sophos",
    "Avira",
    "Dr.Web",
    "Trend Micro",
    "Fortinet",
    "FortiGate",
    "Zscaler",
    "Netskope",
    "Palo Alto",
    "Cisco Umbrella",
    "Check Point",
    "Forcepoint",
    "Blue Coat",
    "Barracuda",
    "WatchGuard",
    "Untangle",
    "Cloudflare for Teams",
    "Menlo Security",
    "Qaznet",
    "mitmproxy",
    "Charles Proxy",
    "Fiddler",
    "PortSwigger",
];

fn interceptor(issuer: &str) -> Option<&'static str> {
    let lower = issuer.to_lowercase();
    INTERCEPTORS
        .iter()
        .copied()
        .find(|m| lower.contains(&m.to_lowercase()))
}

fn version_name(debug: &str) -> String {
    match debug {
        "TLSv1_3" => "TLS 1.3".into(),
        "TLSv1_2" => "TLS 1.2".into(),
        other => other.replace('_', "."),
    }
}

/// A handshake answered with bytes that are no TLS record.
const PLAIN_TEXT: &str = "the server answers in plain text, not TLS";

fn handshake_error(e: &io::Error) -> String {
    if let Some(r) = e.get_ref().and_then(|i| i.downcast_ref::<rustls::Error>()) {
        return match r {
            rustls::Error::AlertReceived(a) => format!("the server sent the alert {a:?}"),
            // Bytes that are no TLS record: a greeting, an HTTP answer.
            rustls::Error::InvalidMessage(rustls::InvalidMessage::InvalidContentType) => {
                PLAIN_TEXT.into()
            }
            other => other.to_string(),
        };
    }
    match e.kind() {
        io::ErrorKind::ConnectionReset => "the connection was reset during the handshake".into(),
        io::ErrorKind::UnexpectedEof => "the connection was closed during the handshake".into(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => "no answer to the handshake".into(),
        _ => e.to_string(),
    }
}

/// The status line and headers of an HTTP/1.1 answer, and when its first
/// byte came.
fn read_head(r: &mut impl Read, sent: Instant) -> io::Result<(Duration, Option<HttpAnswer>)> {
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let mut first = None;
    while buf.len() < 16 * 1024 {
        let n = match r.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if buf.is_empty() => return Err(e),
            Err(_) => break,
        };
        first.get_or_insert_with(|| sent.elapsed());
        buf.extend_from_slice(&chunk[..n]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    let first = first.ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "no answer"))?;
    Ok((first, parse_head(&String::from_utf8_lossy(&buf))))
}

fn parse_head(text: &str) -> Option<HttpAnswer> {
    let mut lines = text.split("\r\n");
    let status = lines
        .next()?
        .strip_prefix("HTTP/")?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()?;
    let mut answer = HttpAnswer {
        status,
        server: None,
        location: None,
        date: None,
    };
    for line in lines.take_while(|l| !l.is_empty()) {
        if let Some((k, v)) = line.split_once(':') {
            match k.trim().to_ascii_lowercase().as_str() {
                "server" => answer.server = Some(v.trim().to_owned()),
                "location" => answer.location = Some(v.trim().to_owned()),
                "date" => answer.date = Some(v.trim().to_owned()),
                _ => {}
            }
        }
    }
    Some(answer)
}

/// Records what each trust store says about the server's chain, and accepts
/// it, so that the handshake completes and the rest can be reported.
#[derive(Debug)]
struct Recorder {
    crypto: Arc<CryptoProvider>,
    public: Option<Arc<WebPkiServerVerifier>>,
    /// This system's store, or the device's own verifier.
    system: Option<Arc<dyn ServerCertVerifier>>,
    seen: Mutex<Option<(Trusted, Option<Trusted>)>>,
    /// The stapled OCSP response, empty when none came.
    ocsp: Mutex<Vec<u8>>,
}

impl Recorder {
    fn new(crypto: Arc<CryptoProvider>, trust: &Trust) -> Self {
        let verifier = |roots: &Arc<RootCertStore>| {
            WebPkiServerVerifier::builder_with_provider(Arc::clone(roots), Arc::clone(&crypto))
                .build()
                .ok()
        };
        let system: Option<Arc<dyn ServerCertVerifier>> = match &trust.device {
            Some(device) => Some(Arc::clone(device)),
            None => trust
                .system
                .as_ref()
                .and_then(verifier)
                .map(|v| v as Arc<dyn ServerCertVerifier>),
        };
        Self {
            public: verifier(&trust.public),
            system,
            crypto: Arc::clone(&crypto),
            seen: Mutex::new(None),
            ocsp: Mutex::new(Vec::new()),
        }
    }
}

impl ServerCertVerifier for Recorder {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let ask = |v: &dyn ServerCertVerifier| match v.verify_server_cert(
            end_entity,
            intermediates,
            server_name,
            ocsp_response,
            now,
        ) {
            Ok(_) => Trusted::Yes,
            Err(e) => Trusted::No(Problem::of(&e)),
        };
        let public = self
            .public
            .as_deref()
            .map_or(Trusted::No(Problem::UnknownIssuer), |v| ask(v));
        let system = self.system.as_deref().map(ask);
        *self.seen.lock().unwrap_or_else(|p| p.into_inner()) = Some((public, system));
        *self.ocsp.lock().unwrap_or_else(|p| p.into_inner()) = ocsp_response.to_vec();
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.crypto.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.crypto.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.crypto
            .signature_verification_algorithms
            .supported_schemes()
    }
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// A Unix time as YYYY-MM-DD (UTC).
pub fn date(unix: i64) -> String {
    // Howard Hinnant's civil_from_days.
    let z = unix.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests;
