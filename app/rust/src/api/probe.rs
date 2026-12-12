//! API exposed to Dart. Everything here is a thin adapter over `core/`:
//! no networking logic lives in the bridge crate.

use std::net::{IpAddr, Ipv4Addr, ToSocketAddrs};
use std::time::Duration;

use anyhow::{anyhow, Context};
use hoplens_probe::{ping_v4, probe_hop, Outcome, TraceOptions};
use hoplens_stats::HopStats;

#[flutter_rust_bridge::frb(init)]
pub fn init_app() {
    flutter_rust_bridge::setup_default_user_utils();
}

/// What happened to one probe.
pub enum ProbeKind {
    EchoReply,
    TimeExceeded,
    Unreachable,
    Timeout,
}

pub struct ProbeResult {
    pub seq: u16,
    pub kind: ProbeKind,
    /// Address that answered (target or router), if any.
    pub from: Option<String>,
    pub rtt_ms: Option<f64>,
    /// ICMP code for `Unreachable`.
    pub icmp_code: Option<u8>,
}

/// Resolve a host name or IPv4 literal to an IPv4 address string.
pub fn resolve_ipv4(host: String) -> anyhow::Result<String> {
    let host = host.trim();
    if host.is_empty() {
        return Err(anyhow!("enter a host name or IP address"));
    }
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        return Ok(ip.to_string());
    }
    let addrs = (host, 0)
        .to_socket_addrs()
        .with_context(|| format!("cannot resolve {host}"))?;
    addrs
        .map(|a| a.ip())
        .find_map(|ip| match ip {
            IpAddr::V4(v4) => Some(v4.to_string()),
            IpAddr::V6(_) => None,
        })
        .ok_or_else(|| anyhow!("{host} has no IPv4 address (IPv6 is not supported yet)"))
}

/// Send one ICMP Echo Request. Runs on a Rust worker thread, not the UI thread.
pub fn ping(
    target: String,
    seq: u16,
    ttl: Option<u32>,
    timeout_ms: u32,
) -> anyhow::Result<ProbeResult> {
    let ip: Ipv4Addr = target
        .parse()
        .with_context(|| format!("not an IPv4 address: {target}"))?;
    let outcome = ping_v4(ip, seq, ttl, Duration::from_millis(timeout_ms.into()))
        .context("cannot open an ICMP socket")?;
    Ok(to_result(seq, outcome))
}

/// One TTL step of a traceroute.
pub struct TraceHop {
    pub ttl: u8,
    pub probes: Vec<ProbeResult>,
    /// Distinct addresses that answered (several = load balancing / ECMP).
    pub responders: Vec<String>,
    pub loss_pct: f64,
    pub avg_ms: Option<f64>,
    /// The target answered or reported unreachable: the trace is complete.
    pub is_final: bool,
}

/// Probe one TTL with `probes` parallel Echo Requests (sequence numbers
/// `first_seq`, `first_seq + 1`, …). The UI calls this hop by hop, so it can
/// show progress and stop between hops.
pub fn trace_hop(
    target: String,
    ttl: u8,
    first_seq: u16,
    probes: u8,
    timeout_ms: u32,
) -> anyhow::Result<TraceHop> {
    let ip: Ipv4Addr = target
        .parse()
        .with_context(|| format!("not an IPv4 address: {target}"))?;
    let opts = TraceOptions {
        max_hops: ttl,
        probes_per_hop: probes,
        timeout: Duration::from_millis(timeout_ms.into()),
    };
    let hop = probe_hop(ip, ttl, first_seq, &opts).context("cannot open an ICMP socket")?;
    Ok(TraceHop {
        ttl: hop.ttl,
        responders: hop.responders().iter().map(ToString::to_string).collect(),
        loss_pct: hop.loss_pct(),
        avg_ms: hop.avg_rtt().map(|d| d.as_secs_f64() * 1000.0),
        is_final: hop.is_final(),
        probes: hop
            .probes
            .into_iter()
            .enumerate()
            .map(|(i, o)| to_result(first_seq.wrapping_add(i as u16), o))
            .collect(),
    })
}

fn to_result(seq: u16, o: Outcome) -> ProbeResult {
    let from = o.from().map(|a| a.to_string());
    let rtt_ms = o.rtt().map(|d| d.as_secs_f64() * 1000.0);
    let (kind, icmp_code) = match o {
        Outcome::EchoReply { .. } => (ProbeKind::EchoReply, None),
        Outcome::TimeExceeded { .. } => (ProbeKind::TimeExceeded, None),
        Outcome::Unreachable { code, .. } => (ProbeKind::Unreachable, Some(code)),
        Outcome::Timeout => (ProbeKind::Timeout, None),
    };
    ProbeResult {
        seq,
        kind,
        from,
        rtt_ms,
        icmp_code,
    }
}

/// Latency/loss summary over a series of probes.
pub struct PingSummary {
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

/// Summarize RTTs in milliseconds; `None` entries are lost probes.
#[flutter_rust_bridge::frb(sync)]
pub fn summarize(rtts_ms: Vec<Option<f64>>) -> PingSummary {
    let mut s = HopStats::default();
    for r in rtts_ms {
        s.record(r.map(|ms| Duration::from_secs_f64(ms.max(0.0) / 1000.0)));
    }
    PingSummary {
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
