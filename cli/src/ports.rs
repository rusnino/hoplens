//! `hoplens ports`: a TCP connect scan (core/scan, docs/scanning.md): plain
//! `connect()` per port, rate-limited, no raw sockets.

use std::net::IpAddr;
use std::ops::ControlFlow;
use std::process::ExitCode;

use anyhow::anyhow;
use clap::Args;
use hoplens_scan::{self as scan, PortResult, PortState, ScanOptions};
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
}

#[derive(Serialize)]
struct Port {
    port: u16,
    /// open, closed, filtered or unreachable.
    state: &'static str,
    service: Option<&'static str>,
    rtt_ms: Option<f64>,
    banner: Option<String>,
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
    let rows: Vec<Port> = results.iter().map(port).collect();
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
    }
}

fn print_table(r: &Report) {
    if !r.ports.is_empty() {
        println!(
            "{:>5}  {:<11}  {:<16}  {:>7}  Banner",
            "Port", "State", "Service", "ms"
        );
        for p in &r.ports {
            println!(
                "{:>5}  {:<11}  {:<16}  {:>7}  {}",
                p.port,
                p.state,
                p.service.unwrap_or("-"),
                crate::text::cell(p.rtt_ms),
                p.banner.as_deref().unwrap_or("")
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
}
