//! Unprivileged ICMP probing over "ping sockets" (`SOCK_DGRAM` + `IPPROTO_ICMP`,
//! and `IPPROTO_ICMPV6` for IPv6).
//!
//! Raw sockets (what `ttl`, `mtr` and `traceroute` use) need root or
//! `CAP_NET_RAW`, which mobile apps never get. Datagram ICMP sockets work
//! without privileges on:
//! - iOS / macOS: always. Received packets include the IPv4 header, and ICMP
//!   errors (Time Exceeded, Unreachable) are delivered to the socket.
//! - Android / Linux: when the app's GID is in `net.ipv4.ping_group_range`
//!   (Android allows it for apps; the same range covers ICMPv6). Received
//!   packets have no IP header, the kernel rewrites the ICMP identifier, and
//!   ICMP errors arrive only on the socket error queue (see the `errqueue`
//!   module).
//!
//! IPv6 replies never include the IPv6 header, and the kernel fills in the
//! ICMPv6 checksum (it covers a pseudo-header with the source address).
//!
//! See docs/probing.md for details.

use std::io;
#[cfg(not(windows))]
use std::net::SocketAddr;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::sync::OnceLock;
use std::time::Duration;
#[cfg(not(windows))]
use std::time::Instant;

use socket2::Socket;
#[cfg(not(windows))]
use socket2::{Domain, Protocol, Type};

#[cfg(any(target_os = "linux", target_os = "android"))]
mod errqueue;
mod flow;
mod pmtu;
mod sweep;
mod target;
mod udp;
#[cfg(windows)]
mod windows;

pub use flow::{
    build_flow_echo_request, flows_in_use, mda_probes_needed, probe_hop_flows,
    probe_hop_flows_with, probe_hop_multipath, random_flow, random_flow_block, FlowId, FlowProbe,
    MultipathHop, MultipathOptions, PathFlow, PathRouter, TraceProtocol,
};
pub use pmtu::{
    build_sized_echo_request, link_mtu, locate_black_hole, parse_too_big, path_mtu, path_mtu_with,
    tcp_mss, BlackHoleTrace, HopSizes, PmtuOptions, PmtuOutcome, PmtuProbe, PmtuResult, JUMBO_MAX,
};
pub use sweep::{sweep, SweepOptions};
pub use target::{is_local_network, nat64_prefix, resolve, resolve_with, Family, Nat64Prefix};
pub use udp::{udp_trace_supported, UDP_TRACE_PORT};

pub(crate) const ICMP_ECHO_REPLY: u8 = 0;
pub(crate) const ICMP_DEST_UNREACHABLE: u8 = 3;
pub(crate) const ICMP_ECHO_REQUEST: u8 = 8;
pub(crate) const ICMP_TIME_EXCEEDED: u8 = 11;
pub(crate) const ICMP6_DEST_UNREACHABLE: u8 = 1;
pub(crate) const ICMP6_TIME_EXCEEDED: u8 = 3;
pub(crate) const ICMP6_ECHO_REQUEST: u8 = 128;
pub(crate) const ICMP6_ECHO_REPLY: u8 = 129;
pub(crate) const IPV6_HEADER_LEN: usize = 40;
const NEXT_HEADER_ICMPV6: u8 = 58;
pub(crate) const PAYLOAD: &[u8; 16] = b"hoplens-probe-v1";

/// What came back for one probe.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// The target answered.
    EchoReply { from: IpAddr, rtt: Duration },
    /// A router on the path dropped the probe because the TTL expired.
    TimeExceeded { from: IpAddr, rtt: Duration },
    /// A router or the target reported the destination unreachable.
    Unreachable {
        from: IpAddr,
        code: u8,
        rtt: Duration,
    },
    /// Nothing matching arrived before the deadline.
    Timeout,
}

impl Outcome {
    /// Address that answered, if any.
    pub fn from(&self) -> Option<IpAddr> {
        match self {
            Outcome::EchoReply { from, .. }
            | Outcome::TimeExceeded { from, .. }
            | Outcome::Unreachable { from, .. } => Some(*from),
            Outcome::Timeout => None,
        }
    }

    pub fn rtt(&self) -> Option<Duration> {
        match self {
            Outcome::EchoReply { rtt, .. }
            | Outcome::TimeExceeded { rtt, .. }
            | Outcome::Unreachable { rtt, .. } => Some(*rtt),
            Outcome::Timeout => None,
        }
    }
}

