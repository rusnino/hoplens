//! `hoplens tls`: what a TLS connection to a host meets: protocol, the
//! certificate chain, whether the public web and this system trust it (and
//! so whether something intercepts HTTPS), times, the first byte of a web
//! answer; on mail, LDAP, FTP, XMPP and database ports the STARTTLS
//! exchange first; on request the versions and ciphers the server accepts
//! and what the certificate's CA says of it. The checking is core/tls; see
//! docs/tls.md.

use std::io;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant};

use clap::Args;
use hoplens_tls::{
    Accepts, CertInfo, Checked, CheckedSct, Grade, IpVersion, Ocsp, OcspStatus, Options, Report,
    Revocation, RevocationStatus, SctSource, SctStatus, StartTls, Target, Transparency, Trust,
    Trusted, Verdict, VersionAnswer,
};
use serde::Serialize;

use crate::target::seconds;
use crate::text::ms;

#[derive(Args, Debug)]
pub struct TlsArgs {
    /// Host, host:port, [IPv6]:port, or a URL: https://, smtp(s)://,
    /// imap(s)://, pop3(s)://, ldap(s)://, ftp(s)://, postgres://, mysql://.
    /// Port 443 unless given or the scheme's.
    #[arg(value_hint = clap::ValueHint::Url)]
    pub target: String,
    /// The name to send (SNI) and check the certificate against, if not the
    /// host's.
    #[arg(long, value_hint = clap::ValueHint::Hostname)]
    pub sni: Option<String>,
    /// Handshake only, no HTTP request (one goes only to web ports — 443,
    /// 4443, 5001, 6443, 8443, 9443 — and https:// URLs anyway).
    #[arg(long = "no-http")]
    pub no_http: bool,
    /// Every certificate the server sent, with its dates, key and SHA-256,
    /// and each Certificate Transparency SCT with its log (one more
    /// connection, for those a TLS 1.2 handshake carries).
    #[arg(long)]
    pub chain: bool,
    /// Upgrade a plain connection first: smtp, imap, pop3, ldap, ftp,
    /// postgres, xmpp, mysql; none for TLS from the first byte. By default
    /// chosen by the port (25, 587, 2525 SMTP; 143 IMAP; 110 POP3; 389, 3268
    /// LDAP; 21 FTP; 5432 PostgreSQL; 5222, 5269 XMPP; 3306 MySQL) or a URL's
    /// scheme.
    #[arg(long, value_name = "PROTOCOL", value_parser = starttls_values())]
    pub starttls: Option<String>,
    /// IPv4 only.
    #[arg(short = '4', long, conflicts_with = "ipv6")]
    pub ipv4: bool,
    /// IPv6 only.
    #[arg(short = '6', long)]
    pub ipv6: bool,
    /// Seconds to wait for the connection, the handshake and the answer,
    /// each.
    #[arg(short = 'W', long, default_value_t = 5.0)]
    pub timeout: f64,
    /// Also ask which versions, SSL 3.0 to TLS 1.3, and which cipher suites
    /// the server accepts, and TLS 1.3's key exchange groups: hand-built
    /// hellos, 30 to 60 more connections.
    /// Weak ones (SSL 3.0, RC4, 3DES, export, no encryption) make the exit
    /// status 1.
    #[arg(long)]
    pub versions: bool,
    /// Also ask the certificate's CA whether it revoked it: its OCSP
    /// responder, else its revocation list (CRL), at the addresses the
    /// certificate names. The CA learns which certificate was asked about.
    #[arg(long)]
    pub revocation: bool,
}

/// `--starttls`'s values, for --help and the shells' completion (the
/// protocols' ids; a test keeps them in step).
const STARTTLS_VALUES: [&str; 10] = [
    "auto", "none", "smtp", "imap", "pop3", "ldap", "ftp", "postgres", "xmpp", "mysql",
];

fn starttls_values() -> clap::builder::PossibleValuesParser {
    clap::builder::PossibleValuesParser::new(STARTTLS_VALUES)
}

/// The protocol to upgrade with: the one asked for, or the port's.
fn starttls_for(asked: Option<&str>, port: u16) -> Option<StartTls> {
    match asked {
        None | Some("auto") => StartTls::for_port(port),
        Some(id) => StartTls::from_id(id),
    }
}

/// `host[:port]` or a URL, read as the app reads it ([`Target::parse`]).
fn parse(s: &str) -> anyhow::Result<Target> {
    Target::parse(s).map_err(anyhow::Error::msg)
}

