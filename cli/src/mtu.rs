//! `hoplens mtu`: path MTU discovery with Don't Fragment Echo Requests
//! (core/probe pmtu.rs, docs/probing.md), and where large packets vanish
//! when the path is a black hole.

use std::net::IpAddr;
use std::ops::ControlFlow;
use std::process::ExitCode;

use clap::Args;
use hoplens_probe::{BlackHoleTrace, PmtuOptions, PmtuOutcome, PmtuProbe};
use serde::Serialize;

use crate::errors::probe_error;
use crate::target::{seconds, TargetArgs};
use crate::text::{cell, ms};

#[derive(Args, Debug)]
pub struct MtuArgs {
    #[command(flatten)]
    pub target: TargetArgs,
    /// Largest packet to try, in bytes with the IP header (more toward a
    /// local target whose link has jumbo frames).
    #[arg(long, default_value_t = 1500, value_parser = clap::value_parser!(u16).range(68..=9000))]
    pub max: u16,
    /// Seconds to wait for each reply.
    #[arg(short = 'W', long, default_value_t = 1.0)]
    pub timeout: f64,
}

#[derive(Serialize)]
struct Probe {
    size: u16,
    /// reply, too_big, local_too_big, timeout, unreachable, time_exceeded or known.
    outcome: &'static str,
    from: Option<IpAddr>,
    reported_mtu: Option<u16>,
    rtt_ms: Option<f64>,
}

#[derive(Serialize)]
struct Hop {
    ttl: u8,
    router: Option<IpAddr>,
    small_answered: bool,
    large_reached: bool,
}

#[derive(Serialize)]
struct BlackHole {
    small: u16,
    large: u16,
    reached_ttl: Option<u8>,
    reached_by: Option<IpAddr>,
    lost_at: Option<u8>,
    hops: Vec<Hop>,
}

#[derive(Serialize)]
struct Report<'a> {
    format: &'static str,
    host: &'a str,
    address: IpAddr,
    mtu: Option<u16>,
    exact: bool,
    tcp_mss: Option<u16>,
    reported_by: Option<IpAddr>,
    reported_mtu: Option<u16>,
    black_hole: bool,
    local_limit: bool,
    link_mtu: Option<u16>,
    largest_tried: u16,
    probes: Vec<Probe>,
    black_hole_trace: Option<BlackHole>,
}