/// Kind of ICMP message matched to our probe, without timing information.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyKind {
    EchoReply,
    TimeExceeded,
    Unreachable(u8),
}

/// Send one ICMP (IPv4) or ICMPv6 (IPv6) Echo Request to `target` and wait
/// for the matching reply.
///
/// `ttl` limits the hop count (IPv4 TTL / IPv6 hop limit, for traceroute-style
/// probing); `None` keeps the OS default.
pub fn ping(target: IpAddr, seq: u16, ttl: Option<u32>, timeout: Duration) -> io::Result<Outcome> {
    #[cfg(windows)]
    {
        // The IP Helper API picks the identifier and sequence number.
        let _ = seq;
        windows::echo(target, ttl, timeout, PAYLOAD, false)
    }
    #[cfg(not(windows))]
    ping_socket(target, seq, ttl, timeout)
}

#[cfg(not(windows))]
fn ping_socket(
    target: IpAddr,
    seq: u16,
    ttl: Option<u32>,
    timeout: Duration,
) -> io::Result<Outcome> {
    let v6 = target.is_ipv6();
    let sock = open(v6, ttl)?;
    let packet = if v6 {
        build_echo_request_v6(echo_id(), seq)
    } else {
        build_echo_request(echo_id(), seq)
    };
    let started = Instant::now();
    sock.send_to(&packet, SocketAddr::new(target, 0))?;
    wait_reply(&sock, v6, seq, started, timeout)
}

/// [`ping`] for an IPv4 target.
pub fn ping_v4(
    target: Ipv4Addr,
    seq: u16,
    ttl: Option<u32>,
    timeout: Duration,
) -> io::Result<Outcome> {
    ping(IpAddr::V4(target), seq, ttl, timeout)
}

pub(crate) fn open(v6: bool, ttl: Option<u32>) -> io::Result<UdpSocket> {
    Ok(open_socket(v6, ttl)?.into())
}

/// What the socket-based probes (traceroute flows, path MTU, the LAN sweep)
/// say on Windows, which has no ICMP datagram sockets: they move to the IP
/// Helper API one by one (ROADMAP.md).
#[cfg(windows)]
pub(crate) const NOT_ON_WINDOWS: &str =
    "not available on Windows yet: ping works there; traceroute, path MTU and the LAN scan come in a later version";

/// The ping socket before it becomes a `UdpSocket`, so callers can still
/// `bind` it (a flow's ICMP identifier on Linux).
#[cfg(windows)]
pub(crate) fn open_socket(_v6: bool, _ttl: Option<u32>) -> io::Result<Socket> {
    Err(io::Error::new(io::ErrorKind::Unsupported, NOT_ON_WINDOWS))
}

/// The ping socket before it becomes a `UdpSocket`, so callers can still
/// `bind` it (a flow's ICMP identifier on Linux).
#[cfg(not(windows))]
pub(crate) fn open_socket(v6: bool, ttl: Option<u32>) -> io::Result<Socket> {
    let socket = if v6 {
        Socket::new(Domain::IPV6, Type::DGRAM, Some(Protocol::ICMPV6))?
    } else {
        Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::ICMPV4))?
    };
    if let Some(ttl) = ttl {
        if v6 {
            socket.set_unicast_hops_v6(ttl)?;
        } else {
            socket.set_ttl_v4(ttl)?;
        }
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        use std::os::fd::AsRawFd;
        errqueue::enable(socket.as_raw_fd(), v6)?;
        socket.set_nonblocking(true)?;
    }
    // A ping socket behaves like a UDP socket at the syscall level,
    // so std's safe send/recv API works on it.
    Ok(socket)
}

