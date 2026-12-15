//! API exposed to Dart. Everything here is a thin adapter over `core/`:
//! no networking logic lives in the bridge crate.

use std::io;
use std::net::IpAddr;
use std::ops::ControlFlow;
use std::time::Duration;

use anyhow::{anyhow, Context};
use hoplens_probe::{
    probe_hop, probe_hop_flows_with, probe_hop_multipath, MultipathOptions, Outcome, PmtuOptions,
    PmtuOutcome, PmtuProbe, TraceOptions,
};
use hoplens_stats::HopStats;

use crate::frb_generated::StreamSink;
use crate::stream::errors_to_stream;

#[flutter_rust_bridge::frb(init)]
pub fn init_app() {
    crate::errors::keep_backtraces_out_of_errors();
    flutter_rust_bridge::setup_default_user_utils();
}

/// The first of `width` consecutive Paris flow ids (32768-60999) that no
/// open socket of this app holds: a socket sharing an id would take its
/// replies (Linux delivers them to the newest one). See docs/probing.md.
#[flutter_rust_bridge::frb(sync)]
pub fn random_flow_base(width: u16) -> u16 {
    hoplens_probe::random_flow_block(width)
}

/// What a traceroute sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TraceProtocol {
    /// ICMP Echo Requests (every platform).
    Icmp,
    /// UDP datagrams to port 33434, a flow per source port (Android only:
    /// [`udp_trace_supported`]).
    Udp,
}

impl From<TraceProtocol> for hoplens_probe::TraceProtocol {
    fn from(p: TraceProtocol) -> Self {
        match p {
            TraceProtocol::Icmp => Self::Icmp,
            TraceProtocol::Udp => Self::Udp,
        }
    }
}

/// Whether traces can go over UDP here: Android (and Linux) report ICMP
/// errors to UDP sockets, iOS does not deliver Time Exceeded to them.
#[flutter_rust_bridge::frb(sync)]
pub fn udp_trace_supported() -> bool {
    hoplens_probe::udp_trace_supported()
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

/// Which IP version to probe a target over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IpFamily {
    /// The system's preference order.
    Auto,
    V4,
    /// IPv6, or an IPv4-only host through the network's NAT64.
    V6,
}

/// Resolve a host name or IP literal to the address to probe. Automatic:
/// the system resolver's first routable address (IPv4 or IPv6), an IPv4
/// address on an IPv6-only network through the network's NAT64 prefix.
/// IPv4 or IPv6: an address of that version, or an error that says why
/// there is none.
pub fn resolve_host(host: String, family: IpFamily) -> anyhow::Result<String> {
    let chosen = match family {
        IpFamily::Auto => hoplens_probe::Family::Auto,
        IpFamily::V4 => hoplens_probe::Family::V4,
        IpFamily::V6 => hoplens_probe::Family::V6,
    };
    match hoplens_probe::resolve_with(&host, chosen) {
        Ok(ip) => Ok(ip.to_string()),
        // The user picked the version on the target's screen: say where to
        // change it.
        Err(e) if family != IpFamily::Auto => Err(anyhow::anyhow!(
            "{e}. Choose another IP version for this target."
        )),
        Err(e) => Err(e.into()),
    }
}

pub(crate) fn parse_target(target: &str) -> anyhow::Result<IpAddr> {
    target
        .trim()
        .parse()
        .with_context(|| format!("not an IP address: {target}"))
}

