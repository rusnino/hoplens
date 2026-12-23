//! `hoplens ports`: a TCP connect scan (core/scan, docs/scanning.md): plain
//! `connect()` per port, rate-limited, no raw sockets. Open web and TLS
//! ports are then asked what they are, as the app does: `GET /` and the
//! TLS check (`hoplens_scan::web_answers`).

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::ops::ControlFlow;
use std::process::ExitCode;

use anyhow::anyhow;
use clap::Args;
use hoplens_scan::{self as scan, PortResult, PortState, ScanOptions, WebAnswer};
use hoplens_tls::Report as TlsReport;
use serde::Serialize;

use crate::target::{seconds, TargetArgs};
use crate::text::ms;

#[derive(Args, Debug)]
pub struct PortsArgs {
    #[command(flatten)]
    pub target: TargetArgs,
    /// Ports: "common" (about 100 well-known services), or a list and
    /// ranges such as "22,80,443" or "1-1024" (at most 4096).
    #[arg(short = 'p', long, default_value = "common")]
    pub ports: String,
    /// Seconds to wait for each connection (default: 0.5 on the local
    /// network, 1 elsewhere).
    #[arg(short = 'W', long)]
    pub timeout: Option<f64>,
    /// Also list closed and filtered ports.
    #[arg(short = 'a', long)]
    pub all: bool,
    /// Do not ask open web and TLS ports what they are (GET / and the
    /// certificate, 3 s each, four at a time).
    #[arg(long)]
    pub no_answers: bool,
}

#[derive(Serialize)]
struct Port {
    port: u16,
    /// open, closed, filtered or unreachable.
    state: &'static str,
    service: Option<&'static str>,
    rtt_ms: Option<f64>,
    banner: Option<String>,
    /// The answer to `GET /` (web ports).
    #[serde(skip_serializing_if = "Option::is_none")]
    http: Option<Http>,
    /// The TLS check (TLS ports), as the app writes it.
    #[serde(skip_serializing_if = "Option::is_none")]
    tls: Option<Tls>,
}

#[derive(Serialize)]
struct Http {
    status: u16,
    server: Option<String>,
    location: Option<String>,
}

#[derive(Serialize)]
struct Tls {
    verdict: &'static str,
    version: Option<String>,
    subject: Option<String>,
    names: Option<Vec<String>>,
    issuer: Option<String>,
    not_after: Option<String>,
    days_left: Option<i64>,
    /// The verdict in a sentence.
    text: String,
}

#[derive(Serialize)]
struct Report<'a> {
    format: &'static str,
    host: &'a str,
    address: IpAddr,
    scanned: usize,
    open: usize,
    closed: usize,
    filtered: usize,
    unreachable: usize,
    device_hint: Option<&'static str>,
    ports: Vec<Port>,
}

pub fn run(args: &PortsArgs, json: bool) -> anyhow::Result<ExitCode> {
    let ports = if args.ports.trim().eq_ignore_ascii_case("common") {
        scan::common_ports()
    } else {
        scan::parse_ports(&args.ports).map_err(|e| anyhow!("ports {}: {e}", args.ports))?
    };
    let ip = args.target.resolve()?;
    let mut opts = ScanOptions::for_target(ip);
    if let Some(t) = args.timeout {
        opts.timeout = seconds(t, 0.05, "the timeout")?;
    }
    if !json {
        println!(
            "Scanning {} TCP ports of {}",
            ports.len(),
            args.target.label(ip)
        );
    }
    let results = scan::scan_ports(ip, &ports, &opts, |r| {
        // Open ports as they are found; the sorted table follows.
        if !json {
            if let PortState::Open { .. } = r.state {
                eprintln!("  found {}", r.port);
            }
        }
        ControlFlow::Continue(())
    })?;
    let open_ports: Vec<u16> = results
        .iter()
        .filter(|r| matches!(r.state, PortState::Open { .. }))
        .map(|r| r.port)
        .collect();
    let mut answers: BTreeMap<u16, WebAnswer> = BTreeMap::new();
    if !args.no_answers {
        let host = args.target.host.trim();
        // The name typed goes as SNI and Host; an address typed is sent as is.
        let name = (host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<IpAddr>())
        .is_err()
        .then_some(host);
        scan::web_answers(ip, name, &open_ports, scan::WEB_TIMEOUT, |a| {
            answers.insert(a.port, a);
            ControlFlow::Continue(())
        });
    }
    let rows: Vec<Port> = results
        .iter()
        .map(|r| with_answer(port(r), answers.remove(&r.port)))
        .collect();
    let count = |s: &str| rows.iter().filter(|p| p.state == s).count();
    let open: Vec<u16> = rows
        .iter()
        .filter(|p| p.state == "open")
        .map(|p| p.port)
        .collect();
    let report = Report {
        format: "hoplens-ports/1",
        host: args.target.host.trim(),
        address: ip,
        scanned: rows.len(),
        open: count("open"),
        closed: count("closed"),
        filtered: count("filtered"),
        unreachable: count("unreachable"),
        device_hint: scan::device_hint(&open),
        ports: if args.all || json {
            rows
        } else {
            rows.into_iter().filter(|p| p.state == "open").collect()
        },
    };
    if json {
        crate::print_json(&report)?;
    } else {
        print_table(&report);
    }
    Ok(ExitCode::SUCCESS)
}