/// Linux / Android: poll for data or a queued ICMP error.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn wait_reply(
    sock: &UdpSocket,
    v6: bool,
    seq: u16,
    started: Instant,
    timeout: Duration,
) -> io::Result<Outcome> {
    use std::os::fd::AsRawFd;
    let fd = sock.as_raw_fd();
    let mut buf = [0u8; 1500];
    loop {
        let elapsed = started.elapsed();
        if elapsed >= timeout {
            return Ok(Outcome::Timeout);
        }
        let ready = errqueue::wait(fd, timeout - elapsed)?;
        if ready.error {
            // Drain the error queue; several ICMP errors can be pending.
            while let Some(err) = errqueue::recv(fd)? {
                if err.seq != Some(seq) {
                    continue;
                }
                let Some(from) = err.offender else { continue };
                let rtt = started.elapsed();
                let (time_exceeded, unreachable) = if v6 {
                    (ICMP6_TIME_EXCEEDED, ICMP6_DEST_UNREACHABLE)
                } else {
                    (ICMP_TIME_EXCEEDED, ICMP_DEST_UNREACHABLE)
                };
                if err.icmp_type == time_exceeded {
                    return Ok(Outcome::TimeExceeded { from, rtt });
                }
                if err.icmp_type == unreachable {
                    return Ok(Outcome::Unreachable {
                        from,
                        code: err.icmp_code,
                        rtt,
                    });
                }
            }
        }
        if ready.readable {
            match sock.recv_from(&mut buf) {
                Ok((n, from)) => {
                    let rtt = started.elapsed();
                    if let Some(outcome) = classify(&buf[..n], v6, seq, from.ip(), rtt) {
                        return Ok(outcome);
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                // With IP_RECVERR the pending ICMP error is also reported as a
                // socket error (EHOSTUNREACH etc.); the error queue has the details.
                Err(e) if is_icmp_errno(&e) => {}
                Err(e) => return Err(e),
            }
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
pub(crate) fn is_icmp_errno(e: &io::Error) -> bool {
    matches!(
        e.raw_os_error(),
        Some(libc::EHOSTUNREACH | libc::ENETUNREACH | libc::ECONNREFUSED | libc::EPROTO)
    )
}

/// ICMP identifier of the probes that are not part of a flow: ping, the
/// LAN sweep and path MTU. Linux and Android replace it with the socket's
/// own; Darwin sends it as written, and some NATs drop Echo Requests whose
/// identifier is 0 (found behind a provider's IPv4 NAT, docs/probing.md), so
/// it is never 0. One per process, like `ping(8)`'s; replies are still
/// matched by sequence number.
pub(crate) fn echo_id() -> u16 {
    static ID: OnceLock<u16> = OnceLock::new();
    *ID.get_or_init(|| loop {
        let id = random_u16();
        if id != 0 {
            break id;
        }
    })
}

/// A fresh pseudo-random number (start sequence numbers, so two runs that
/// overlap on Darwin, where every ICMP socket sees every reply, stay apart).
pub(crate) fn random_u16() -> u16 {
    use std::hash::{BuildHasher, Hasher};
    // Every RandomState has fresh keys, so this hash differs per call.
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u8(0);
    h.finish() as u16
}

/// Linux / Android also report an ICMP error that arrived for an earlier
/// probe of the socket as the error of the next send, once; that send sends
/// nothing (the details stay in the error queue), so it is retried.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub(crate) fn is_pending_icmp_error(e: &io::Error) -> bool {
    is_icmp_errno(e) || e.raw_os_error() == Some(libc::EMSGSIZE)
}

/// Darwin delivers ICMP errors as messages, never as send errors.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub(crate) fn is_pending_icmp_error(_: &io::Error) -> bool {
    false
}

/// Darwin and others: ICMP errors are delivered to the socket like replies.
#[cfg(not(any(target_os = "linux", target_os = "android", windows)))]
fn wait_reply(
    sock: &UdpSocket,
    v6: bool,
    seq: u16,
    started: Instant,
    timeout: Duration,
) -> io::Result<Outcome> {
    let mut buf = [0u8; 1500];
    loop {
        let elapsed = started.elapsed();
        if elapsed >= timeout {
            return Ok(Outcome::Timeout);
        }
        sock.set_read_timeout(Some(timeout - elapsed))?;
        let (n, from) = match sock.recv_from(&mut buf) {
            Ok(v) => v,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                return Ok(Outcome::Timeout)
            }
            Err(e) => return Err(e),
        };
        let rtt = started.elapsed();
        if let Some(outcome) = classify(&buf[..n], v6, seq, from.ip(), rtt) {
            return Ok(outcome);
        }
    }
}

pub(crate) fn classify(
    buf: &[u8],
    v6: bool,
    seq: u16,
    from: IpAddr,
    rtt: Duration,
) -> Option<Outcome> {
    let kind = if v6 {
        parse_reply_v6(buf, seq)?
    } else {
        parse_reply(buf, seq)?
    };
    Some(match kind {
        ReplyKind::EchoReply => Outcome::EchoReply { from, rtt },
        ReplyKind::TimeExceeded => Outcome::TimeExceeded { from, rtt },
        ReplyKind::Unreachable(code) => Outcome::Unreachable { from, code, rtt },
    })
}

/// Build an ICMPv4 Echo Request with a valid checksum.
/// On Linux the kernel overwrites `id`; on Darwin it is sent as is.
pub fn build_echo_request(id: u16, seq: u16) -> Vec<u8> {
    let mut p = Vec::with_capacity(8 + PAYLOAD.len());
    p.extend_from_slice(&[ICMP_ECHO_REQUEST, 0, 0, 0]);
    p.extend_from_slice(&id.to_be_bytes());
    p.extend_from_slice(&seq.to_be_bytes());
    p.extend_from_slice(PAYLOAD);
    let c = checksum(&p);
    p[2..4].copy_from_slice(&c.to_be_bytes());
    p
}

/// Match a received datagram against our probe sequence number.
///
/// Accepts both Darwin (IPv4 header included) and Linux (bare ICMP) layouts.
/// Identifier is ignored because Linux rewrites it.
pub fn parse_reply(buf: &[u8], seq: u16) -> Option<ReplyKind> {
    let icmp = strip_ipv4_header(buf)?;
    if icmp.len() < 8 {
        return None;
    }
    match icmp[0] {
        ICMP_ECHO_REPLY => {
            (u16::from_be_bytes([icmp[6], icmp[7]]) == seq).then_some(ReplyKind::EchoReply)
        }
        t @ (ICMP_TIME_EXCEEDED | ICMP_DEST_UNREACHABLE) => {
            // Payload: original IPv4 header + first 8 bytes of our Echo Request.
            let inner = strip_ipv4_header(&icmp[8..])?;
            let ours = inner.len() >= 8
                && inner[0] == ICMP_ECHO_REQUEST
                && u16::from_be_bytes([inner[6], inner[7]]) == seq;
            ours.then_some(if t == ICMP_TIME_EXCEEDED {
                ReplyKind::TimeExceeded
            } else {
                ReplyKind::Unreachable(icmp[1])
            })
        }
        _ => None,
    }
}

/// If `buf` starts with an IPv4 header, return what follows it; otherwise `buf`.
pub(crate) fn strip_ipv4_header(buf: &[u8]) -> Option<&[u8]> {
    let first = *buf.first()?;
    if first >> 4 == 4 {
        let ihl = usize::from(first & 0x0f) * 4;
        if ihl < 20 || buf.len() < ihl {
            return None;
        }
        Some(&buf[ihl..])
    } else {
        Some(buf)
    }
}

/// Build an ICMPv6 Echo Request. The checksum is left zero: for ICMPv6
/// sockets the kernel computes it (it covers an IPv6 pseudo-header).
pub fn build_echo_request_v6(id: u16, seq: u16) -> Vec<u8> {
    let mut p = Vec::with_capacity(8 + PAYLOAD.len());
    p.extend_from_slice(&[ICMP6_ECHO_REQUEST, 0, 0, 0]);
    p.extend_from_slice(&id.to_be_bytes());
    p.extend_from_slice(&seq.to_be_bytes());
    p.extend_from_slice(PAYLOAD);
    p
}

/// Match a received ICMPv6 datagram against our probe sequence number.
///
/// ICMPv6 sockets deliver the bare ICMPv6 message; an IPv6 header in front
/// is skipped anyway. Errors carry the original IPv6 header followed by our
/// Echo Request.
pub fn parse_reply_v6(buf: &[u8], seq: u16) -> Option<ReplyKind> {
    let icmp = strip_ipv6_header(buf)?;
    if icmp.len() < 8 {
        return None;
    }
    match icmp[0] {
        ICMP6_ECHO_REPLY => {
            (u16::from_be_bytes([icmp[6], icmp[7]]) == seq).then_some(ReplyKind::EchoReply)
        }
        t @ (ICMP6_TIME_EXCEEDED | ICMP6_DEST_UNREACHABLE) => {
            let inner = &icmp[8..];
            // The embedded header must be IPv6 carrying ICMPv6 directly.
            if inner.len() < IPV6_HEADER_LEN + 8
                || inner[0] >> 4 != 6
                || inner[6] != NEXT_HEADER_ICMPV6
            {
                return None;
            }
            let probe = &inner[IPV6_HEADER_LEN..];
            let ours =
                probe[0] == ICMP6_ECHO_REQUEST && u16::from_be_bytes([probe[6], probe[7]]) == seq;
            ours.then_some(if t == ICMP6_TIME_EXCEEDED {
                ReplyKind::TimeExceeded
            } else {
                ReplyKind::Unreachable(icmp[1])
            })
        }
        _ => None,
    }
}

/// If `buf` starts with an IPv6 header carrying ICMPv6, return what follows.
pub(crate) fn strip_ipv6_header(buf: &[u8]) -> Option<&[u8]> {
    let first = *buf.first()?;
    // No ICMPv6 type we parse has 6 in its high nibble, so this is a header.
    if first >> 4 == 6 {
        if buf.len() < IPV6_HEADER_LEN || buf[6] != NEXT_HEADER_ICMPV6 {
            return None;
        }
        Some(&buf[IPV6_HEADER_LEN..])
    } else {
        Some(buf)
    }
}

/// RFC 1071 Internet checksum.
pub fn checksum(data: &[u8]) -> u16 {
    let mut sum: u32 = data
        .chunks(2)
        .map(|c| u32::from(u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)])))
        .sum();
    while sum >> 16 != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

