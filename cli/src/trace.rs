//! `hoplens trace`: a traceroute report. Every round probes all hops at once
//! along one Paris flow (core/monitor, docs/monitor.md), so the statistics of
//! each hop follow one router through per-flow load balancers.

use std::collections::BTreeMap;
use std::io::IsTerminal;
use std::net::IpAddr;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use clap::Args;
use hoplens_monitor::{HopTrack, Monitor, MonitorOptions, PathEvent};

use crate::errors::probe_error;
use crate::hops::{self, HopInfo};
use crate::interrupt;
use crate::target::{seconds, TargetArgs};
use crate::text::{cell, ms, named};

#[derive(Args, Debug)]
pub struct TraceArgs {
    #[command(flatten)]
    pub target: TargetArgs,
    /// Rounds; each probes every hop once.
    #[arg(short = 'c', long, default_value_t = 10, value_parser = clap::value_parser!(u16).range(1..=3600))]
    pub rounds: u16,
    /// Highest TTL probed.
    #[arg(short = 'm', long = "max-hops", default_value_t = 30, value_parser = clap::value_parser!(u8).range(1..=64))]
    pub max_hops: u8,
    /// Seconds between the starts of two rounds.
    #[arg(short = 'i', long, default_value_t = 1.0)]
    pub interval: f64,
    /// Seconds to wait for the replies of a round.
    #[arg(short = 'W', long, default_value_t = 1.0)]
    pub timeout: f64,
    /// Skip the reverse DNS and AS lookups of the hops.
    #[arg(short = 'n', long = "no-lookup")]
    pub no_lookup: bool,
}

pub fn run(args: &TraceArgs, json: bool) -> anyhow::Result<ExitCode> {
    let interval = seconds(args.interval, 0.2, "the interval")?;
    let timeout = seconds(args.timeout, 0.1, "the timeout")?;
    let ip = args.target.resolve()?;
    let mut monitor = Monitor::new(
        ip,
        MonitorOptions {
            max_hops: args.max_hops,
            timeout,
            history: args.rounds.into(),
        },
    );
    // Progress on stderr while the report is being made, on a terminal only.
    let progress = !json && std::io::stderr().is_terminal();
    let status = |text: String| {
        if progress {
            eprint!("\r\x1b[2K{}: {text}", args.target.label(ip));
        }
    };
    // Ctrl-C ends the rounds early: the report covers the finished ones.
    interrupt::catch();
    for round in 1..=args.rounds {
        if interrupt::interrupted() {
            break;
        }
        let started = Instant::now();
        status(format!("round {round}/{}", args.rounds));
        match monitor.round() {
            Ok(_) => {}
            // Interrupted while waiting for replies: that round is dropped.
            Err(_) if interrupt::interrupted() => break,
            Err(e) => return Err(probe_error(ip, e)),
        }
        if round < args.rounds {
            interrupt::sleep(interval.saturating_sub(started.elapsed()));
        }
    }
    if monitor.rounds() == 0 {
        // Ctrl-C before the first round was done: nothing to report.
        if progress {
            eprint!("\r\x1b[2K");
        }
        return Ok(ExitCode::from(130));
    }

    let addresses: Vec<IpAddr> = {
        let mut all: Vec<IpAddr> = monitor
            .hops()
            .iter()
            .flat_map(|h| h.addresses.iter().copied())
            .collect();
        all.sort();
        all.dedup();
        all
    };
    let info = if args.no_lookup || addresses.is_empty() {
        BTreeMap::new()
    } else {
        let n = addresses.len();
        status(format!(
            "names and AS of {n} router{}",
            if n == 1 { "" } else { "s" }
        ));
        hops::lookup_all(&addresses, LOOKUP_WAIT)
    };
    if progress {
        eprint!("\r\x1b[2K");
    }

    if json {
        // The app's session export (format hoplens-monitor/1, docs/monitor.md)
        // plus the names and origin AS of the hops.
        let mut doc: serde_json::Value = serde_json::from_str(&monitor.to_json())?;
        doc["host"] = args.target.host.trim().into();
        doc["hosts"] = serde_json::to_value(
            info.iter()
                .map(|(ip, i)| (ip.to_string(), i))
                .collect::<BTreeMap<_, _>>(),
        )?;
        crate::print_json(&doc)?;
    } else {
        print_report(&args.target, &monitor, &info);
    }
    Ok(exit_code(&monitor))
}

/// How long the report waits for the routers' names and AS; what is not
/// back by then stays empty (`-n` skips the lookups).
const LOOKUP_WAIT: Duration = Duration::from_secs(4);