pub fn run(args: &TlsArgs, json: bool) -> anyhow::Result<ExitCode> {
    let target = parse(&args.target)?;
    let opts = options(&target, args)?;
    let (host, port) = (&target.host, target.port);
    let checked = connect(host, port, &opts)
        .map_err(|e| anyhow::anyhow!("cannot connect to {host} port {port}: {e}"))?;
    let more = More::ask(&checked, host, &opts, args);
    let r = &checked.report;
    if let Some(Err(e)) = &more.accepts {
        eprintln!("hoplens: versions and ciphers not asked: {e}");
    }
    if json {
        crate::print_json(&to_json(r, &more))?;
    } else {
        print_text(r, &more, args.chain);
    }
    Ok(if verdict(r, &more).0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

/// As `hoplens_tls::check` connects (the system resolver, the IP version
/// asked, up to three addresses), keeping the certificates and the stapled
/// OCSP answer as sent, for [More].
fn connect(host: &str, port: u16, opts: &Options) -> io::Result<Checked> {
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
    let trust = Trust::load();
    let mut last = None;
    for addr in addrs.iter().take(3) {
        match hoplens_tls::check_addr_chain(*addr, bare, opts, &trust) {
            Ok(mut c) => {
                c.report.timings.dns = dns;
                return Ok(c);
            }
            Err(e) => last = Some(e),
        }
    }
    Err(last.expect("at least one address was tried"))
}

/// What is asked beyond the handshake: the SCTs' and the stapled OCSP
/// answer's signatures (offline), the SCTs of a TLS 1.2 handshake when the
/// certificate carries none or `--chain` lists them (one connection), and
/// on request the versions and ciphers (`--versions`) and the CA's answer
/// (`--revocation`).
struct More {
    /// The stapled OCSP answer signed by the CA (or its responder); None
    /// when none was stapled or it could not be checked.
    stapled_signed: Option<bool>,
    /// None without a certificate.
    transparency: Option<Transparency>,
    /// The server answered a TLS 1.2 hello, so its handshake SCTs were seen
    /// (TLS 1.3 sends them encrypted). False when not asked.
    handshake_seen: bool,
    revocation: Option<Revocation>,
    accepts: Option<Result<Accepts, String>>,
}

impl More {
    fn ask(c: &Checked, host: &str, opts: &Options, args: &TlsArgs) -> More {
        let r = &c.report;
        let addr = r.addr;
        let bare = host.trim().trim_start_matches('[').trim_end_matches(']');
        let has_chain = !c.chain.is_empty();
        let embedded = r.chain.first().is_some_and(|l| !l.scts.is_empty());
        // The versions take most of the time: the CA and the handshake's
        // SCTs are asked meanwhile.
        let (accepts, revocation, handshake) = thread::scope(|s| {
            let accepts = args.versions.then(|| {
                s.spawn(move || {
                    hoplens_tls::accepts_addr(addr, bare, opts).map_err(|e| e.to_string())
                })
            });
            let revocation = (args.revocation && has_chain)
                .then(|| s.spawn(|| hoplens_tls::revocation(&c.chain, opts.timeout)));
            let handshake = (has_chain && (args.chain || !embedded)).then(|| {
                s.spawn(move || {
                    hoplens_tls::handshake_sct_list(addr, bare, opts)
                        .ok()
                        .flatten()
                })
            });
            (
                accepts.map(|h| h.join().unwrap_or_else(|_| Err("the check stopped".into()))),
                revocation.and_then(|h| h.join().ok()),
                handshake.and_then(|h| h.join().ok()).flatten(),
            )
        });
        More {
            stapled_signed: c
                .stapled_ocsp
                .as_deref()
                .and_then(|o| hoplens_tls::stapled_signed(o, &c.chain)),
            transparency: has_chain
                .then(|| hoplens_tls::transparency(&c.chain, handshake.as_deref())),
            handshake_seen: handshake.is_some(),
            revocation,
            accepts,
        }
    }

    /// The CA's answer when it says revoked, with a signature that checks,
    /// and the handshake did not already find it (a stapled answer).
    fn revoked_by_ca(&self, r: &Report) -> Option<&Revocation> {
        self.revocation.as_ref().filter(|c| {
            matches!(c.status, RevocationStatus::Revoked(_))
                && c.signed
                && !matches!(r.verdict, Verdict::Revoked(_))
        })
    }
}

/// Whether all is well, and the verdict in a sentence: the certificate's,
/// unless its CA revoked it; weak versions or ciphers added.
fn verdict(r: &Report, more: &More) -> (bool, String) {
    let (mut ok, mut text) = (r.verdict.is_ok(), r.summary());
    if let Some(c) = more.revoked_by_ca(r) {
        ok = false;
        text = format!("the certificate is {}", c.summary());
    }
    if let Some(Ok(a)) = &more.accepts {
        if matches!(a.grade(), Grade::Weak | Grade::Nothing) {
            ok = false;
            text.push_str(&format!("; the server {}", a.summary()));
        }
    }
    (ok, text)
}

/// What the app does with the same target (core's [`Target::options`]),
/// then the command line's choices on top.
fn options(target: &Target, args: &TlsArgs) -> anyhow::Result<Options> {
    let ip = match (args.ipv4, args.ipv6) {
        (true, _) => IpVersion::V4,
        (_, true) => IpVersion::V6,
        _ => IpVersion::Any,
    };
    let mut opts = target.options(seconds(args.timeout, 0.1, "the timeout")?, ip);
    if let Some(a) = args.starttls.as_deref().filter(|a| *a != "auto") {
        if target.mode.is_some() {
            anyhow::bail!(
                "{}: the URL's scheme says how to connect already; drop --starttls {a}",
                args.target
            );
        }
        opts.starttls = starttls_for(Some(a), target.port);
        if opts.starttls.is_some() {
            opts.http = None;
        }
    }
    if args.no_http {
        opts.http = None;
    }
    opts.sni.clone_from(&args.sni);
    Ok(opts)
}

fn time(d: Option<Duration>) -> Option<String> {
    d.map(|d| format!("{:.0} ms", ms(d)))
}

fn trust_text(t: Option<&Trusted>) -> String {
    match t {
        Some(Trusted::Yes) => "yes".into(),
        Some(Trusted::No(p)) => format!("no, {}", p.text()),
        None => "not readable here".into(),
    }
}

fn print_text(r: &Report, more: &More, chain: bool) {
    println!("TLS to {}:{} ({})", r.host, r.addr.port(), r.addr.ip());
    if r.sni != r.host {
        println!("  {:<12} {}", "SNI", r.sni);
    }
    let times: Vec<String> = [
        ("DNS", time(r.timings.dns)),
        ("TCP", time(Some(r.timings.tcp))),
        ("STARTTLS", time(r.timings.starttls)),
        ("TLS", time(r.timings.tls)),
        ("first byte", time(r.timings.first_byte)),
    ]
    .into_iter()
    .filter_map(|(k, v)| v.map(|v| format!("{k} {v}")))
    .collect();
    println!("  {:<12} {}", "Times", times.join(" · "));
    if let Some(s) = &r.starttls {
        let mut line = s.protocol.name().to_owned();
        if let Some(b) = &s.banner {
            line.push_str(&format!(" · {b}"));
        }
        println!("  {:<12} {line}", "STARTTLS");
    }
    if let Some(v) = &r.version {
        let mut parts = vec![v.clone()];
        parts.extend(r.cipher.clone());
        parts.extend(r.key_exchange.clone());
        parts.extend(r.alpn.as_ref().map(|a| format!("ALPN {a}")));
        println!("  {:<12} {}", "Connection", parts.join(" · "));
    }
    if let Some(h) = &r.http {
        let mut line = h.status.to_string();
        if let Some(s) = &h.server {
            line.push_str(&format!(" · server {s}"));
        }
        if let Some(l) = &h.location {
            line.push_str(&format!(" · → {l}"));
        }
        println!("  {:<12} {line}", "HTTP");
    }
    if let Some(leaf) = r.chain.first() {
        println!("  {:<12} {}", "Certificate", names_line(leaf, &r.sni));
        let left = r
            .days_left()
            .map(|d| match d {
                d if d < 0 => format!("expired {} days ago", -d),
                1 => "1 day left".into(),
                d => format!("{d} days left"),
            })
            .unwrap_or_default();
        println!(
            "  {:<12} valid {} → {}, {left} · {}",
            "",
            hoplens_tls::date(leaf.not_before),
            hoplens_tls::date(leaf.not_after),
            leaf.key
        );
        println!("  {:<12} issued by {}", "", leaf.issuer);
        for c in r.chain.iter().skip(1) {
            if c.issuer != c.subject {
                println!("  {:<12} ← {}", "", c.issuer);
            }
        }
    }
    if r.public.is_some() {
        println!(
            "  {:<12} public web (Mozilla roots): {} · this system: {}",
            "Trust",
            trust_text(r.public.as_ref()),
            trust_text(r.system.as_ref())
        );
    }
    if let Some(t) = &more.transparency {
        println!("  {:<12} {}", "Transparency", transparency_text(t, r));
        if chain {
            for s in &t.scts {
                println!("  {:<12}   {}", "", sct_line(s));
            }
        }
    }
    if let Some(o) = &r.ocsp {
        println!("  {:<12} {}", "OCSP", ocsp_text(o, more.stapled_signed));
    }
    if let Some(c) = &more.revocation {
        println!("  {:<12} {}", "Revocation", c.summary());
        if matches!(c.status, RevocationStatus::Unavailable(_)) {
            for t in &c.tried {
                println!("  {:<12}   tried {t}", "");
            }
        }
    }
    match &more.accepts {
        Some(Ok(a)) => print_accepts(a),
        Some(Err(e)) => println!("  {:<12} not asked: {e}", "Versions"),
        None => {}
    }
    if chain {
        println!("  Chain, as sent:");
        for (i, c) in r.chain.iter().enumerate() {
            println!("    {i}  {}", c.subject);
            println!("       issuer  {}", c.issuer);
            println!(
                "       valid   {} → {} · {}{}",
                hoplens_tls::date(c.not_before),
                hoplens_tls::date(c.not_after),
                c.key,
                if c.self_signed { " · self-signed" } else { "" }
            );
            println!("       SHA-256 {}", c.sha256);
        }
    }
    let (ok, text) = verdict(r, more);
    let label = if ok { "ok" } else { "attention" };
    println!("Verdict ({label}): {text}.");
}

/// The versions and suites the server accepts: the grade and why, then
/// each version, with the suites it takes.
fn print_accepts(a: &Accepts) {
    println!(
        "  {:<12} {}: {} ({} connections)",
        "Versions",
        a.grade().id(),
        a.summary(),
        a.hellos
    );
    for v in &a.versions {
        println!(
            "  {:<12}   {:<8} {}",
            "",
            v.protocol.name(),
            version_answer(v)
        );
        for s in &v.suites {
            match s.note() {
                Some(n) => println!("  {:<12}     {} — {n}", "", s.name),
                None => println!("  {:<12}     {}", "", s.name),
            }
        }
    }
    println!("  {:<12} {}", "Key exchange", a.groups.summary());
}

/// "yes, 3 suites, in the server's own order", "yes, deprecated, 1 suite",
/// "no: refused: protocol_version".
fn version_answer(v: &VersionAnswer) -> String {
    if !v.accepted() {
        return format!("no: {}", v.note.as_deref().unwrap_or("not accepted"));
    }
    let mut parts = vec!["yes".to_owned()];
    if v.protocol.outdated() {
        parts.push(if v.protocol == hoplens_tls::Protocol::Ssl3 {
            "broken".into()
        } else {
            "deprecated".into()
        });
    }
    let n = v.suites.len();
    parts.push(format!("{n} suite{}", if n == 1 { "" } else { "s" }));
    if v.server_order == Some(true) {
        parts.push("in the server's own order".into());
    }
    if let Some(note) = &v.note {
        parts.push(note.clone());
    }
    parts.join(", ")
}

/// The SCTs, their signatures checked against the browsers' list of logs.
/// A certificate no public CA issued needs none.
fn transparency_text(t: &Transparency, r: &Report) -> String {
    if t.scts.is_empty() && !matches!(r.public, Some(Trusted::Yes)) {
        return "no SCTs (browsers ask them only of certificates from public CAs)".into();
    }
    t.summary()
}

/// One SCT: "Google Argon2026h2 (Google), 2026-03-14 — signature checks",
/// "a log not in the browsers' list, 2026-03-14, in the handshake — not
/// checked".
fn sct_line(s: &CheckedSct) -> String {
    let log = match (s.log, s.operator) {
        (Some(l), Some(o)) => format!("{l} ({o})"),
        (Some(l), None) => l.to_owned(),
        _ => format!("a log not in the browsers' list ({})", s.log_id),
    };
    let status = match &s.status {
        SctStatus::Valid => "signature checks".to_owned(),
        SctStatus::Invalid => "signature does NOT check".to_owned(),
        SctStatus::UnknownLog => "not checked".to_owned(),
        SctStatus::Unchecked(why) => format!("not checked: {why}"),
    };
    let r#where = match s.source {
        SctSource::Handshake => ", in the handshake",
        SctSource::Certificate => "",
    };
    format!(
        "{log}, {}{where} — {status}",
        hoplens_tls::date(s.timestamp)
    )
}

/// A stapled OCSP answer for a person, and whether the CA signed it.
fn ocsp_text(o: &Ocsp, signed: Option<bool>) -> String {
    let dates = match (o.this_update, o.next_update) {
        (Some(t), Some(n)) => format!(
            " · as of {}, next by {}",
            hoplens_tls::date(t),
            hoplens_tls::date(n)
        ),
        (Some(t), None) => format!(" · as of {}", hoplens_tls::date(t)),
        _ => String::new(),
    };
    let signature = match signed {
        Some(true) => " · signed by its CA",
        Some(false) => " · its signature does NOT check",
        None => " (signature not checked)",
    };
    match &o.status {
        OcspStatus::Good => format!("stapled: good{dates}{signature}"),
        OcspStatus::Revoked(at) => format!(
            "stapled: REVOKED{}{dates}{signature}",
            at.map(|t| format!(" on {}", hoplens_tls::date(t)))
                .unwrap_or_default()
        ),
        OcspStatus::Unknown => {
            format!("stapled: the CA's responder does not know this certificate{dates}{signature}")
        }
        OcspStatus::Unreadable => "stapled, but not a readable OCSP answer".into(),
    }
}

/// The server's certificate's name, and others it covers: "example.com
/// (also www.example.com, +3)".
fn names_line(c: &CertInfo, sni: &str) -> String {
    let main = if c.covers(sni) && c.names.iter().any(|n| n.eq_ignore_ascii_case(sni)) {
        sni.to_owned()
    } else {
        c.subject.clone()
    };
    let others: Vec<&String> = c
        .names
        .iter()
        .filter(|n| !n.eq_ignore_ascii_case(&main))
        .collect();
    match others.len() {
        0 => main,
        1 | 2 => format!(
            "{main} (also {})",
            others
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
        n => format!("{main} (also {}, +{})", others[0], n - 1),
    }
}

#[derive(Serialize)]
struct JsonTimes {
    dns: Option<f64>,
    tcp: f64,
    tls: Option<f64>,
    first_byte: Option<f64>,
    starttls: Option<f64>,
}

#[derive(Serialize)]
struct JsonStartTls<'a> {
    /// smtp, imap, pop3, ldap, ftp, postgres, xmpp, mysql.
    protocol: &'static str,
    /// The server's greeting, without its code.
    banner: Option<&'a str>,
}

#[derive(Serialize)]
struct JsonHttp<'a> {
    status: u16,
    server: Option<&'a str>,
    location: Option<&'a str>,
    /// The `Date` header: the server's clock.
    date: Option<&'a str>,
}