/// Traceroute settings.
#[derive(Debug, Clone)]
pub struct TraceOptions {
    pub max_hops: u8,
    pub probes_per_hop: u8,
    pub timeout: Duration,
}

impl Default for TraceOptions {
    fn default() -> Self {
        Self {
            max_hops: 30,
            probes_per_hop: 3,
            timeout: Duration::from_secs(1),
        }
    }
}

/// One TTL step of a traceroute.
#[derive(Debug, Clone, PartialEq)]
pub struct Hop {
    pub ttl: u8,
    pub probes: Vec<Outcome>,
}

impl Hop {
    /// Distinct addresses that answered at this TTL (more than one = ECMP/load balancing).
    pub fn responders(&self) -> Vec<IpAddr> {
        let mut out: Vec<IpAddr> = Vec::new();
        for a in self.probes.iter().filter_map(Outcome::from) {
            if !out.contains(&a) {
                out.push(a);
            }
        }
        out
    }

    /// The trace is complete once the target answered or reported unreachable.
    pub fn is_final(&self) -> bool {
        self.probes
            .iter()
            .any(|p| matches!(p, Outcome::EchoReply { .. } | Outcome::Unreachable { .. }))
    }

    /// Share of probes without any answer, in percent.
    pub fn loss_pct(&self) -> f64 {
        if self.probes.is_empty() {
            return 0.0;
        }
        let lost = self.probes.iter().filter(|p| p.rtt().is_none()).count();
        lost as f64 * 100.0 / self.probes.len() as f64
    }