/// 0 once the target answered in some round, 1 if it never did (like ping).
fn exit_code(m: &Monitor) -> ExitCode {
    if m.target_ttl().is_some() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn print_report(target: &TargetArgs, m: &Monitor, info: &BTreeMap<IpAddr, HopInfo>) {
    let reached = match m.target_ttl() {
        Some(ttl) => format!("target at hop {ttl}"),
        None => "target not reached".into(),
    };
    let rounds = m.rounds();
    // Windows picks the probes' identifier itself: no Paris flow there.
    let flow = if hoplens_probe::paris_flows() {
        format!("Paris flow {}", m.flow())
    } else {
        "ICMP".to_owned()
    };
    println!(
        "hoplens trace to {}: {rounds} round{}, {flow}, {reached}",
        target.label(m.target()),
        if rounds == 1 { "" } else { "s" },
    );
    let rows: Vec<Row> = m.hops().iter().map(|h| Row::of(h, info)).collect();
    let width = rows
        .iter()
        .map(|r| r.host.chars().count())
        .chain([4])
        .max()
        .unwrap_or(4)
        .min(60);
    println!(
        "{:>3}  {:<width$}  {:<24}  {:>6}  {:>4}  {:>6}  {:>6}  {:>6}  {:>6}  {:>6}",
        "#", "Host", "AS", "Loss%", "Sent", "Last", "Avg", "Best", "Worst", "StDev"
    );
    for (h, r) in m.hops().iter().zip(&rows) {
        let s = &h.stats;
        println!(
            "{:>3}  {:<width$}  {:<24}  {:>6.1}  {:>4}  {:>6}  {:>6}  {:>6}  {:>6}  {:>6}",
            h.ttl,
            r.host,
            r.asn,
            s.loss_pct(),
            s.sent(),
            cell(h.history.back().copied().flatten().map(ms)),
            cell(s.avg_ms()),
            cell(s.min_ms()),
            cell(s.max_ms()),
            cell(s.stddev_ms()),
        );
        // Several routers at one TTL: a route change or per-packet balancing.
        for other in h.addresses.iter().skip(1) {
            let name = info.get(other).and_then(|i| i.hostname.as_deref());
            println!("{:>3}  {}", "", named(other, name));
        }
    }
    let events = m.events();
    if !events.is_empty() {
        println!("Path changes:");
        for e in events {
            match e {
                PathEvent::RouteChange {
                    round,
                    ttl,
                    from,
                    to,
                } => println!("  round {round}: hop {ttl} {from} → {to}"),
                PathEvent::PathLength { round, from, to } => {
                    println!("  round {round}: path length {from} → {to} hops")
                }
            }
        }
    }
}

struct Row {
    host: String,
    asn: String,
}

impl Row {
    fn of(h: &HopTrack, info: &BTreeMap<IpAddr, HopInfo>) -> Self {
        match h.address() {
            None => Row {
                host: "???".into(),
                asn: String::new(),
            },
            Some(ip) => {
                let i = info.get(&ip);
                Row {
                    host: named(ip, i.and_then(|i| i.hostname.as_deref())),
                    asn: i
                        .and_then(|i| i.asn.as_ref())
                        .map(|a| a.short().chars().take(24).collect())
                        .unwrap_or_default(),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hops::Asn;
    use hoplens_probe::Outcome;

    #[test]
    fn rows_name_routers_and_silent_hops() {
        let silent = HopTrack {
            ttl: 2,
            stats: Default::default(),
            addresses: vec![],
            history: Default::default(),
            last: None,
        };
        let empty = BTreeMap::new();
        assert_eq!(Row::of(&silent, &empty).host, "???");

        let ip: IpAddr = "192.0.2.1".parse().unwrap();
        let mut answered = silent.clone();
        answered.addresses = vec![ip];
        answered.history.push_back(Some(Duration::from_millis(3)));
        let info = BTreeMap::from([(
            ip,
            HopInfo {
                hostname: Some("r1.example".into()),
                asn: Some(Asn {
                    asn: 64496,
                    origins: vec![64496],
                    prefix: "192.0.2.0/24".into(),
                    country: "ZZ".into(),
                    registry: "test".into(),
                    as_name: Some("EXAMPLE-NET, ZZ".into()),
                }),
            },
        )]);
        let row = Row::of(&answered, &info);
        assert_eq!(row.host, "r1.example (192.0.2.1)");
        assert_eq!(row.asn, "AS64496 EXAMPLE-NET");
    }

    #[test]
    fn exit_status_says_whether_the_target_answered() {
        let target: IpAddr = "192.0.2.9".parse().unwrap();
        let options = MonitorOptions {
            max_hops: 4,
            timeout: Duration::from_millis(10),
            history: 4,
        };
        let mut silent = Monitor::new(target, options.clone());
        silent.round_with(|_, _| Ok(Outcome::Timeout)).unwrap();
        assert_eq!(exit_code(&silent), ExitCode::from(1));

        let mut answered = Monitor::new(target, options);
        let rtt = Duration::from_millis(5);
        answered
            .round_with(|ttl, _| {
                Ok(if ttl < 3 {
                    Outcome::TimeExceeded {
                        from: "198.51.100.1".parse().unwrap(),
                        rtt,
                    }
                } else {
                    Outcome::EchoReply { from: target, rtt }
                })
            })
            .unwrap();
        assert_eq!(exit_code(&answered), ExitCode::SUCCESS);
    }
}