#[derive(Serialize)]
struct JsonCert<'a> {
    subject: &'a str,
    issuer: &'a str,
    names: &'a [String],
    not_before: String,
    not_after: String,
    key: &'a str,
    self_signed: bool,
    sha256: &'a str,
    /// Embedded Certificate Transparency timestamps (checked in
    /// `transparency`).
    scts: Vec<JsonSct<'a>>,
}

#[derive(Serialize)]
struct JsonSct<'a> {
    log_id: &'a str,
    logged: String,
}

#[derive(Serialize)]
struct JsonOcsp {
    /// good, revoked, unknown, unreadable.
    status: &'static str,
    revoked: Option<String>,
    produced: Option<String>,
    this_update: Option<String>,
    next_update: Option<String>,
    /// Signed by the CA (or its responder); absent when not checked.
    #[serde(skip_serializing_if = "Option::is_none")]
    signed: Option<bool>,
}

/// The SCTs, checked: as the app writes them.
#[derive(Serialize)]
struct JsonTransparency<'a> {
    scts: Vec<JsonCheckedSct<'a>>,
    handshake_seen: bool,
    required: usize,
    policy_met: bool,
    text: String,
    /// When the browsers' list of logs hoplens carries was made.
    log_list: &'static str,
}

#[derive(Serialize)]
struct JsonCheckedSct<'a> {
    log_id: &'a str,
    log: Option<&'static str>,
    operator: Option<&'static str>,
    log_state: Option<&'static str>,
    logged: String,
    /// certificate, handshake.
    source: &'static str,
    /// valid, invalid, unknown_log, unchecked.
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'a str>,
}