fn port(r: &PortResult) -> Port {
    let (state, rtt, banner) = match &r.state {
        PortState::Open { rtt, banner } => ("open", Some(*rtt), banner.clone()),
        PortState::Closed { rtt } => ("closed", Some(*rtt), None),
        PortState::Filtered => ("filtered", None, None),
        PortState::Unreachable => ("unreachable", None, None),
    };
    Port {
        port: r.port,
        state,
        service: scan::service_name(r.port),
        rtt_ms: rtt.map(ms),
        banner,
        http: None,
        tls: None,
    }
}

fn with_answer(mut p: Port, a: Option<WebAnswer>) -> Port {
    let Some(a) = a else { return p };
    p.http = a.http.map(|h| Http {
        status: h.status,
        server: h.server,
        location: h.location,
    });
    p.tls = a.tls.as_ref().map(tls);
    p
}

fn tls(r: &TlsReport) -> Tls {
    let leaf = r.chain.first();
    Tls {
        verdict: r.verdict.id(),
        version: r.version.clone(),
        subject: leaf.map(|c| c.subject.clone()),
        names: leaf.map(|c| c.names.clone()),
        issuer: leaf.map(|c| c.issuer.clone()),
        not_after: leaf.map(|c| hoplens_tls::date(c.not_after)),
        days_left: r.days_left(),
        text: r.summary(),
    }
}

/// A web or TLS port's answer in a line: "HTTP 301 to https://example.com/ ·
/// nginx", "not trusted · OpenWrt · self-signed · 3370 days left".
fn answer_text(p: &Port) -> Option<String> {
    let http = p.http.as_ref().map(|h| {
        let mut parts = vec![match &h.location {
            Some(l) => format!("HTTP {} to {l}", h.status),
            None => format!("HTTP {}", h.status),
        }];
        parts.extend(h.server.clone());
        parts.join(" · ")
    });
    let tls = p.tls.as_ref().map(|t| {
        let mut parts: Vec<String> = Vec::new();
        match (&t.subject, &t.issuer) {
            (Some(subject), Some(issuer)) => {
                parts.extend(tls_flag(t.verdict).map(str::to_owned));
                let name = t.names.as_ref().and_then(|n| n.first()).unwrap_or(subject);
                parts.push(name.clone());
                parts.push(if issuer == subject {
                    "self-signed".into()
                } else {
                    issuer.clone()
                });
                parts.extend(t.days_left.map(days_left));
            }
            _ => parts.push(t.text.clone()),
        }
        parts.join(" · ")
    });
    match (http, tls) {
        (None, None) => None,
        (a, b) => Some(a.into_iter().chain(b).collect::<Vec<_>>().join(" · ")),
    }
}

