//! `hoplens ping`: Echo Requests over an unprivileged ICMP socket.

use std::net::IpAddr;
use std::process::ExitCode;
use std::time::Instant;

use clap::Args;
use hoplens_probe::Outcome;
use hoplens_stats::HopStats;
use serde::Serialize;

use crate::errors::probe_error;
use crate::interrupt;
use crate::target::{seconds, TargetArgs};
use crate::text::{cell, ms};

#[derive(Args, Debug)]
pub struct PingArgs {
    #[command(flatten)]
    pub target: TargetArgs,
    /// Echo Requests to send [default: until Ctrl-C, then the summary].
    #[arg(short = 'c', long, value_parser = clap::value_parser!(u32).range(1..))]
    pub count: Option<u32>,
    /// Seconds between requests (at least 0.2).
    #[arg(short = 'i', long, default_value_t = 1.0)]
    pub interval: f64,
    /// Seconds to wait for each reply.
    #[arg(short = 'W', long, default_value_t = 1.0)]
    pub timeout: f64,
    /// TTL (IPv6 hop limit) of the requests.
    #[arg(short = 't', long, value_parser = clap::value_parser!(u32).range(1..=255))]
    pub ttl: Option<u32>,
}

#[derive(Serialize)]
struct Probe {
    seq: u16,
    /// echo_reply, time_exceeded, unreachable or timeout.
    kind: &'static str,
    from: Option<IpAddr>,
    rtt_ms: Option<f64>,
    icmp_code: Option<u8>,
}

#[derive(Serialize)]
pub struct Summary {
    pub sent: u64,
    pub received: u64,
    pub loss_pct: f64,
    pub min_ms: Option<f64>,
    pub avg_ms: Option<f64>,
    pub max_ms: Option<f64>,
    pub stddev_ms: Option<f64>,
    pub jitter_ms: Option<f64>,
    pub p95_ms: Option<f64>,
}

impl From<&HopStats> for Summary {
    fn from(s: &HopStats) -> Self {
        Self {
            sent: s.sent(),
            received: s.received(),
            loss_pct: s.loss_pct(),
            min_ms: s.min_ms(),
            avg_ms: s.avg_ms(),
            max_ms: s.max_ms(),
            stddev_ms: s.stddev_ms(),
            jitter_ms: s.jitter_ms(),
            p95_ms: s.percentile_ms(95.0),
        }
    }
}

#[derive(Serialize)]
struct Report<'a> {
    format: &'static str,
    host: &'a str,
    address: IpAddr,
    probes: Vec<Probe>,
    summary: Summary,
}