/// What the certificate's CA says (`--revocation`).
#[derive(Serialize)]
struct JsonRevocation<'a> {
    /// ocsp, crl; null when nothing answered.
    source: Option<&'static str>,
    url: Option<&'a str>,
    /// good, revoked, unknown, unavailable.
    status: &'static str,
    revoked: Option<String>,
    this_update: Option<String>,
    next_update: Option<String>,
    signed: bool,
    /// Why unavailable.
    reason: Option<&'a str>,
    tried: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    delta: Option<&'a str>,
    text: String,
}

/// The versions and cipher suites the server accepts (`--versions`).
#[derive(Serialize)]
struct JsonAccepts<'a> {
    versions: Vec<JsonVersion>,
    /// ok, dated, weak, none.
    grade: &'static str,
    text: String,
    hellos: u32,
    /// TLS 1.3's key exchange groups (the app's `accepts.groups`).
    groups: JsonGroups<'a>,
}

#[derive(Serialize)]
struct JsonGroups<'a> {
    accepted: Vec<JsonGroup>,
    preferred: Option<&'static str>,
    note: Option<&'a str>,
    text: String,
}

#[derive(Serialize)]
struct JsonGroup {
    name: &'static str,
    /// "0x11ec".
    id: String,
    post_quantum: bool,
}