    /// Mean round-trip time of the probes that were answered.
    pub fn avg_rtt(&self) -> Option<Duration> {
        let rtts: Vec<Duration> = self.probes.iter().filter_map(Outcome::rtt).collect();
        (!rtts.is_empty()).then(|| rtts.iter().sum::<Duration>() / rtts.len() as u32)
    }
}

/// Probe one TTL: `probes_per_hop` Echo Requests sent in parallel, with
/// sequence numbers `first_seq`, `first_seq + 1`, … (wrapping).
///
/// Parallel probes keep a silent hop at one timeout instead of N. Callers
/// driving a trace hop by hop (e.g. a UI that can stop between hops) use this
/// directly; [`traceroute`] is the blocking all-in-one variant.
pub fn probe_hop(target: IpAddr, ttl: u8, first_seq: u16, opts: &TraceOptions) -> io::Result<Hop> {
    let seqs: Vec<u16> = (0..opts.probes_per_hop)
        .map(|i| first_seq.wrapping_add(i.into()))
        .collect();
    let probes = std::thread::scope(|s| {
        let handles: Vec<_> = seqs
            .iter()
            .map(|&seq| s.spawn(move || ping(target, seq, Some(ttl.into()), opts.timeout)))
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("probe thread panicked"))
            .collect::<io::Result<Vec<Outcome>>>()
    })?;
    Ok(Hop { ttl, probes })
}

/// [`traceroute`] for an IPv4 target.
pub fn traceroute_v4(target: Ipv4Addr, opts: &TraceOptions) -> io::Result<Vec<Hop>> {
    traceroute(IpAddr::V4(target), opts)
}

