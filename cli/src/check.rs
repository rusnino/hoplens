//! `hoplens check <profile>`: a company's services checked in one run from a
//! profile IT hands out — names, ports, certificates (TLS and STARTTLS), an
//! intranet page, the clock against the domain controller. The checking is
//! `hoplens_doctor::profile`; see docs/profiles.md.

use std::io::{IsTerminal, Read};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use anyhow::Context as _;
use clap::Args;
use hoplens_doctor::profile::{self, Clock, PortResult, Profile, ProfileReport, ServiceResult};
use hoplens_doctor::Status;
use serde::Serialize;

use crate::target::seconds;
use crate::text::ms;

#[derive(Args, Debug)]
pub struct CheckArgs {
    /// The profile (JSON, hoplens-profile/1), or - for standard input.
    #[arg(value_hint = clap::ValueHint::FilePath, required_unless_present = "example")]
    pub profile: Option<PathBuf>,
    /// Print an example profile to start from, and nothing else.
    #[arg(long, conflicts_with = "profile")]
    pub example: bool,
    /// Every service's addresses, connection times and greetings, not only
    /// for the ones that fail.
    #[arg(short, long)]
    pub verbose: bool,
    /// Seconds to wait for each connection and answer.
    #[arg(short = 'W', long, default_value_t = 3.0)]
    pub timeout: f64,
}

/// What `--example` prints: the services a small office's profile lists.
pub const EXAMPLE: &str = r#"{
  "format": "hoplens-profile/1",
  "name": "Example Corp office",
  "services": [
    { "name": "Domain controller", "host": "dc1.corp.example.com", "ports": [53, 88, 389, 445, 636] },
    { "name": "Mail", "host": "mail.example.com", "ports": [587, 993] },
    { "name": "File server", "host": "files.corp.example.com", "ports": [445] },
    { "name": "Intranet", "url": "https://intranet.example.com/" },
    { "name": "VPN gateway", "host": "vpn.example.com", "ports": [443] }
  ]
}
"#;

/// A profile is a few kilobytes; more is not one.
const MAX_PROFILE: u64 = 1024 * 1024;

pub fn run(args: &CheckArgs, json: bool) -> anyhow::Result<ExitCode> {
    if args.example {
        print!("{EXAMPLE}");
        return Ok(ExitCode::SUCCESS);
    }
    let path = args.profile.as_ref().expect("clap requires it");
    let text = read(path)?;
    let p = Profile::parse(&text).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))?;
    let timeout = seconds(args.timeout, 0.2, "the timeout")?;
    let progress = !json && std::io::stderr().is_terminal();
    if progress {
        eprint!(
            "checking {} service{}…",
            p.services.len(),
            if p.services.len() == 1 { "" } else { "s" }
        );
    }
    let started = Instant::now();
    let report = profile::check(&p, timeout);
    if progress {
        eprint!("\r\x1b[2K");
    }
    if json {
        crate::print_json(&to_json(&report, started.elapsed()))?;
    } else {
        print!("{}", text_report(&report, started.elapsed(), args.verbose));
    }
    Ok(if report.status == Status::Fail {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    })
}

fn read(path: &PathBuf) -> anyhow::Result<String> {
    let mut text = String::new();
    if path.as_os_str() == "-" {
        std::io::stdin()
            .take(MAX_PROFILE)
            .read_to_string(&mut text)
            .context("reading the profile from standard input")?;
    } else {
        std::fs::File::open(path)
            .with_context(|| format!("cannot open {}", path.display()))?
            .take(MAX_PROFILE)
            .read_to_string(&mut text)
            .with_context(|| format!("cannot read {}", path.display()))?;
    }
    Ok(text)
}

fn label(s: Status) -> &'static str {
    match s {
        Status::Ok => "ok",
        Status::Info => "info",
        Status::Skip => "skip",
        Status::Warn => "WARN",
        Status::Fail => "FAIL",
    }
}