#[derive(Serialize)]
struct JsonVersion {
    /// ssl3, tls1.0, tls1.1, tls1.2, tls1.3.
    version: &'static str,
    accepted: bool,
    server_order: Option<bool>,
    note: Option<String>,
    suites: Vec<JsonSuite>,
}

#[derive(Serialize)]
struct JsonSuite {
    name: &'static str,
    /// "0x1301".
    id: String,
    /// strong, legacy, no_forward_secrecy, weak.
    strength: &'static str,
}

#[derive(Serialize)]
struct JsonTrust {
    /// "yes" or the problem: unknown_issuer, expired, not_yet_valid,
    /// wrong_name, bad_signature, wrong_purpose, other.
    public: Option<&'static str>,
    /// `null` where the system's store cannot be read.
    system: Option<&'static str>,
}

#[derive(Serialize)]
struct JsonVerdict {
    id: &'static str,
    text: String,
    /// intercepted: who; system_only / untrusted: the root issuer.
    by: Option<String>,
    days_left: Option<i64>,
}

#[derive(Serialize)]
struct Json<'a> {
    format: &'static str,
    host: &'a str,
    sni: &'a str,
    address: String,
    port: u16,
    timings_ms: JsonTimes,
    version: Option<&'a str>,
    cipher: Option<&'a str>,
    key_exchange: Option<&'a str>,
    alpn: Option<&'a str>,
    http: Option<JsonHttp<'a>>,
    /// `null` for TLS from the first byte.
    starttls: Option<JsonStartTls<'a>>,
    /// `null` when the server staples none.
    ocsp: Option<JsonOcsp>,
    chain: Vec<JsonCert<'a>>,
    trust: JsonTrust,
    verdict: JsonVerdict,
    #[serde(skip_serializing_if = "Option::is_none")]
    accepts: Option<JsonAccepts<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    revocation: Option<JsonRevocation<'a>>,
    /// Absent without a certificate.
    #[serde(skip_serializing_if = "Option::is_none")]
    transparency: Option<JsonTransparency<'a>>,
    /// The SCTs a TLS 1.2 handshake carried (also in `transparency`).
    handshake_scts: Vec<JsonSct<'a>>,
}

fn trust_id(t: Option<&Trusted>) -> Option<&'static str> {
    use hoplens_tls::Problem as P;
    t.map(|t| match t {
        Trusted::Yes => "yes",
        Trusted::No(P::UnknownIssuer) => "unknown_issuer",
        Trusted::No(P::Expired) => "expired",
        Trusted::No(P::NotYetValid) => "not_yet_valid",
        Trusted::No(P::WrongName) => "wrong_name",
        Trusted::No(P::BadSignature) => "bad_signature",
        Trusted::No(P::WrongPurpose) => "wrong_purpose",
        Trusted::No(P::Other(_)) => "other",
    })
}

fn to_json<'a>(r: &'a Report, more: &'a More) -> Json<'a> {
    let day = |t: Option<i64>| t.map(hoplens_tls::date);
    let by = match &r.verdict {
        Verdict::Intercepted { by } => Some(by.clone()),
        Verdict::SystemOnly { issuer } | Verdict::Untrusted { issuer } => Some(issuer.clone()),
        _ => None,
    };
    Json {
        format: "hoplens-tls/1",
        host: &r.host,
        sni: &r.sni,
        address: r.addr.ip().to_string(),
        port: r.addr.port(),
        timings_ms: JsonTimes {
            dns: r.timings.dns.map(ms),
            tcp: ms(r.timings.tcp),
            tls: r.timings.tls.map(ms),
            first_byte: r.timings.first_byte.map(ms),
            starttls: r.timings.starttls.map(ms),
        },
        version: r.version.as_deref(),
        cipher: r.cipher.as_deref(),
        key_exchange: r.key_exchange.as_deref(),
        alpn: r.alpn.as_deref(),
        http: r.http.as_ref().map(|h| JsonHttp {
            status: h.status,
            server: h.server.as_deref(),
            location: h.location.as_deref(),
            date: h.date.as_deref(),
        }),
        starttls: r.starttls.as_ref().map(|s| JsonStartTls {
            protocol: s.protocol.id(),
            banner: s.banner.as_deref(),
        }),
        ocsp: r.ocsp.as_ref().map(|o| JsonOcsp {
            status: o.status.id(),
            revoked: match o.status {
                OcspStatus::Revoked(at) => day(at),
                _ => None,
            },
            produced: day(o.produced),
            this_update: day(o.this_update),
            next_update: day(o.next_update),
            signed: more.stapled_signed,
        }),
        chain: r
            .chain
            .iter()
            .map(|c| JsonCert {
                subject: &c.subject,
                issuer: &c.issuer,
                names: &c.names,
                not_before: hoplens_tls::date(c.not_before),
                not_after: hoplens_tls::date(c.not_after),
                key: &c.key,
                self_signed: c.self_signed,
                sha256: &c.sha256,
                scts: c
                    .scts
                    .iter()
                    .map(|t| JsonSct {
                        log_id: &t.log_id,
                        logged: hoplens_tls::date(t.timestamp),
                    })
                    .collect(),
            })
            .collect(),
        trust: JsonTrust {
            public: trust_id(r.public.as_ref()),
            system: trust_id(r.system.as_ref()),
        },
        verdict: JsonVerdict {
            id: r.verdict.id(),
            text: r.summary(),
            by,
            days_left: r.days_left(),
        },
        accepts: match &more.accepts {
            Some(Ok(a)) => Some(accepts_json(a)),
            _ => None,
        },
        revocation: more.revocation.as_ref().map(|c| JsonRevocation {
            source: c.source.map(|s| s.id()),
            url: c.url.as_deref(),
            status: c.status.id(),
            revoked: match c.status {
                RevocationStatus::Revoked(at) => day(at),
                _ => None,
            },
            this_update: day(c.this_update),
            next_update: day(c.next_update),
            signed: c.signed,
            reason: match &c.status {
                RevocationStatus::Unavailable(why) => Some(why.as_str()),
                _ => None,
            },
            tried: &c.tried,
            delta: c.delta.as_deref(),
            text: c.summary(),
        }),
        transparency: more.transparency.as_ref().map(|t| JsonTransparency {
            scts: t
                .scts
                .iter()
                .map(|s| JsonCheckedSct {
                    log_id: &s.log_id,
                    log: s.log,
                    operator: s.operator,
                    log_state: s.log_state,
                    logged: hoplens_tls::date(s.timestamp),
                    source: s.source.id(),
                    status: s.status.id(),
                    reason: match &s.status {
                        SctStatus::Unchecked(why) => Some(why.as_str()),
                        _ => None,
                    },
                })
                .collect(),
            handshake_seen: more.handshake_seen,
            required: t.required,
            policy_met: t.policy_met,
            text: t.summary(),
            log_list: t.list_time,
        }),
        handshake_scts: more
            .transparency
            .iter()
            .flat_map(|t| &t.scts)
            .filter(|s| s.source == SctSource::Handshake)
            .map(|s| JsonSct {
                log_id: &s.log_id,
                logged: hoplens_tls::date(s.timestamp),
            })
            .collect(),
    }
}

