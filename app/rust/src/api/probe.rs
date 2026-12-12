//! API exposed to Dart. Everything here is a thin adapter over `core/`:
//! no networking logic lives in the bridge crate.

use std::io;
use std::net::IpAddr;
use std::time::Duration;

use anyhow::{anyhow, Context};
use hoplens_probe::{probe_hop, Outcome, TraceOptions};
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

/// Resolve a host name or IP literal to the address to probe: the system
/// resolver's first routable address (IPv4 or IPv6); an IPv4 literal on an
/// IPv6-only network goes through the network's NAT64 prefix.
pub fn resolve_host(host: String) -> anyhow::Result<String> {
    Ok(hoplens_probe::resolve(&host)?.to_string())
}

fn parse_target(target: &str) -> anyhow::Result<IpAddr> {
    target
        .trim()
        .parse()
        .with_context(|| format!("not an IP address: {target}"))
}

/// Plain-language socket errors: the user should learn what to do next.
fn probe_error(target: IpAddr, e: io::Error) -> anyhow::Error {
    let family = if target.is_ipv6() { "IPv6" } else { "IPv4" };
    let other = if target.is_ipv6() { "IPv4" } else { "IPv6" };
    match e.raw_os_error() {
        // Apple's Local Network privacy refuses packets to local devices
        // with EHOSTUNREACH; the app shows a Settings button for this text
        // (app/lib/net/local_network.dart, `localNetworkDenied`).
        Some(65)
            if cfg!(any(target_os = "ios", target_os = "macos"))
                && hoplens_probe::is_local_network(target) =>
        {
            anyhow!(
                "Local Network access is off for HopLens, so iOS blocks probes to {target}. \
                 Turn it on in Settings › Privacy & Security › Local Network."
            )
        }
        Some(code) if code == libc_enetunreach() => {
            anyhow!("This network has no {family} route. Try a host name or an {other} address.")
        }
        Some(code) if code == libc_eafnosupport() => {
            anyhow!("{family} is not available on this device")
        }
        _ => anyhow::Error::new(e).context("cannot send ICMP probes"),
    }
}

// ENETUNREACH / EAFNOSUPPORT differ between Linux/Android and Darwin.
#[cfg(any(target_os = "macos", target_os = "ios"))]
const fn libc_enetunreach() -> i32 {
    51
}
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
const fn libc_enetunreach() -> i32 {
    101
}
#[cfg(any(target_os = "macos", target_os = "ios"))]
const fn libc_eafnosupport() -> i32 {
    47
}
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
const fn libc_eafnosupport() -> i32 {
    97
}

/// Send one ICMP / ICMPv6 Echo Request. Runs on a Rust worker thread, not
/// the UI thread.
pub fn ping(
    target: String,
    seq: u16,
    ttl: Option<u32>,
    timeout_ms: u32,
) -> anyhow::Result<ProbeResult> {
    let ip = parse_target(&target)?;
    let outcome = hoplens_probe::ping(ip, seq, ttl, Duration::from_millis(timeout_ms.into()))
        .map_err(|e| probe_error(ip, e))?;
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
    let ip = parse_target(&target)?;
    let opts = TraceOptions {
        max_hops: ttl,
        probes_per_hop: probes,
        timeout: Duration::from_millis(timeout_ms.into()),
    };
    let hop = probe_hop(ip, ttl, first_seq, &opts).map_err(|e| probe_error(ip, e))?;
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