/// Plain-language socket errors: the user should learn what to do next.
pub(crate) fn probe_error(target: IpAddr, e: io::Error) -> anyhow::Error {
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
///
/// With `flow` (Paris traceroute) every probe belongs to that flow, so
/// per-flow load balancers send them all one way, and the same flow at every
/// TTL keeps the whole trace on one path. Without it each probe is its own
/// flow. UDP probes ([`TraceProtocol::Udp`]) use the flow as source port.
pub fn trace_hop(
    target: String,
    ttl: u8,
    first_seq: u16,
    probes: u8,
    timeout_ms: u32,
    flow: Option<u16>,
    protocol: TraceProtocol,
) -> anyhow::Result<TraceHop> {
    let ip = parse_target(&target)?;
    let timeout = Duration::from_millis(timeout_ms.into());
    let proto = protocol.into();
    let hop = match (flow, protocol) {
        (Some(f), _) => {
            probe_hop_flows_with(proto, ip, ttl, first_seq, &vec![f; probes.into()], timeout)
        }
        (None, TraceProtocol::Udp) => {
            let base = hoplens_probe::random_flow_block(probes.into());
            let flows: Vec<u16> = (0..u16::from(probes))
                .map(|i| base.wrapping_add(i))
                .collect();
            probe_hop_flows_with(proto, ip, ttl, first_seq, &flows, timeout)
        }
        (None, TraceProtocol::Icmp) => probe_hop(
            ip,
            ttl,
            first_seq,
            &TraceOptions {
                max_hops: ttl,
                probes_per_hop: probes,
                timeout,
            },
        ),
    }
    .map_err(|e| probe_error(ip, e))?;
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

/// A router (or the target) seen at one TTL of a multipath trace.
pub struct PathRouter {
    pub address: String,
    /// Flows that reached it. The same flow ids are used at every TTL, so a
    /// flow seen at two consecutive hops links their routers.
    pub flows: Vec<u16>,
    pub avg_ms: f64,
    /// The target itself rather than a router on the way.
    pub is_target: bool,
}

/// One TTL of a multipath ("all paths") trace.
pub struct MultipathHop {
    pub ttl: u8,
    /// In the order of their first answer; several = load balancing.
    pub routers: Vec<PathRouter>,
    /// Probes sent (one per flow) and those without any answer.
    pub sent: u32,
    pub lost: u32,
    /// Every flow that answered reached the target: the trace is complete.
    pub is_final: bool,
}

/// Probe one TTL with one probe per flow (`flow_base`, `flow_base + 1`, …)
/// until every router of the hop is found with 95 % confidence (Multipath
/// Detection Algorithm, at most 32 flows). Pass the same `flow_base` at every
/// TTL; sequence numbers are `first_seq`, `first_seq + 1`, … (`sent` of them).
pub fn trace_hop_multipath(
    target: String,
    ttl: u8,
    first_seq: u16,
    flow_base: u16,
    timeout_ms: u32,
    protocol: TraceProtocol,
) -> anyhow::Result<MultipathHop> {
    let ip = parse_target(&target)?;
    let opts = MultipathOptions {
        timeout: Duration::from_millis(timeout_ms.into()),
        protocol: protocol.into(),
        ..MultipathOptions::default()
    };
    let hop = probe_hop_multipath(ip, ttl, first_seq, flow_base, &opts)
        .map_err(|e| probe_error(ip, e))?;
    Ok(MultipathHop {
        ttl: hop.ttl,
        routers: hop
            .routers()
            .into_iter()
            .map(|r| PathRouter {
                address: r.address.to_string(),
                is_target: r.address == ip,
                flows: r.flows,
                avg_ms: r.avg_rtt.as_secs_f64() * 1000.0,
            })
            .collect(),
        sent: hop.probes.len() as u32,
        lost: hop.lost() as u32,
        is_final: hop.is_final(),
    })
}

/// What happened to one packet size of a path MTU search.
pub enum MtuProbeKind {
    /// The target answered: this size passes the whole path.
    Reply,
    /// A router reported "Fragmentation Needed" / "Packet Too Big".
    TooBig,
    /// The device's own link refused the size.
    LocalTooBig,
    /// No answer, on every try.
    Timeout,
    /// Another ICMP error ended the search.
    Unreachable,
    /// Not sent: the system already knows a smaller path MTU
    /// (`reported_mtu`) from an earlier report and would fragment this size
    /// (iOS over IPv6, where apps cannot forbid fragmentation).
    Known,
}

pub struct MtuProbe {
    /// Packet size in bytes, IP header included.
    pub size: u16,
    pub kind: MtuProbeKind,
    /// The router that reported (`TooBig`, `Unreachable`).
    pub from: Option<String>,
    /// MTU of the next link, as reported by `from`.
    pub reported_mtu: Option<u16>,
    pub rtt_ms: Option<f64>,
}

pub struct PathMtu {
    /// Largest packet (bytes, IP header included) that reaches the target
    /// unfragmented; `None` when the target does not answer pings.
    pub mtu: Option<u16>,
    /// One byte more is known not to pass (or `mtu` is the largest size
    /// tried).
    pub exact: bool,
    /// Largest TCP segment payload (MSS) at this MTU.
    pub tcp_mss: Option<u16>,
    /// The router that reported a smaller MTU, and that MTU.
    pub reported_by: Option<String>,
    pub reported_mtu: Option<u16>,
    /// Larger packets vanished without any ICMP report.
    pub black_hole: bool,
    /// The device's own link set the limit.
    pub local_limit: bool,
    /// Jumbo frames were tried toward this LAN target: the device's link
    /// MTU, above the usual largest size (1500).
    pub link_mtu: Option<u16>,
    /// The largest size the search could try: `link_mtu` or the usual one.
    pub largest_tried: u16,
    pub probes: Vec<MtuProbe>,
    /// With a black hole: where large packets vanish, hop by hop.
    pub black_hole_trace: Option<BlackHoleHops>,
}

/// One hop of the black hole search: a small and a large packet with this
/// TTL, both with Don't Fragment.
pub struct MtuHop {
    pub ttl: u8,
    /// The router that answered the small packet (`None`: no answer, or
    /// the target, see `is_target`).
    pub router: Option<String>,
    pub is_target: bool,
    /// The small packet got an answer: the hop can be judged.
    pub small_answered: bool,
    /// The large packet got this far (its router or the target answered).
    pub large_reached: bool,
}

/// Where large packets vanish (`locate_black_hole`).
pub struct BlackHoleHops {
    /// Sizes probed at every hop: one that passes, one that vanished.
    pub small: u16,
    pub large: u16,
    pub hops: Vec<MtuHop>,
    /// The last hop the large packet reached, and its router.
    pub reached_ttl: Option<u8>,
    pub reached_by: Option<String>,
    /// The first hop after it that answers small packets but not large ones.
    pub lost_at: Option<u8>,
}

/// A path MTU search in progress: one event per probe, the last one with
/// the result.
pub struct MtuEvent {
    pub probe: Option<MtuProbe>,
    pub result: Option<PathMtu>,
}

/// Path MTU discovery toward `target`: Echo Requests with Don't Fragment
/// set, up to `max` bytes. Stops early when the Dart side stops listening.
pub fn path_mtu(
    target: String,
    max: u16,
    timeout_ms: u32,
    events: StreamSink<MtuEvent>,
) -> anyhow::Result<()> {
    errors_to_stream(&events, || path_mtu_to(target, max, timeout_ms, &events))
}

fn path_mtu_to(
    target: String,
    max: u16,
    timeout_ms: u32,
    events: &StreamSink<MtuEvent>,
) -> anyhow::Result<()> {
    let ip = parse_target(&target)?;
    let opts = PmtuOptions {
        max,
        timeout: Duration::from_millis(timeout_ms.into()),
        ..PmtuOptions::default()
    };
    let r = hoplens_probe::path_mtu_with(ip, &opts, |p| {
        let event = MtuEvent {
            probe: Some(to_mtu_probe(p)),
            result: None,
        };
        match events.add(event) {
            Ok(()) => ControlFlow::Continue(()),
            Err(_) => ControlFlow::Break(()),
        }
    })
    .map_err(|e| probe_error(ip, e))?;
    // A black hole: find where large packets vanish, hop by hop, with the
    // largest size that passed and the smallest that vanished.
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
                .map(to_black_hole_hops)
        }
        _ => None,
    };
    let result = PathMtu {
        mtu: r.mtu,
        exact: r.exact,
        tcp_mss: r.mtu.map(|m| hoplens_probe::tcp_mss(m, ip.is_ipv6())),
        reported_by: r.reported_by.map(|a| a.to_string()),
        reported_mtu: r.reported_mtu,
        black_hole: r.black_hole,
        local_limit: r.local_limit,
        link_mtu: r.link_mtu,
        largest_tried: r.largest_tried(&opts),
        probes: r.probes.iter().map(to_mtu_probe).collect(),
        black_hole_trace,
    };
    let _ = events.add(MtuEvent {
        probe: None,
        result: Some(result),
    });
    Ok(())
}