fn accepts_json(a: &Accepts) -> JsonAccepts<'_> {
    JsonAccepts {
        versions: a
            .versions
            .iter()
            .map(|v| JsonVersion {
                version: v.protocol.id(),
                accepted: v.accepted(),
                server_order: v.server_order,
                note: v.note.clone(),
                suites: v
                    .suites
                    .iter()
                    .map(|s| JsonSuite {
                        name: s.name,
                        id: format!("{:#06x}", s.id),
                        strength: s.strength.id(),
                    })
                    .collect(),
            })
            .collect(),
        grade: a.grade().id(),
        text: a.summary(),
        hellos: a.hellos,
        groups: JsonGroups {
            accepted: a
                .groups
                .accepted
                .iter()
                .map(|g| JsonGroup {
                    name: g.name,
                    id: format!("{:#06x}", g.id),
                    post_quantum: g.post_quantum,
                })
                .collect(),
            preferred: a.groups.preferred.map(|g| g.name),
            note: a.groups.note.as_deref(),
            text: a.groups.summary(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hoplens_tls::{Groups, Mode, Protocol, Strength, Suite, GROUPS};

    fn target(host: &str, port: u16, mode: Option<Mode>) -> Target {
        Target {
            host: host.into(),
            port,
            mode,
        }
    }

    #[test]
    fn targets_and_urls() {
        assert_eq!(
            parse("example.com").unwrap(),
            target("example.com", 443, None)
        );
        assert_eq!(
            parse("mail.example.com:993").unwrap(),
            target("mail.example.com", 993, None)
        );
        assert_eq!(
            parse("[2001:db8::1]:8443").unwrap(),
            target("2001:db8::1", 8443, None)
        );
        assert_eq!(
            parse("https://example.com/a/b?c=1#frag").unwrap(),
            target("example.com", 443, Some(Mode::Web("/a/b?c=1".into())))
        );
        assert_eq!(
            parse("https://example.com:8443").unwrap(),
            target("example.com", 8443, Some(Mode::Web("/".into())))
        );
        assert!(parse("http://example.com").is_err());
    }

    #[test]
    fn other_schemes() {
        assert_eq!(
            parse("smtp://mx.example.com").unwrap(),
            target("mx.example.com", 25, Some(Mode::StartTls(StartTls::Smtp)))
        );
        assert_eq!(
            parse("SMTP://mx.example.com:587").unwrap(),
            target("mx.example.com", 587, Some(Mode::StartTls(StartTls::Smtp)))
        );
        assert_eq!(
            parse("ldaps://dc1.corp.example.com").unwrap(),
            target("dc1.corp.example.com", 636, Some(Mode::Direct))
        );
        assert_eq!(
            parse("ldap://cn=admin:secret@dc1/dc=corp,dc=example").unwrap(),
            target("dc1", 389, Some(Mode::StartTls(StartTls::Ldap))),
            "the credentials are dropped"
        );
        assert_eq!(
            parse("postgresql://app:pw@[2001:db8::5]/orders?sslmode=require").unwrap(),
            target(
                "2001:db8::5",
                5432,
                Some(Mode::StartTls(StartTls::Postgres))
            )
        );
        assert_eq!(
            parse("mysql://db.example.com:3307").unwrap(),
            target(
                "db.example.com",
                3307,
                Some(Mode::StartTls(StartTls::Mysql))
            )
        );
        assert_eq!(
            parse("imaps://[2001:db8::1]").unwrap(),
            target("2001:db8::1", 993, Some(Mode::Direct))
        );
        let e = parse("gopher://example.com").unwrap_err().to_string();
        assert!(
            e.starts_with("gopher://: not a scheme hoplens checks (https, smtp, smtps"),
            "{e}"
        );
    }

    #[test]
    fn stapled_and_transparency_lines() {
        let at = |s: &str| Some(s.parse::<i64>().unwrap());
        let o = Ocsp {
            status: OcspStatus::Good,
            produced: None,
            this_update: at("1797465600"),
            next_update: at("1798070400"),
        };
        assert_eq!(
            ocsp_text(&o, None),
            "stapled: good · as of 2026-12-17, next by 2026-12-24 (signature not checked)"
        );
        assert_eq!(
            ocsp_text(&o, Some(true)),
            "stapled: good · as of 2026-12-17, next by 2026-12-24 · signed by its CA"
        );
        assert!(ocsp_text(&o, Some(false)).ends_with(" · its signature does NOT check"));
        let revoked = Ocsp {
            status: OcspStatus::Revoked(at("1796083200")),
            ..o
        };
        assert!(ocsp_text(&revoked, Some(true)).starts_with("stapled: REVOKED on 2026-12-01"));
    }

    fn args(target: &str, starttls: Option<&str>, no_http: bool) -> TlsArgs {
        TlsArgs {
            target: target.into(),
            sni: None,
            no_http,
            chain: false,
            starttls: starttls.map(str::to_owned),
            ipv4: false,
            ipv6: false,
            timeout: 5.0,
            versions: false,
            revocation: false,
        }
    }

    fn report(verdict: Verdict) -> Report {
        Report {
            host: "h".into(),
            sni: "h".into(),
            addr: "192.0.2.1:443".parse().unwrap(),
            timings: hoplens_tls::Timings::default(),
            version: Some("TLS 1.3".into()),
            cipher: None,
            key_exchange: None,
            alpn: None,
            chain: Vec::new(),
            public: Some(Trusted::Yes),
            system: None,
            http: None,
            starttls: None,
            ocsp: None,
            verdict,
        }
    }

    fn more() -> More {
        More {
            stapled_signed: None,
            transparency: None,
            handshake_seen: false,
            revocation: None,
            accepts: None,
        }
    }

    fn suite(id: u16, name: &'static str, strength: Strength) -> Suite {
        Suite { id, name, strength }
    }

    fn version(protocol: Protocol, suites: Vec<Suite>, note: Option<&str>) -> VersionAnswer {
        VersionAnswer {
            protocol,
            server_order: (suites.len() > 1).then_some(true),
            suites,
            note: note.map(str::to_owned),
        }
    }

    fn accepts(versions: Vec<VersionAnswer>) -> Accepts {
        Accepts {
            addr: "192.0.2.1:443".parse().unwrap(),
            sni: "h".into(),
            versions,
            groups: Groups {
                accepted: vec![GROUPS[0], GROUPS[7]],
                preferred: Some(GROUPS[0]),
                note: None,
            },
            hellos: 12,
        }
    }

    fn strong13() -> VersionAnswer {
        version(
            Protocol::Tls13,
            vec![suite(0x1301, "TLS13_AES_128_GCM_SHA256", Strength::Strong)],
            None,
        )
    }

    fn revocation(status: RevocationStatus, signed: bool) -> Revocation {
        Revocation {
            source: Some(hoplens_tls::RevocationSource::Crl),
            url: Some("http://crl.example/ca.crl".into()),
            status,
            this_update: Some(1_766_448_000),
            next_update: None,
            signed,
            tried: Vec::new(),
            delta: None,
        }
    }

    #[test]
    fn versions_for_a_person() {
        let two = vec![
            suite(
                0xc02f,
                "TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256",
                Strength::Strong,
            ),
            suite(
                0x002f,
                "TLS_RSA_WITH_AES_128_CBC_SHA",
                Strength::NoForwardSecrecy,
            ),
        ];
        assert_eq!(
            version_answer(&version(
                Protocol::Tls12,
                two,
                Some("stopped: connection reset")
            )),
            "yes, 2 suites, in the server's own order, stopped: connection reset"
        );
        let cbc = vec![suite(
            0x002f,
            "TLS_RSA_WITH_AES_128_CBC_SHA",
            Strength::NoForwardSecrecy,
        )];
        assert_eq!(
            version_answer(&version(Protocol::Tls10, cbc.clone(), None)),
            "yes, deprecated, 1 suite"
        );
        assert_eq!(
            version_answer(&version(Protocol::Ssl3, cbc, None)),
            "yes, broken, 1 suite"
        );
        assert_eq!(
            version_answer(&version(
                Protocol::Tls11,
                vec![],
                Some("refused: protocol_version")
            )),
            "no: refused: protocol_version"
        );
    }

    #[test]
    fn the_ca_and_weak_versions_change_the_verdict() {
        let ok = report(Verdict::Ok);
        let (fine, text) = verdict(&ok, &more());
        assert!(fine);
        assert_eq!(text, ok.summary());

        // Revoked, with a CRL whose signature checks: a finding.
        let mut m = more();
        m.revocation = Some(revocation(
            RevocationStatus::Revoked(Some(1_766_448_000)),
            true,
        ));
        let (fine, text) = verdict(&ok, &m);
        assert!(!fine);
        assert!(text.starts_with("the certificate is revoked on "), "{text}");
        // Without a signature that checks it is no answer to go by.
        m.revocation = Some(revocation(RevocationStatus::Revoked(None), false));
        assert!(verdict(&ok, &m).0);
        m.revocation = Some(revocation(RevocationStatus::Good, true));
        assert!(verdict(&ok, &m).0);

        // Dated versions are said, weak ones fail.
        let mut m = more();
        let tls12 = version(
            Protocol::Tls12,
            vec![suite(
                0x002f,
                "TLS_RSA_WITH_AES_128_CBC_SHA",
                Strength::NoForwardSecrecy,
            )],
            None,
        );
        m.accepts = Some(Ok(accepts(vec![strong13(), tls12])));
        assert!(verdict(&ok, &m).0);
        let rc4 = version(
            Protocol::Tls12,
            vec![suite(0x0005, "TLS_RSA_WITH_RC4_128_SHA", Strength::Weak)],
            None,
        );
        m.accepts = Some(Ok(accepts(vec![strong13(), rc4])));
        let (fine, text) = verdict(&ok, &m);
        assert!(!fine);
        assert!(
            text.contains("; the server accepts TLS 1.2 and TLS 1.3"),
            "{text}"
        );
        // The versions not asked: no finding.
        m.accepts = Some(Err("refused".into()));
        assert!(verdict(&ok, &m).0);
    }

    #[test]
    fn json_as_the_app_writes_it() {
        let r = report(Verdict::Ok);
        let plain = serde_json::to_value(to_json(&r, &more())).unwrap();
        // Asked only on request: absent, not null.
        for key in ["accepts", "revocation", "transparency"] {
            assert!(plain.get(key).is_none(), "{key}");
        }
        assert_eq!(plain["handshake_scts"], serde_json::json!([]));

        let mut m = more();
        m.accepts = Some(Ok(accepts(vec![strong13()])));
        m.revocation = Some(revocation(RevocationStatus::Good, true));
        m.transparency = Some(Transparency {
            scts: Vec::new(),
            required: 2,
            policy_met: false,
            list_time: "2026-12-22T13:45:26Z",
        });
        let j = serde_json::to_value(to_json(&r, &m)).unwrap();
        assert_eq!(
            j["accepts"]["versions"][0],
            serde_json::json!({
                "version": "tls1.3", "accepted": true, "server_order": null, "note": null,
                "suites": [{"name": "TLS13_AES_128_GCM_SHA256", "id": "0x1301", "strength": "strong"}]
            })
        );
        assert_eq!(j["accepts"]["grade"], "ok");
        assert_eq!(j["accepts"]["hellos"], 12);
        assert_eq!(j["accepts"]["groups"]["preferred"], "X25519MLKEM768");
        assert_eq!(j["accepts"]["groups"]["accepted"][0]["id"], "0x11ec");
        assert_eq!(j["accepts"]["groups"]["accepted"][1]["post_quantum"], false);
        assert_eq!(j["revocation"]["source"], "crl");
        assert_eq!(j["revocation"]["status"], "good");
        assert_eq!(j["revocation"]["this_update"], "2025-12-23");
        assert!(j["revocation"].get("delta").is_none());
        assert_eq!(j["transparency"]["log_list"], "2026-12-22T13:45:26Z");
        assert_eq!(j["transparency"]["handshake_seen"], false);
    }

    #[test]
    fn transparency_of_a_private_ca() {
        let t = Transparency {
            scts: Vec::new(),
            required: 2,
            policy_met: false,
            list_time: "2026-12-22T13:45:26Z",
        };
        let mut r = report(Verdict::Ok);
        assert_eq!(transparency_text(&t, &r), t.summary());
        r.public = Some(Trusted::No(hoplens_tls::Problem::UnknownIssuer));
        assert!(transparency_text(&t, &r).contains("only of certificates from public CAs"));
    }

    /// The options for a command line: STARTTLS and the HTTP path.
    fn chosen(
        target: &str,
        starttls: Option<&str>,
        no_http: bool,
    ) -> (Option<StartTls>, Option<String>) {
        let a = args(target, starttls, no_http);
        let o = options(&parse(target).unwrap(), &a).unwrap();
        (o.starttls, o.http)
    }

    #[test]
    fn options_as_the_app_chooses_them() {
        let web = Some("/".to_owned());
        // Every web port the app asks, not only 443 and 8443.
        for port in [443, 4443, 5001, 6443, 8443, 9443] {
            assert_eq!(
                chosen(&format!("h:{port}"), None, false),
                (None, web.clone()),
                "{port}"
            );
        }
        assert_eq!(chosen("h:993", None, false), (None, None));
        assert_eq!(chosen("h:587", None, false), (Some(StartTls::Smtp), None));
        assert_eq!(chosen("h:443", None, true), (None, None), "--no-http");
        assert_eq!(
            chosen("h:443", Some("smtp"), false),
            (Some(StartTls::Smtp), None)
        );
        assert_eq!(chosen("h:25", Some("none"), false), (None, None));
        assert_eq!(
            chosen("h:25", Some("auto"), false),
            (Some(StartTls::Smtp), None)
        );
        assert_eq!(
            chosen("https://h/login?x=1", None, false),
            (None, Some("/login?x=1".to_owned()))
        );
        assert_eq!(
            chosen("ldap://dc1", None, false),
            (Some(StartTls::Ldap), None)
        );
        let a = args("ldap://dc1", Some("none"), false);
        assert!(options(&parse("ldap://dc1").unwrap(), &a).is_err());
    }

    #[test]
    fn starttls_by_port_or_asked() {
        assert_eq!(starttls_for(None, 587), Some(StartTls::Smtp));
        assert_eq!(starttls_for(Some("auto"), 389), Some(StartTls::Ldap));
        assert_eq!(starttls_for(None, 993), None);
        assert_eq!(starttls_for(Some("none"), 25), None);
        assert_eq!(starttls_for(Some("imap"), 1143), Some(StartTls::Imap));
        let ids: Vec<&str> = StartTls::ALL.iter().map(|p| p.id()).collect();
        assert_eq!(STARTTLS_VALUES[2..], ids[..]);
    }

    #[test]
    fn certificate_names() {
        let c = CertInfo {
            subject: "example.com".into(),
            issuer: "CA".into(),
            names: vec![
                "example.com".into(),
                "www.example.com".into(),
                "a.example.com".into(),
                "b.example.com".into(),
            ],
            not_before: 0,
            not_after: 0,
            key: "EC 256-bit".into(),
            self_signed: false,
            sha256: String::new(),
            scts: Vec::new(),
        };
        assert_eq!(
            names_line(&c, "example.com"),
            "example.com (also www.example.com, +2)"
        );
        assert_eq!(
            names_line(&c, "x.example.com"),
            "example.com (also www.example.com, +2)"
        );
    }
}
