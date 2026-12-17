//! `hoplens tls`: what a TLS connection to a host meets: protocol, the
//! certificate chain, whether the public web and this system trust it (and
//! so whether something intercepts HTTPS), times, the first byte of a web
//! answer. The checking is core/tls; see docs/tls.md.

use std::process::ExitCode;
use std::time::Duration;

use clap::Args;
use hoplens_tls::{CertInfo, IpVersion, Options, Report, StartTls, Trusted, Verdict};
use serde::Serialize;

use crate::doctor::parse_target;
use crate::target::seconds;
use crate::text::ms;

#[derive(Args, Debug)]
pub struct TlsArgs {
    /// Host, host:port, [IPv6]:port or an https:// URL; port 443 unless
    /// given.
    #[arg(value_hint = clap::ValueHint::Url)]
    pub target: String,
    /// The name to send (SNI) and check the certificate against, if not the
    /// host's.
    #[arg(long, value_hint = clap::ValueHint::Hostname)]
    pub sni: Option<String>,
    /// Handshake only, no HTTP request (on ports other than 443 and 8443
    /// none is sent anyway, unless a URL is given).
    #[arg(long = "no-http")]
    pub no_http: bool,
    /// Every certificate the server sent, with its dates, key and SHA-256.
    #[arg(long)]
    pub chain: bool,
    /// Upgrade a plain connection first: smtp, imap, pop3, ldap, ftp,
    /// postgres; none for TLS from the first byte. By default chosen by the
    /// port (25, 587, 2525 SMTP; 143 IMAP; 110 POP3; 389, 3268 LDAP; 21 FTP;
    /// 5432 PostgreSQL).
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
}

/// `--starttls`'s values, for --help and the shells' completion (the
/// protocols' ids; a test keeps them in step).
const STARTTLS_VALUES: [&str; 8] = [
    "auto", "none", "smtp", "imap", "pop3", "ldap", "ftp", "postgres",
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

/// `https://host[:port][/path]` or `host[:port]`: host, port, the path for
/// the HTTP request when one was in a URL.
fn parse(s: &str) -> anyhow::Result<(String, u16, Option<String>)> {
    let s = s.trim();
    if s.starts_with("http://") {
        anyhow::bail!("{s}: plain HTTP has no TLS; use https:// or a host name");
    }
    let (rest, url) = match s.strip_prefix("https://") {
        Some(r) => (r, true),
        None => (s, false),
    };
    let (authority, path) = match rest.find(['/', '?', '#']) {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    let t = parse_target(authority)?;
    let path = if path.is_empty() || path.starts_with('#') {
        "/".to_owned()
    } else if path.starts_with('?') {
        format!("/{path}")
    } else {
        path.split('#').next().unwrap_or("/").to_owned()
    };
    Ok((t.host, t.port, url.then_some(path)))
}

pub fn run(args: &TlsArgs, json: bool) -> anyhow::Result<ExitCode> {
    let (host, port, url_path) = parse(&args.target)?;
    let starttls = if url_path.is_some() {
        None
    } else {
        starttls_for(args.starttls.as_deref(), port)
    };
    let web = starttls.is_none() && (url_path.is_some() || matches!(port, 443 | 8443));
    let opts = Options {
        timeout: seconds(args.timeout, 0.1, "the timeout")?,
        sni: args.sni.clone(),
        http: (web && !args.no_http).then(|| url_path.unwrap_or_else(|| "/".to_owned())),
        ip: match (args.ipv4, args.ipv6) {
            (true, _) => IpVersion::V4,
            (_, true) => IpVersion::V6,
            _ => IpVersion::Any,
        },
        starttls,
    };
    let r = hoplens_tls::check(&host, port, &opts)
        .map_err(|e| anyhow::anyhow!("cannot connect to {host} port {port}: {e}"))?;
    if json {
        crate::print_json(&to_json(&r))?;
    } else {
        print_text(&r, args.chain);
    }
    Ok(if r.verdict.is_ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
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

fn print_text(r: &Report, chain: bool) {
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
    let label = if r.verdict.is_ok() { "ok" } else { "attention" };
    println!("Verdict ({label}): {}.", r.summary());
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
    /// smtp, imap, pop3, ldap, ftp, postgres.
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
    chain: Vec<JsonCert<'a>>,
    trust: JsonTrust,
    verdict: JsonVerdict,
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

fn to_json(r: &Report) -> Json<'_> {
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_and_urls() {
        assert_eq!(
            parse("example.com").unwrap(),
            ("example.com".into(), 443, None)
        );
        assert_eq!(
            parse("mail.example.com:993").unwrap(),
            ("mail.example.com".into(), 993, None)
        );
        assert_eq!(
            parse("[2001:db8::1]:8443").unwrap(),
            ("2001:db8::1".into(), 8443, None)
        );
        assert_eq!(
            parse("https://example.com/a/b?c=1#frag").unwrap(),
            ("example.com".into(), 443, Some("/a/b?c=1".into()))
        );
        assert_eq!(
            parse("https://example.com:8443").unwrap(),
            ("example.com".into(), 8443, Some("/".into()))
        );
        assert!(parse("http://example.com").is_err());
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