fn to_black_hole_hops(t: hoplens_probe::BlackHoleTrace) -> BlackHoleHops {
    let answered = |o: &PmtuOutcome| {
        matches!(
            o,
            PmtuOutcome::TimeExceeded { .. } | PmtuOutcome::Reply { .. }
        )
    };
    BlackHoleHops {
        small: t.small,
        large: t.large,
        hops: t
            .hops
            .iter()
            .map(|h| MtuHop {
                ttl: h.ttl,
                router: h.responder().map(|a| a.to_string()),
                is_target: matches!(h.small, PmtuOutcome::Reply { .. }),
                small_answered: answered(&h.small),
                large_reached: answered(&h.large),
            })
            .collect(),
        reached_ttl: t.reached.map(|r| r.0),
        reached_by: t.reached.map(|r| r.1.to_string()),
        lost_at: t.lost_at,
    }
}

fn to_mtu_probe(p: &PmtuProbe) -> MtuProbe {
    let (kind, from, reported_mtu, rtt_ms) = match &p.outcome {
        PmtuOutcome::Reply { rtt } => (
            MtuProbeKind::Reply,
            None,
            None,
            Some(rtt.as_secs_f64() * 1000.0),
        ),
        PmtuOutcome::TooBig { from, mtu } => {
            (MtuProbeKind::TooBig, Some(from.to_string()), *mtu, None)
        }
        PmtuOutcome::LocalTooBig => (MtuProbeKind::LocalTooBig, None, None, None),
        PmtuOutcome::Timeout => (MtuProbeKind::Timeout, None, None, None),
        PmtuOutcome::Known { mtu } => (MtuProbeKind::Known, None, Some(*mtu), None),
        // Only TTL-limited probes meet it; for the size search it ends the
        // search like any other ICMP error.
        PmtuOutcome::Unreachable { from, .. } | PmtuOutcome::TimeExceeded { from, .. } => (
            MtuProbeKind::Unreachable,
            Some(from.to_string()),
            None,
            None,
        ),
    };
    MtuProbe {
        size: p.size,
        kind,
        from,
        reported_mtu,
        rtt_ms,
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_ip_version_says_where_to_change_it() {
        crate::errors::test_init();
        let e = resolve_host("2001:db8::1".into(), IpFamily::V4).unwrap_err();
        assert_eq!(
            e.to_string(),
            "2001:db8::1 is an IPv6 address. Choose another IP version for this target."
        );
        let e = resolve_host(" ".into(), IpFamily::Auto).unwrap_err();
        assert_eq!(e.to_string(), "enter a host name or IP address");
    }
}