/// The badge of a TLS answer: nothing when all is well.
fn tls_flag(verdict: &str) -> Option<&'static str> {
    Some(match verdict {
        "ok" => return None,
        "expires_soon" => "expires soon",
        "intercepted" => "intercepted",
        "system_only" => "this system only",
        "untrusted" => "not trusted",
        "expired" => "expired",
        "not_yet_valid" => "not valid yet",
        "wrong_name" => "another name",
        "handshake_failed" => "handshake failed",
        "revoked" => "revoked",
        _ => "invalid",
    })
}

/// "31 days left", "1 day left", "expired 8 days ago", "expires today".
fn days_left(days: i64) -> String {
    match days {
        0 => "expires today".into(),
        1 => "1 day left".into(),
        -1 => "expired yesterday".into(),
        d if d > 1 => format!("{d} days left"),
        d => format!("expired {} days ago", -d),
    }
}

fn print_table(r: &Report) {
    if !r.ports.is_empty() {
        println!(
            "{:>5}  {:<11}  {:<16}  {:>7}  Banner, answer",
            "Port", "State", "Service", "ms"
        );
        for p in &r.ports {
            let said = [p.banner.clone(), answer_text(p)]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · ");
            println!(
                "{:>5}  {:<11}  {:<16}  {:>7}  {}",
                p.port,
                p.state,
                p.service.unwrap_or("-"),
                crate::text::cell(p.rtt_ms),
                said
            );
        }
    }
    println!(
        "{} open, {} closed, {} filtered, {} unreachable of {} ports",
        r.open, r.closed, r.filtered, r.unreachable, r.scanned
    );
    if r.unreachable == r.scanned {
        println!("The host did not answer at all: it is down, or no route leads to it.");
    }
    if let Some(hint) = r.device_hint {
        println!("Looks like: {hint}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn ports_are_named() {
        let p = port(&PortResult {
            port: 22,
            state: PortState::Open {
                rtt: Duration::from_millis(2),
                banner: Some("SSH-2.0-OpenSSH_9.6".into()),
            },
        });
        assert_eq!((p.state, p.service), ("open", Some("SSH")));
        assert_eq!(p.rtt_ms, Some(2.0));
        let f = port(&PortResult {
            port: 65000,
            state: PortState::Filtered,
        });
        assert_eq!((f.state, f.rtt_ms), ("filtered", None));
    }

    fn open(port: u16) -> Port {
        port_of(port)
    }

    fn port_of(port: u16) -> Port {
        super::port(&PortResult {
            port,
            state: PortState::Open {
                rtt: Duration::from_millis(1),
                banner: None,
            },
        })
    }

    #[test]
    fn web_and_tls_answers_in_a_line() {
        let mut p = open(80);
        assert_eq!(answer_text(&p), None);
        p.http = Some(Http {
            status: 301,
            server: Some("nginx".into()),
            location: Some("https://example.com/".into()),
        });
        assert_eq!(
            answer_text(&p).unwrap(),
            "HTTP 301 to https://example.com/ · nginx"
        );
        let mut t = open(443);
        t.tls = Some(Tls {
            verdict: "untrusted",
            version: Some("TLS 1.2".into()),
            subject: Some("OpenWrt".into()),
            names: Some(vec![]),
            issuer: Some("OpenWrt".into()),
            not_after: Some("2036-01-01".into()),
            days_left: Some(3370),
            text: "not trusted".into(),
        });
        t.http = Some(Http {
            status: 200,
            server: None,
            location: None,
        });
        assert_eq!(
            answer_text(&t).unwrap(),
            "HTTP 200 · not trusted · OpenWrt · self-signed · 3370 days left"
        );
        // A handshake that broke off: the verdict's sentence.
        let mut h = open(993);
        h.tls = Some(Tls {
            verdict: "handshake_failed",
            version: None,
            subject: None,
            names: None,
            issuer: None,
            not_after: None,
            days_left: None,
            text: "handshake failed: received fatal alert".into(),
        });
        assert_eq!(
            answer_text(&h).unwrap(),
            "handshake failed: received fatal alert"
        );
        assert_eq!(tls_flag("ok"), None);
        assert_eq!(days_left(-3), "expired 3 days ago");
    }

    #[test]
    fn answers_are_in_the_json_only_when_asked() {
        let j = serde_json::to_value(open(22)).unwrap();
        assert!(j.get("http").is_none() && j.get("tls").is_none());
    }
}