fn text_report(r: &ProfileReport, took: Duration, verbose: bool) -> String {
    let n = r.services.len();
    let mut out = format!(
        "hoplens check · {}{n} service{} · {:.1} s\n",
        r.name
            .as_ref()
            .map(|name| format!("{name} · "))
            .unwrap_or_default(),
        if n == 1 { "" } else { "s" },
        took.as_secs_f64()
    );
    let width = r
        .services
        .iter()
        .map(|s| s.service.name.chars().count())
        .chain(r.clock.as_ref().map(|_| "Clock".len()))
        .max()
        .unwrap_or(5);
    let pad = " ".repeat(width + 10);
    let mut line =
        |status: Status, name: &str, summary: &str, details: &[String], advice: Option<&str>| {
            out += &format!("  {:<4}  {name:<width$}  {summary}\n", label(status));
            if verbose || status > Status::Ok {
                for d in details {
                    out += &format!("{pad}{d}\n");
                }
            }
            if status > Status::Ok {
                if let Some(a) = advice {
                    out += &format!("{pad}→ {a}\n");
                }
            }
        };
    for s in &r.services {
        line(
            s.status,
            &s.service.name,
            &s.summary,
            &s.details,
            s.advice.as_deref(),
        );
    }
    if let Some(c) = &r.clock {
        line(c.status, "Clock", &c.text, &[], c.advice.as_deref());
    }
    let mut verdict = r.verdict.clone();
    if r.services.iter().all(|s| s.status == Status::Fail) {
        verdict.push_str(" — nothing answers: `hoplens doctor` finds the layer that breaks");
    }
    out += &format!("Verdict: {verdict}.\n");
    out
}

#[derive(Serialize)]
struct Json<'a> {
    format: &'static str,
    profile: Option<&'a str>,
    services: Vec<ServiceJson<'a>>,
    clock: Option<ClockJson<'a>>,
    verdict: VerdictJson<'a>,
    elapsed_ms: f64,
}

#[derive(Serialize)]
struct ServiceJson<'a> {
    name: &'a str,
    host: &'a str,
    status: &'static str,
    summary: &'a str,
    details: &'a [String],
    advice: Option<&'a str>,
    addresses: Vec<String>,
    ports: Vec<PortJson<'a>>,
    elapsed_ms: f64,
}

#[derive(Serialize)]
struct PortJson<'a> {
    port: u16,
    status: &'static str,
    open: bool,
    connect_ms: Option<f64>,
    text: &'a str,
    /// For a TLS or STARTTLS port.
    tls: Option<TlsJson<'a>>,
}

#[derive(Serialize)]
struct TlsJson<'a> {
    /// The TLS check's verdict id (`hoplens tls --json`).
    verdict: &'static str,
    version: Option<&'a str>,
    /// smtp, imap, …; `null` for TLS from the first byte.
    starttls: Option<&'static str>,
    issuer: Option<&'a str>,
    not_after: Option<String>,
    http_status: Option<u16>,
}

#[derive(Serialize)]
struct ClockJson<'a> {
    /// The server's clock minus this device's.
    skew_s: i64,
    host: &'a str,
    /// ldap: a domain controller's root DSE; http: a web server's Date.
    source: &'static str,
    status: &'static str,
    text: &'a str,
}

#[derive(Serialize)]
struct VerdictJson<'a> {
    status: &'static str,
    text: &'a str,
}

fn port_json(p: &PortResult) -> PortJson<'_> {
    PortJson {
        port: p.port,
        status: p.status.id(),
        open: p.connect.is_some(),
        connect_ms: p.connect.map(ms),
        text: &p.text,
        tls: p.tls.as_ref().map(|t| TlsJson {
            verdict: t.verdict.id(),
            version: t.version.as_deref(),
            starttls: t.starttls.as_ref().map(|s| s.protocol.id()),
            issuer: t.root_issuer(),
            not_after: t.chain.first().map(|c| hoplens_tls::date(c.not_after)),
            http_status: t.http.as_ref().map(|h| h.status),
        }),
    }
}

fn service_json(s: &ServiceResult) -> ServiceJson<'_> {
    ServiceJson {
        name: &s.service.name,
        host: &s.service.host,
        status: s.status.id(),
        summary: &s.summary,
        details: &s.details,
        advice: s.advice.as_deref(),
        addresses: s.addresses.iter().map(ToString::to_string).collect(),
        ports: s.ports.iter().map(port_json).collect(),
        elapsed_ms: ms(s.elapsed),
    }
}

fn clock_json(c: &Clock) -> ClockJson<'_> {
    ClockJson {
        skew_s: c.skew_s,
        host: &c.host,
        source: if c.domain_controller { "ldap" } else { "http" },
        status: c.status.id(),
        text: &c.text,
    }
}

fn to_json(r: &ProfileReport, took: Duration) -> Json<'_> {
    Json {
        format: "hoplens-check/1",
        profile: r.name.as_deref(),
        services: r.services.iter().map(service_json).collect(),
        clock: r.clock.as_ref().map(clock_json),
        verdict: VerdictJson {
            status: r.status.id(),
            text: &r.verdict,
        },
        elapsed_ms: ms(took),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_example_is_a_valid_profile() {
        let p = Profile::parse(EXAMPLE).unwrap();
        assert_eq!(p.services.len(), 5);
        assert_eq!(p.services[3].ports, [443]);
    }
}