pub fn run(args: &MtuArgs, json: bool) -> anyhow::Result<ExitCode> {
    let timeout = seconds(args.timeout, 0.1, "the timeout")?;
    let ip = args.target.resolve()?;
    let opts = PmtuOptions {
        max: args.max,
        timeout,
        ..PmtuOptions::default()
    };
    if !json {
        println!(
            "Path MTU to {}, up to {} bytes",
            args.target.label(ip),
            args.max
        );
    }
    let r = hoplens_probe::path_mtu_with(ip, &opts, |p| {
        if !json {
            println!("  {}", line(&probe(p)));
        }
        ControlFlow::Continue(())
    })
    .map_err(|e| probe_error(ip, e))?;

    // A black hole: find where large packets vanish, hop by hop, with the
    // largest size that passed and the smallest that vanished (as the app).
    let black_hole_trace = match (r.black_hole, r.mtu) {
        (true, Some(mtu)) => {
            let large = r
                .probes
                .iter()
                .filter(|p| p.size > mtu && p.outcome == PmtuOutcome::Timeout)
                .map(|p| p.size)
                .min()
                .unwrap_or(mtu.saturating_add(1));
            hoplens_probe::locate_black_hole(ip, mtu, large, 30, &opts)
                .map_err(|e| probe_error(ip, e))?
                .map(black_hole)
        }
        _ => None,
    };
    let report = Report {
        format: "hoplens-mtu/1",
        host: args.target.host.trim(),
        address: ip,
        mtu: r.mtu,
        exact: r.exact,
        tcp_mss: r.mtu.map(|m| hoplens_probe::tcp_mss(m, ip.is_ipv6())),
        reported_by: r.reported_by,
        reported_mtu: r.reported_mtu,
        black_hole: r.black_hole,
        local_limit: r.local_limit,
        link_mtu: r.link_mtu,
        largest_tried: r.largest_tried(&opts),
        probes: r.probes.iter().map(probe).collect(),
        black_hole_trace,
    };
    if json {
        crate::print_json(&report)?;
    } else {
        print_result(&report);
    }
    Ok(if report.mtu.is_some() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

fn probe(p: &PmtuProbe) -> Probe {
    let (outcome, from, reported_mtu, rtt) = match &p.outcome {
        PmtuOutcome::Reply { rtt } => ("reply", None, None, Some(*rtt)),
        PmtuOutcome::TooBig { from, mtu } => ("too_big", Some(*from), *mtu, None),
        PmtuOutcome::LocalTooBig => ("local_too_big", None, None, None),
        PmtuOutcome::Timeout => ("timeout", None, None, None),
        PmtuOutcome::Unreachable { from, .. } => ("unreachable", Some(*from), None, None),
        PmtuOutcome::TimeExceeded { from, rtt } => ("time_exceeded", Some(*from), None, Some(*rtt)),
        PmtuOutcome::Known { mtu } => ("known", None, Some(*mtu), None),
    };
    Probe {
        size: p.size,
        outcome,
        from,
        reported_mtu,
        rtt_ms: rtt.map(ms),
    }
}

fn line(p: &Probe) -> String {
    let from = p.from.map(|a| a.to_string()).unwrap_or_default();
    let mtu = p
        .reported_mtu
        .map(|m| format!(", next-hop MTU {m}"))
        .unwrap_or_default();
    let what = match p.outcome {
        "reply" => format!("passes ({} ms)", cell(p.rtt_ms)),
        "too_big" => format!("too big at {from}{mtu}"),
        "local_too_big" => "larger than this computer's own link".into(),
        "timeout" => "no answer".into(),
        "unreachable" => format!("unreachable, reported by {from}"),
        "time_exceeded" => format!("reached {from}"),
        _ => format!("not sent: the system already knows a smaller path MTU{mtu}"),
    };
    format!("{} bytes: {what}", p.size)
}

fn black_hole(t: BlackHoleTrace) -> BlackHole {
    let answered = |o: &PmtuOutcome| {
        matches!(
            o,
            PmtuOutcome::TimeExceeded { .. } | PmtuOutcome::Reply { .. }
        )
    };
    BlackHole {
        small: t.small,
        large: t.large,
        reached_ttl: t.reached.map(|r| r.0),
        reached_by: t.reached.map(|r| r.1),
        lost_at: t.lost_at,
        hops: t
            .hops
            .iter()
            .map(|h| Hop {
                ttl: h.ttl,
                router: h.responder(),
                small_answered: answered(&h.small),
                large_reached: answered(&h.large),
            })
            .collect(),
    }
}

fn print_result(r: &Report) {
    let Some(mtu) = r.mtu else {
        println!("No answer to pings: the path MTU cannot be measured toward this host.");
        return;
    };
    let exact = if r.exact { "" } else { " (at least)" };
    println!(
        "Path MTU: {mtu} bytes{exact}, TCP MSS {}",
        r.tcp_mss.unwrap_or_default()
    );
    match (r.reported_by, r.reported_mtu) {
        (Some(by), Some(m)) => println!("Limited by {by}, which reports a next-hop MTU of {m}."),
        // Windows (and macOS over IPv6) do not send sizes above a path MTU
        // they already know from a router's report.
        (None, Some(m)) => {
            println!("The system already knows a path MTU of {m} from an earlier report.")
        }
        _ => {}
    }
    if r.local_limit {
        println!("This computer's own link sets the limit.");
    }
    if let Some(link) = r.link_mtu {
        println!("Jumbo frames tried: the link MTU toward this host is {link}.");
    }
    if r.black_hole {
        println!(
            "Black hole: larger packets vanish without an ICMP \"too big\" report, so TCP \
             connections that send full-size packets may stall."
        );
        if let Some(t) = &r.black_hole_trace {
            match (t.reached_ttl, t.reached_by, t.lost_at) {
                (Some(ttl), Some(by), Some(lost)) => println!(
                    "{}-byte packets reach hop {ttl} ({by}) and vanish before hop {lost}.",
                    t.large
                ),
                (_, _, Some(lost)) => {
                    println!("{}-byte packets vanish before hop {lost}.", t.large)
                }
                _ => println!("Where they vanish could not be found (routers do not answer)."),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn probe_lines() {
        let from: IpAddr = "192.0.2.1".parse().unwrap();
        let too_big = probe(&PmtuProbe {
            size: 1500,
            outcome: PmtuOutcome::TooBig {
                from,
                mtu: Some(1492),
            },
        });
        assert_eq!(
            line(&too_big),
            "1500 bytes: too big at 192.0.2.1, next-hop MTU 1492"
        );
        let reply = probe(&PmtuProbe {
            size: 1492,
            outcome: PmtuOutcome::Reply {
                rtt: Duration::from_millis(20),
            },
        });
        assert_eq!(line(&reply), "1492 bytes: passes (20.0 ms)");
    }
}