pub fn run(args: &PingArgs, json: bool) -> anyhow::Result<ExitCode> {
    let interval = seconds(args.interval, 0.2, "the interval")?;
    let timeout = seconds(args.timeout, 0.1, "the timeout")?;
    let ip = args.target.resolve()?;
    if !json {
        println!("PING {}", args.target.label(ip));
    }
    interrupt::catch();
    let mut stats = HopStats::default();
    let mut probes = Vec::new();
    let mut n: u32 = 0;
    while args.count.is_none_or(|count| n < count) && !interrupt::interrupted() {
        n += 1;
        let seq = wire_seq(n);
        let started = Instant::now();
        let ttl = args.ttl;
        let outcome =
            match interrupt::unless_interrupted(move || hoplens_probe::ping(ip, seq, ttl, timeout))
            {
                // Ctrl-C while waiting: that request is not counted (it had
                // no chance to be answered).
                None => break,
                Some(Ok(outcome)) => outcome,
                Some(Err(e)) => return Err(probe_error(ip, e)),
            };
        let probe = describe(seq, &outcome);
        stats.record(match outcome {
            Outcome::EchoReply { rtt, .. } => Some(rtt),
            _ => None,
        });
        if !json {
            println!("{}", line(&probe));
        }
        probes.push(probe);
        if args.count.is_none_or(|count| n < count) {
            interrupt::sleep(interval.saturating_sub(started.elapsed()));
        }
    }
    let summary = Summary::from(&stats);
    let answered = summary.received > 0;
    if json {
        crate::print_json(&Report {
            format: "hoplens-ping/1",
            host: args.target.host.trim(),
            address: ip,
            probes,
            summary,
        })?;
    } else {
        println!("--- {} ping statistics ---", args.target.host.trim());
        print_summary(&summary);
    }
    // Like ping(8): 1 when nothing answered.
    Ok(if answered {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

/// The ICMP sequence number of the `n`th request (from 1): 1..=65535, then
/// round again, as ping(8) wraps.
fn wire_seq(n: u32) -> u16 {
    ((n - 1) % u32::from(u16::MAX) + 1) as u16
}

fn describe(seq: u16, o: &Outcome) -> Probe {
    let (kind, icmp_code) = match o {
        Outcome::EchoReply { .. } => ("echo_reply", None),
        Outcome::TimeExceeded { .. } => ("time_exceeded", None),
        Outcome::Unreachable { code, .. } => ("unreachable", Some(*code)),
        Outcome::Timeout => ("timeout", None),
    };
    Probe {
        seq,
        kind,
        from: o.from(),
        rtt_ms: o.rtt().map(ms),
        icmp_code,
    }
}

fn line(p: &Probe) -> String {
    let from = p.from.map(|a| a.to_string()).unwrap_or_default();
    let rtt = cell(p.rtt_ms);
    match p.kind {
        "echo_reply" => format!("reply from {from}: seq={} time={rtt} ms", p.seq),
        "time_exceeded" => format!("seq={}: time exceeded at {from} ({rtt} ms)", p.seq),
        "unreachable" => format!(
            "seq={}: destination unreachable (code {}) from {from}",
            p.seq,
            p.icmp_code.unwrap_or_default()
        ),
        _ => format!("seq={}: no reply", p.seq),
    }
}

pub fn print_summary(s: &Summary) {
    if s.sent == 0 {
        // Ctrl-C before the first reply or timeout.
        println!("0 sent");
        return;
    }
    println!(
        "{} sent, {} received, {:.1}% loss",
        s.sent, s.received, s.loss_pct
    );
    if s.received > 0 {
        println!(
            "rtt min/avg/max/stddev = {}/{}/{}/{} ms, jitter {} ms, p95 {} ms",
            cell(s.min_ms),
            cell(s.avg_ms),
            cell(s.max_ms),
            cell(s.stddev_ms),
            cell(s.jitter_ms),
            cell(s.p95_ms)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn probe_lines() {
        let from: IpAddr = "192.0.2.1".parse().unwrap();
        let reply = describe(
            3,
            &Outcome::EchoReply {
                from,
                rtt: Duration::from_micros(12_340),
            },
        );
        assert_eq!(line(&reply), "reply from 192.0.2.1: seq=3 time=12.3 ms");
        assert_eq!(line(&describe(4, &Outcome::Timeout)), "seq=4: no reply");
        let unreachable = describe(
            5,
            &Outcome::Unreachable {
                from,
                code: 3,
                rtt: Duration::from_millis(1),
            },
        );
        assert_eq!(
            line(&unreachable),
            "seq=5: destination unreachable (code 3) from 192.0.2.1"
        );
    }

    #[test]
    fn sequence_numbers_wrap_after_65535() {
        assert_eq!(wire_seq(1), 1);
        assert_eq!(wire_seq(65_535), 65_535);
        assert_eq!(wire_seq(65_536), 1);
        assert_eq!(wire_seq(u32::MAX), 65_535);
    }

    #[test]
    fn summaries_count_losses() {
        let mut s = HopStats::default();
        s.record(Some(Duration::from_millis(10)));
        s.record(None);
        let sum = Summary::from(&s);
        assert_eq!((sum.sent, sum.received), (2, 1));
        assert_eq!(sum.loss_pct, 50.0);
    }
}