/// Classic ICMP traceroute: Echo Requests with TTL (hop limit) 1, 2, 3, …
/// until the target answers or `max_hops` is reached.
pub fn traceroute(target: IpAddr, opts: &TraceOptions) -> io::Result<Vec<Hop>> {
    let mut hops = Vec::new();
    let mut seq: u16 = 1;
    for ttl in 1..=opts.max_hops {
        let hop = probe_hop(target, ttl, seq, opts)?;
        seq = seq.wrapping_add(opts.probes_per_hop.into());
        let done = hop.is_final();
        hops.push(hop);
        if done {
            break;
        }
    }
    Ok(hops)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn echo_id_is_never_zero_and_stays_the_same() {
        // Some NATs drop Echo Requests with identifier 0 (Darwin sends it
        // as written).
        let id = echo_id();
        assert_ne!(id, 0);
        assert_eq!(echo_id(), id);
        let p = build_echo_request(echo_id(), 3);
        assert_eq!(u16::from_be_bytes([p[4], p[5]]), id);
        assert_eq!(checksum(&p), 0);
    }

    fn ipv4_header(proto: u8) -> Vec<u8> {
        let mut h = vec![0u8; 20];
        h[0] = 0x45;
        h[8] = 64;
        h[9] = proto;
        h
    }

    fn icmp_error(t: u8, code: u8, seq: u16) -> Vec<u8> {
        let mut p = ipv4_header(1); // outer IP (Darwin layout)
        p.extend_from_slice(&[t, code, 0, 0, 0, 0, 0, 0]);
        p.extend(ipv4_header(1)); // original IP header
        p.extend_from_slice(&build_echo_request(1, seq)[..8]);
        p
    }

    #[test]
    fn echo_request_checksum_verifies() {
        let p = build_echo_request(0x1234, 7);
        assert_eq!(p[0], ICMP_ECHO_REQUEST);
        assert_eq!(checksum(&p), 0, "checksum over a valid packet must be zero");
    }

    #[test]
    fn parses_linux_echo_reply() {
        let mut p = build_echo_request(99, 42);
        p[0] = ICMP_ECHO_REPLY;
        assert_eq!(parse_reply(&p, 42), Some(ReplyKind::EchoReply));
        assert_eq!(parse_reply(&p, 43), None);
    }

    #[test]
    fn parses_darwin_echo_reply_with_ip_header() {
        let mut p = ipv4_header(1);
        let mut icmp = build_echo_request(1, 5);
        icmp[0] = ICMP_ECHO_REPLY;
        p.extend(icmp);
        assert_eq!(parse_reply(&p, 5), Some(ReplyKind::EchoReply));
    }

    #[test]
    fn parses_time_exceeded_with_embedded_probe() {
        let p = icmp_error(ICMP_TIME_EXCEEDED, 0, 9);
        assert_eq!(parse_reply(&p, 9), Some(ReplyKind::TimeExceeded));
        assert_eq!(parse_reply(&p, 10), None);
    }

    #[test]
    fn parses_unreachable_with_code() {
        let p = icmp_error(ICMP_DEST_UNREACHABLE, 1, 4);
        assert_eq!(parse_reply(&p, 4), Some(ReplyKind::Unreachable(1)));
    }

    #[test]
    fn rejects_garbage() {
        assert_eq!(parse_reply(&[], 1), None);
        assert_eq!(parse_reply(&[0x45, 0, 0], 1), None);
        assert_eq!(parse_reply(&[3, 3, 0, 0, 0, 0, 0, 1], 1), None);
    }

    fn ipv6_header() -> Vec<u8> {
        let mut h = vec![0u8; IPV6_HEADER_LEN];
        h[0] = 0x60;
        h[6] = NEXT_HEADER_ICMPV6;
        h[7] = 64;
        h
    }

    fn icmp6_error(t: u8, code: u8, seq: u16) -> Vec<u8> {
        let mut p = vec![t, code, 0, 0, 0, 0, 0, 0];
        p.extend(ipv6_header());
        p.extend_from_slice(&build_echo_request_v6(1, seq));
        p
    }

    #[test]
    fn echo_request_v6_layout() {
        let p = build_echo_request_v6(0x1234, 7);
        assert_eq!(p[0], ICMP6_ECHO_REQUEST);
        assert_eq!(&p[2..4], &[0, 0], "kernel fills the ICMPv6 checksum");
        assert_eq!(&p[6..8], &7u16.to_be_bytes());
    }

    #[test]
    fn parses_v6_echo_reply() {
        let mut p = build_echo_request_v6(99, 42);
        p[0] = ICMP6_ECHO_REPLY;
        assert_eq!(parse_reply_v6(&p, 42), Some(ReplyKind::EchoReply));
        assert_eq!(parse_reply_v6(&p, 43), None);
        // An IPv4 echo reply is not an ICMPv6 one.
        assert_eq!(parse_reply_v6(&build_echo_request(1, 42), 42), None);
    }

    #[test]
    fn parses_v6_echo_reply_behind_ipv6_header() {
        let mut p = ipv6_header();
        let mut icmp = build_echo_request_v6(1, 5);
        icmp[0] = ICMP6_ECHO_REPLY;
        p.extend(icmp);
        assert_eq!(parse_reply_v6(&p, 5), Some(ReplyKind::EchoReply));
    }

    #[test]
    fn parses_v6_time_exceeded_and_unreachable() {
        let p = icmp6_error(ICMP6_TIME_EXCEEDED, 0, 9);
        assert_eq!(parse_reply_v6(&p, 9), Some(ReplyKind::TimeExceeded));
        assert_eq!(parse_reply_v6(&p, 10), None);
        let p = icmp6_error(ICMP6_DEST_UNREACHABLE, 4, 3);
        assert_eq!(parse_reply_v6(&p, 3), Some(ReplyKind::Unreachable(4)));
    }

    #[test]
    fn rejects_v6_error_without_our_probe() {
        let mut p = icmp6_error(ICMP6_TIME_EXCEEDED, 0, 9);
        p[8 + 6] = 17; // embedded packet is UDP, not ICMPv6
        assert_eq!(parse_reply_v6(&p, 9), None);
        assert_eq!(parse_reply_v6(&p[..20], 9), None);
        assert_eq!(parse_reply_v6(&[], 9), None);
    }

    #[test]
    fn hop_responders_dedup() {
        let a: IpAddr = "10.0.0.1".parse().unwrap();
        let b: IpAddr = "10.0.0.2".parse().unwrap();
        let rtt = Duration::from_millis(1);
        let hop = Hop {
            ttl: 1,
            probes: vec![
                Outcome::TimeExceeded { from: a, rtt },
                Outcome::Timeout,
                Outcome::TimeExceeded { from: b, rtt },
                Outcome::TimeExceeded { from: a, rtt },
            ],
        };
        assert_eq!(hop.responders(), vec![a, b]);
        assert!(!hop.is_final());
        assert!((hop.loss_pct() - 25.0).abs() < 1e-9);
        assert_eq!(hop.avg_rtt(), Some(rtt));
    }

    #[test]
    fn hop_without_answers() {
        let hop = Hop {
            ttl: 5,
            probes: vec![Outcome::Timeout, Outcome::Timeout],
        };
        assert!(hop.responders().is_empty());
        assert_eq!(hop.loss_pct(), 100.0);
        assert_eq!(hop.avg_rtt(), None);
        assert!(!hop.is_final());
    }

    /// Live check against IPv6 loopback. Skipped where IPv6 or ping sockets
    /// are unavailable (containers without IPv6, restrictive ping range).
    #[test]
    fn live_ping_loopback_v6() {
        match ping(
            IpAddr::V6(std::net::Ipv6Addr::LOCALHOST),
            1,
            None,
            Duration::from_secs(2),
        ) {
            Ok(Outcome::EchoReply { rtt, .. }) => assert!(rtt < Duration::from_secs(2)),
            Ok(other) => panic!("unexpected outcome: {other:?}"),
            Err(e) => eprintln!("skipping: IPv6 ping not available here ({e})"),
        }
    }

    /// Live check against loopback. Skipped where ping sockets are not
    /// allowed (e.g. Linux with a restrictive `net.ipv4.ping_group_range`).
    #[test]
    fn live_ping_loopback() {
        match ping_v4(Ipv4Addr::LOCALHOST, 1, None, Duration::from_secs(2)) {
            Ok(Outcome::EchoReply { rtt, .. }) => assert!(rtt < Duration::from_secs(2)),
            Ok(other) => panic!("unexpected outcome: {other:?}"),
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                eprintln!("skipping: ping sockets not permitted here ({e})");
            }
            Err(e) => panic!("ping failed: {e}"),
        }
    }
}
