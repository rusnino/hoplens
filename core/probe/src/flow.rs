//! Flow-controlled probes: Paris traceroute and multipath (ECMP) discovery.
//!
//! Per-flow load balancers hash header fields to pick a path. For ICMP many
//! hash the first four bytes of the ICMP header (type, code, checksum), some
//! the identifier as well. A *flow* here fixes both:
//!
//! - the ICMP identifier is the flow id (Linux / Android: the ping socket is
//!   bound to that "port", which the kernel uses as identifier; Darwin: it is
//!   written into the header);
//! - a compensation word after the payload marker (`!seq`) keeps the
//!   checksum constant while the sequence number changes, because
//!   `seq + !seq` is the same in ones'-complement arithmetic for every `seq`.
//!
//! Probes of one flow follow one path (Paris traceroute: no false links
//! between routers of different paths). Probes of different flows spread over
//! the load-balanced paths, and enough of them reveal every router of a hop
//! with known confidence (the Multipath Detection Algorithm's stopping rule).
//!
//! The same flows can be UDP datagrams on Linux and Android (the `udp`
//! module): the flow id is then the source port. Dublin traceroute's NAT
//! detection (from the IP ID of quoted packets) needs raw sockets and is not
//! possible in a mobile app. See docs/probing.md.
//!
//! Windows sends Echo Requests only through the IP Helper API, which picks
//! identifier and sequence number itself: no flow can be fixed there
//! ([`paris_flows`] is false). The same calls still probe every TTL, as a
//! classic ICMP traceroute.

use std::collections::BTreeMap;
use std::io;
use std::net::IpAddr;
#[cfg(not(windows))]
use std::net::{SocketAddr, UdpSocket};
use std::sync::Mutex;
use std::time::Duration;
#[cfg(not(windows))]
use std::time::Instant;

use crate::{checksum, Hop, Outcome, ICMP6_ECHO_REQUEST, ICMP_ECHO_REQUEST, PAYLOAD};
#[cfg(not(windows))]
use crate::{classify, open_socket};

/// Probes of one flow keep one identifier and checksum, so per-flow load
/// balancers keep them on one path (Paris traceroute). False on Windows,
/// where the system picks identifier and sequence number: its traces are
/// classic ICMP traceroutes.
pub const fn paris_flows() -> bool {
    !cfg!(windows)
}

/// A load-balancing flow; probes with the same id take the same path through
/// per-flow load balancers. Prefer ids in 32768..=60999 (the usual ephemeral
/// range): Linux checks binding a ping socket outside it against the security
/// policy, which may refuse it (the probes then still share one identifier,
/// just not this one).
pub type FlowId = u16;

/// Probes needed per hop to see every next-hop router with 95 % confidence,
/// once `k` routers have been seen (index `k - 1`); from the Multipath
/// Detection Algorithm (Veitch et al., "Failure control in multipath route
/// tracing", 2009).
const MDA_95: [u16; 16] = [
    6, 11, 16, 21, 27, 33, 38, 44, 51, 57, 63, 70, 76, 83, 90, 96,
];

/// Probes to send at a hop where `seen` distinct routers answered so far.
pub fn mda_probes_needed(seen: usize) -> u16 {
    MDA_95[seen.clamp(1, MDA_95.len()) - 1]
}

/// Echo Request for `flow`: identifier = flow, payload = marker + `!seq`, so
/// every probe of the flow has the same checksum.
pub fn build_flow_echo_request(v6: bool, flow: FlowId, seq: u16) -> Vec<u8> {
    let mut p = Vec::with_capacity(8 + PAYLOAD.len() + 2);
    p.extend_from_slice(&[
        if v6 {
            ICMP6_ECHO_REQUEST
        } else {
            ICMP_ECHO_REQUEST
        },
        0,
        0,
        0,
    ]);
    p.extend_from_slice(&flow.to_be_bytes());
    p.extend_from_slice(&seq.to_be_bytes());
    p.extend_from_slice(PAYLOAD);
    p.extend_from_slice(&(!seq).to_be_bytes());
    if !v6 {
        // ICMPv6 sockets fill the checksum themselves (pseudo-header).
        let c = checksum(&p);
        p[2..4].copy_from_slice(&c.to_be_bytes());
    }
    p
}

/// What a traceroute's probes are.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TraceProtocol {
    /// ICMP Echo Requests (every platform).
    #[default]
    Icmp,
    /// UDP datagrams to [`crate::UDP_TRACE_PORT`], the flow id as source
    /// port (Linux and Android: [`crate::udp_trace_supported`]).
    Udp,
}

/// Probe one TTL with one Echo Request per entry of `flows`, in parallel;
/// probe `i` has sequence number `first_seq + i`. Probes sharing a flow share
/// a socket. `flows = [f; 3]` is a Paris traceroute hop.
pub fn probe_hop_flows(
    target: IpAddr,
    ttl: u8,
    first_seq: u16,
    flows: &[FlowId],
    timeout: Duration,
) -> io::Result<Hop> {
    probe_hop_flows_with(TraceProtocol::Icmp, target, ttl, first_seq, flows, timeout)
}

/// [`probe_hop_flows`] with ICMP or UDP probes.
pub fn probe_hop_flows_with(
    protocol: TraceProtocol,
    target: IpAddr,
    ttl: u8,
    first_seq: u16,
    flows: &[FlowId],
    timeout: Duration,
) -> io::Result<Hop> {
    let mut by_flow: BTreeMap<FlowId, Vec<(usize, u16)>> = BTreeMap::new();
    for (i, &flow) in flows.iter().enumerate() {
        by_flow
            .entry(flow)
            .or_default()
            .push((i, first_seq.wrapping_add(i as u16)));
    }
    let mut probes = vec![Outcome::Timeout; flows.len()];
    let results = std::thread::scope(|s| {
        let handles: Vec<_> = by_flow
            .iter()
            .map(|(&flow, probes)| {
                s.spawn(move || {
                    let seqs: Vec<u16> = probes.iter().map(|&(_, seq)| seq).collect();
                    match protocol {
                        TraceProtocol::Icmp => probe_flow(target, ttl, flow, &seqs, timeout),
                        TraceProtocol::Udp => {
                            let _hold = Hold::new(flow);
                            crate::udp::probe_flow(target, ttl, flow, &seqs, timeout)
                        }
                    }
                    .map(|outcomes| (probes.clone(), outcomes))
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("probe thread panicked"))
            .collect::<io::Result<Vec<_>>>()
    })?;
    for (indices, outcomes) in results {
        for ((i, _), outcome) in indices.into_iter().zip(outcomes) {
            probes[i] = outcome;
        }
    }
    Ok(Hop { ttl, probes })
}

/// Multipath discovery settings.
#[derive(Debug, Clone)]
pub struct MultipathOptions {
    /// Upper bound on probes (flows) per hop.
    pub max_flows: u16,
    /// Probes sent at once; batches pace the probes for routers that
    /// rate-limit ICMP errors.
    pub batch: u16,
    pub timeout: Duration,
    pub protocol: TraceProtocol,
}

impl Default for MultipathOptions {
    fn default() -> Self {
        Self {
            max_flows: 32,
            batch: 8,
            timeout: Duration::from_secs(1),
            protocol: TraceProtocol::Icmp,
        }
    }
}

/// One probe of a multipath hop.
#[derive(Debug, Clone, PartialEq)]
pub struct FlowProbe {
    pub flow: FlowId,
    pub seq: u16,
    pub outcome: Outcome,
}

/// One TTL of a multipath trace.
#[derive(Debug, Clone, PartialEq)]
pub struct MultipathHop {
    pub ttl: u8,
    /// One probe per flow, in the order sent.
    pub probes: Vec<FlowProbe>,
}

/// A router (or the target) that answered at a multipath hop.
#[derive(Debug, Clone, PartialEq)]
pub struct PathRouter {
    pub address: IpAddr,
    /// Flows whose probe it answered. A flow seen at two consecutive hops
    /// links their routers.
    pub flows: Vec<FlowId>,
    /// Mean round-trip time of those probes.
    pub avg_rtt: Duration,
}

impl MultipathHop {
    /// Routers that answered, in the order of their first answer.
    pub fn routers(&self) -> Vec<PathRouter> {
        let mut out: Vec<(PathRouter, Duration)> = Vec::new();
        for p in &self.probes {
            let (Some(address), Some(rtt)) = (p.outcome.from(), p.outcome.rtt()) else {
                continue;
            };
            match out.iter_mut().find(|(r, _)| r.address == address) {
                Some((r, total)) => {
                    r.flows.push(p.flow);
                    *total += rtt;
                }
                None => out.push((
                    PathRouter {
                        address,
                        flows: vec![p.flow],
                        avg_rtt: Duration::ZERO,
                    },
                    rtt,
                )),
            }
        }
        out.into_iter()
            .map(|(mut r, total)| {
                r.avg_rtt = total / r.flows.len() as u32;
                r
            })
            .collect()
    }

    /// Probes without any answer.
    pub fn lost(&self) -> usize {
        self.probes
            .iter()
            .filter(|p| p.outcome == Outcome::Timeout)
            .count()
    }

    /// The trace is complete: some flow reached the target (or an unreachable
    /// report) and no flow still expired at a router on the way (paths of
    /// different length need another TTL).
    pub fn is_final(&self) -> bool {
        let mut done = false;
        for p in &self.probes {
            match p.outcome {
                Outcome::TimeExceeded { .. } => return false,
                Outcome::EchoReply { .. } | Outcome::Unreachable { .. } => done = true,
                Outcome::Timeout => {}
            }
        }
        done
    }
}

/// Probe one TTL with flows `flow_base`, `flow_base + 1`, … until the MDA
/// stopping rule is met for the routers seen (or `max_flows`). Using the same
/// flow ids at every TTL keeps each flow on one path, so consecutive hops can
/// be linked flow by flow. Sequence numbers are `first_seq + i`.
pub fn probe_hop_multipath(
    target: IpAddr,
    ttl: u8,
    first_seq: u16,
    flow_base: FlowId,
    opts: &MultipathOptions,
) -> io::Result<MultipathHop> {
    let mut out: Vec<FlowProbe> = Vec::new();
    loop {
        let seen = distinct_responders(&out);
        let needed = mda_probes_needed(seen).min(opts.max_flows.max(1));
        let sent = out.len() as u16;
        if sent >= needed {
            return Ok(MultipathHop { ttl, probes: out });
        }
        let n = (needed - sent).min(opts.batch.max(1));
        let flows: Vec<FlowId> = (sent..sent + n)
            .map(|i| flow_base.wrapping_add(i))
            .collect();
        let seq = first_seq.wrapping_add(sent);
        let hop = probe_hop_flows_with(opts.protocol, target, ttl, seq, &flows, opts.timeout)?;
        for (i, (flow, outcome)) in flows.into_iter().zip(hop.probes).enumerate() {
            out.push(FlowProbe {
                flow,
                seq: seq.wrapping_add(i as u16),
                outcome,
            });
        }
    }
}

fn distinct_responders(probes: &[FlowProbe]) -> usize {
    let mut seen: Vec<IpAddr> = Vec::new();
    for a in probes.iter().filter_map(|p| p.outcome.from()) {
        if !seen.contains(&a) {
            seen.push(a);
        }
    }
    seen.len()
}

/// A socket whose probes all carry `flow`'s identifier.
#[cfg(not(windows))]
fn open_flow_socket(v6: bool, ttl: Option<u8>, flow: FlowId) -> io::Result<UdpSocket> {
    let socket = open_socket(v6, ttl.map(u32::from))?;
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        // The kernel uses the bound "port" as ICMP identifier. If another
        // ping socket holds it (or the security policy refuses the bind),
        // the socket gets an ephemeral identifier on the first send: the
        // probes of this flow still share it.
        let any = if v6 {
            IpAddr::V6(std::net::Ipv6Addr::UNSPECIFIED)
        } else {
            IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED)
        };
        let _ = socket.bind(&SocketAddr::new(any, flow).into());
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    let _ = flow; // written into each probe's header instead
    Ok(socket.into())
}

/// Flow ids held by this app's open flow sockets, with how many hold each.
///
/// Linux lets a second ping socket bind an id another one holds (both then
/// send it, so the path does not change), but delivers the replies to the
/// newest socket only: the older one loses them. A path monitor (one socket
/// for its whole session) would see false loss while a traceroute probed
/// with its id. New flows avoid the ids held here; other apps' sockets are
/// out of reach, and with 28 232 ids a clash with one is rare.
static HELD: Mutex<BTreeMap<FlowId, usize>> = Mutex::new(BTreeMap::new());

/// An id held while a socket that carries it is open.
struct Hold(FlowId);

impl Hold {
    fn new(flow: FlowId) -> Self {
        *held().entry(flow).or_default() += 1;
        Self(flow)
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        let mut h = held();
        if let Some(n) = h.get_mut(&self.0) {
            *n -= 1;
            if *n == 0 {
                h.remove(&self.0);
            }
        }
    }
}

fn held() -> std::sync::MutexGuard<'static, BTreeMap<FlowId, usize>> {
    HELD.lock().unwrap_or_else(|e| e.into_inner())
}

/// Flow ids this app's open sockets carry right now.
pub fn flows_in_use() -> Vec<FlowId> {
    held().keys().copied().collect()
}

/// A random flow id in the usual ephemeral range (32768..=60999), where
/// binding a ping socket is never checked against a security policy, and
/// one no open socket of this app holds.
pub fn random_flow() -> FlowId {
    random_flow_block(1)
}

/// The first of `width` consecutive flow ids (all-paths traces use a block)
/// in the ephemeral range, none of them held by an open socket of this app.
pub fn random_flow_block(width: u16) -> FlowId {
    const FIRST: u32 = 32768;
    const LAST: u32 = 60999;
    let width = u32::from(width.clamp(1, 1024));
    let starts = LAST - FIRST + 2 - width; // bases whose block fits
    let mut base = FIRST;
    for _ in 0..64 {
        base = FIRST + (random_u64() % u64::from(starts)) as u32;
        let h = held();
        if h.range(base as FlowId..(base + width) as FlowId)
            .next()
            .is_none()
        {
            break;
        }
    }
    base as FlowId
}

fn random_u64() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    // Every RandomState has fresh keys, so this hash differs per call.
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    h.write_u128(now.as_nanos());
    h.finish()
}

/// One flow along a whole path, kept for a session: a single socket sends
/// every probe, at every TTL, with the same identifier and checksum, so
/// per-flow load balancers keep them all on one path (Paris traceroute,
/// applied to monitoring). Because the socket stays open, the identifier
/// cannot change between rounds even when [`FlowId`]'s bind failed and the
/// kernel picked one.
pub struct PathFlow {
    #[cfg(not(windows))]
    sock: UdpSocket,
    target: IpAddr,
    flow: FlowId,
    _hold: Hold,
}

impl PathFlow {
    pub fn open(target: IpAddr, flow: FlowId) -> io::Result<Self> {
        Ok(Self {
            #[cfg(not(windows))]
            sock: open_flow_socket(target.is_ipv6(), None, flow)?,
            target,
            flow,
            _hold: Hold::new(flow),
        })
    }

    /// The ICMP identifier the probes carry: the flow id, or on Linux and
    /// Android the one the kernel chose when the bind failed (known once a
    /// probe was sent).
    pub fn identifier(&self) -> FlowId {
        #[cfg(any(target_os = "linux", target_os = "android"))]
        if let Ok(a) = self.sock.local_addr() {
            if a.port() != 0 {
                return a.port();
            }
        }
        self.flow
    }

    /// Probe each TTL of `ttls` once, in parallel; probe `i` has sequence
    /// number `first_seq + i`. Outcomes in the order of `ttls`.
    #[cfg(windows)]
    pub fn probe(
        &self,
        ttls: &[u8],
        first_seq: u16,
        timeout: Duration,
    ) -> io::Result<Vec<Outcome>> {
        let _ = first_seq;
        let target = self.target;
        echo_all(ttls.iter().map(|&ttl| (target, ttl)), timeout)
    }

    /// Probe each TTL of `ttls` once, in parallel; probe `i` has sequence
    /// number `first_seq + i`. Outcomes in the order of `ttls`.
    #[cfg(not(windows))]
    pub fn probe(
        &self,
        ttls: &[u8],
        first_seq: u16,
        timeout: Duration,
    ) -> io::Result<Vec<Outcome>> {
        let v6 = self.target.is_ipv6();
        let to = SocketAddr::new(self.target, 0);
        let sock = socket2::SockRef::from(&self.sock);
        let seqs: Vec<u16> = (0..ttls.len())
            .map(|i| first_seq.wrapping_add(i as u16))
            .collect();
        let started = Instant::now();
        for (&ttl, &seq) in ttls.iter().zip(&seqs) {
            // The TTL is read at send time, so one socket serves every hop.
            if v6 {
                sock.set_unicast_hops_v6(ttl.into())?;
            } else {
                sock.set_ttl_v4(ttl.into())?;
            }
            send(&self.sock, &build_flow_echo_request(v6, self.flow, seq), to)?;
        }
        wait_all(&self.sock, v6, &seqs, started, timeout)
    }
}

/// Windows: one API call per (target, TTL), all in parallel; outcomes in
/// order.
#[cfg(windows)]
fn echo_all(
    probes: impl Iterator<Item = (IpAddr, u8)>,
    timeout: Duration,
) -> io::Result<Vec<Outcome>> {
    let probes: Vec<(IpAddr, u8)> = probes.collect();
    std::thread::scope(|s| {
        let handles: Vec<_> = probes
            .iter()
            .map(|&(target, ttl)| {
                s.spawn(move || {
                    crate::windows::echo(target, Some(ttl.into()), timeout, PAYLOAD, false)
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("probe thread panicked"))
            .collect()
    })
}

/// Windows: the probes of one "flow" as independent API calls (no flow can
/// be fixed there).
#[cfg(windows)]
fn probe_flow(
    target: IpAddr,
    ttl: u8,
    flow: FlowId,
    seqs: &[u16],
    timeout: Duration,
) -> io::Result<Vec<Outcome>> {
    let _hold = Hold::new(flow);
    echo_all(seqs.iter().map(|_| (target, ttl)), timeout)
}

/// Send the probes of one flow from one socket and collect their outcomes,
/// in the order of `seqs`.
#[cfg(not(windows))]
fn probe_flow(
    target: IpAddr,
    ttl: u8,
    flow: FlowId,
    seqs: &[u16],
    timeout: Duration,
) -> io::Result<Vec<Outcome>> {
    let v6 = target.is_ipv6();
    let sock = open_flow_socket(v6, Some(ttl), flow)?;
    let _hold = Hold::new(flow);
    let started = Instant::now();
    let to = SocketAddr::new(target, 0);
    for &seq in seqs {
        send(&sock, &build_flow_echo_request(v6, flow, seq), to)?;
    }
    wait_all(&sock, v6, seqs, started, timeout)
}

/// Send one probe; a send that only reported an earlier probe's ICMP error
/// is repeated.
#[cfg(not(windows))]
fn send(sock: &UdpSocket, packet: &[u8], to: SocketAddr) -> io::Result<()> {
    let mut retries = 0;
    loop {
        match sock.send_to(packet, to) {
            Ok(_) => return Ok(()),
            Err(e) if crate::is_pending_icmp_error(&e) && retries < 8 => retries += 1,
            Err(e) => return Err(e),
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn wait_all(
    sock: &UdpSocket,
    v6: bool,
    seqs: &[u16],
    started: Instant,
    timeout: Duration,
) -> io::Result<Vec<Outcome>> {
    use crate::errqueue;
    use std::os::fd::AsRawFd;
    let fd = sock.as_raw_fd();
    let mut out = vec![Outcome::Timeout; seqs.len()];
    let mut pending = seqs.len();
    let mut buf = [0u8; 1500];
    let (time_exceeded, unreachable) = if v6 {
        (crate::ICMP6_TIME_EXCEEDED, crate::ICMP6_DEST_UNREACHABLE)
    } else {
        (crate::ICMP_TIME_EXCEEDED, crate::ICMP_DEST_UNREACHABLE)
    };
    while pending > 0 {
        let elapsed = started.elapsed();
        if elapsed >= timeout {
            break;
        }
        let ready = errqueue::wait(fd, timeout - elapsed)?;
        if ready.error {
            while let Some(err) = errqueue::recv(fd)? {
                let (Some(seq), Some(from)) = (err.seq, err.offender) else {
                    continue;
                };
                let Some(i) = slot(seqs, &out, seq) else {
                    continue;
                };
                let rtt = started.elapsed();
                out[i] = if err.icmp_type == time_exceeded {
                    Outcome::TimeExceeded { from, rtt }
                } else if err.icmp_type == unreachable {
                    Outcome::Unreachable {
                        from,
                        code: err.icmp_code,
                        rtt,
                    }
                } else {
                    continue;
                };
                pending -= 1;
            }
        }
        if ready.readable {
            match sock.recv_from(&mut buf) {
                Ok((n, from)) => record(&buf[..n], v6, seqs, &mut out, &mut pending, from, started),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(e) if crate::is_icmp_errno(&e) => {}
                Err(e) => return Err(e),
            }
        }
    }
    Ok(out)
}

#[cfg(not(any(target_os = "linux", target_os = "android", windows)))]
fn wait_all(
    sock: &UdpSocket,
    v6: bool,
    seqs: &[u16],
    started: Instant,
    timeout: Duration,
) -> io::Result<Vec<Outcome>> {
    let mut out = vec![Outcome::Timeout; seqs.len()];
    let mut pending = seqs.len();
    let mut buf = [0u8; 1500];
    while pending > 0 {
        let elapsed = started.elapsed();
        if elapsed >= timeout {
            break;
        }
        sock.set_read_timeout(Some(timeout - elapsed))?;
        match sock.recv_from(&mut buf) {
            Ok((n, from)) => record(&buf[..n], v6, seqs, &mut out, &mut pending, from, started),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                break
            }
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

/// Index of the still-unanswered probe with sequence number `seq`.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn slot(seqs: &[u16], out: &[Outcome], seq: u16) -> Option<usize> {
    seqs.iter()
        .enumerate()
        .find(|&(i, &s)| s == seq && out[i] == Outcome::Timeout)
        .map(|(i, _)| i)
}

#[cfg(not(windows))]
fn record(
    buf: &[u8],
    v6: bool,
    seqs: &[u16],
    out: &mut [Outcome],
    pending: &mut usize,
    from: SocketAddr,
    started: Instant,
) {
    for (i, &seq) in seqs.iter().enumerate() {
        if out[i] != Outcome::Timeout {
            continue;
        }
        if let Some(outcome) = classify(buf, v6, seq, from.ip(), started.elapsed()) {
            out[i] = outcome;
            *pending -= 1;
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_flows_avoid_the_ids_open_sockets_hold() {
        // A block held like an all-paths trace's sockets hold it.
        let holds: Vec<Hold> = (40_000..40_032).map(Hold::new).collect();
        let second = Hold::new(40_005); // two sockets on one id
        assert!(flows_in_use().contains(&40_031));
        for _ in 0..300 {
            let f = random_flow();
            assert!((32768..=60999).contains(&f));
            assert!(!(40_000..40_032).contains(&f), "{f}");
            let b = random_flow_block(32);
            assert!(u32::from(b) + 31 <= 60999, "{b}");
            assert!(
                !(u32::from(b)..u32::from(b) + 32).any(|x| (40_000..40_032).contains(&x)),
                "{b}"
            );
        }
        drop(holds);
        // One socket still holds 40005; the rest are free again.
        assert!(flows_in_use().contains(&40_005));
        assert!(!flows_in_use().contains(&40_006));
        drop(second);
        assert!(!flows_in_use().contains(&40_005));
    }

    #[test]
    fn a_flow_keeps_identifier_and_checksum() {
        let a = build_flow_echo_request(false, 0x4242, 1);
        let b = build_flow_echo_request(false, 0x4242, 777);
        assert_eq!(a[4..6], b[4..6], "identifier");
        assert_eq!(a[2..4], b[2..4], "checksum");
        assert_ne!(a[6..8], b[6..8], "sequence differs");
        assert_eq!(checksum(&a), 0, "valid checksum");
        let other = build_flow_echo_request(false, 0x4243, 1);
        assert_ne!(a[2..4], other[2..4], "another flow hashes differently");
    }

    #[test]
    fn checksum_constant_over_all_sequence_numbers() {
        let first = build_flow_echo_request(false, 7, 0);
        for seq in (0..=u16::MAX).step_by(97) {
            let p = build_flow_echo_request(false, 7, seq);
            assert_eq!(p[2..4], first[2..4], "seq {seq}");
        }
    }

    #[test]
    fn replies_are_still_matched_by_sequence() {
        let p = build_flow_echo_request(true, 9, 4321);
        assert_eq!(p[0], ICMP6_ECHO_REQUEST);
        assert_eq!(u16::from_be_bytes([p[6], p[7]]), 4321);
        assert_eq!(&p[8..8 + PAYLOAD.len()], PAYLOAD, "marker kept");
    }

    fn probe(flow: FlowId, outcome: Outcome) -> FlowProbe {
        FlowProbe {
            flow,
            seq: flow,
            outcome,
        }
    }

    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }

    #[test]
    fn routers_count_flows_in_order_of_first_answer() {
        let a: IpAddr = "10.0.0.1".parse().unwrap();
        let b: IpAddr = "10.0.0.2".parse().unwrap();
        let hop = MultipathHop {
            ttl: 2,
            probes: vec![
                probe(
                    1,
                    Outcome::TimeExceeded {
                        from: b,
                        rtt: ms(4),
                    },
                ),
                probe(
                    2,
                    Outcome::TimeExceeded {
                        from: a,
                        rtt: ms(2),
                    },
                ),
                probe(3, Outcome::Timeout),
                probe(
                    4,
                    Outcome::TimeExceeded {
                        from: b,
                        rtt: ms(6),
                    },
                ),
            ],
        };
        let routers = hop.routers();
        assert_eq!(routers.len(), 2);
        assert_eq!((routers[0].address, &routers[0].flows), (b, &vec![1, 4]));
        assert_eq!(routers[0].avg_rtt, ms(5));
        assert_eq!((routers[1].address, &routers[1].flows), (a, &vec![2]));
        assert_eq!(hop.lost(), 1);
        assert!(!hop.is_final());
    }

    #[test]
    fn final_only_when_no_flow_expires_on_the_way() {
        let t: IpAddr = "192.0.2.9".parse().unwrap();
        let r: IpAddr = "10.0.0.1".parse().unwrap();
        let reply = Outcome::EchoReply {
            from: t,
            rtt: ms(9),
        };
        let longer = MultipathHop {
            ttl: 5,
            probes: vec![
                probe(1, reply.clone()),
                probe(
                    2,
                    Outcome::TimeExceeded {
                        from: r,
                        rtt: ms(8),
                    },
                ),
            ],
        };
        assert!(!longer.is_final(), "one path is a hop longer");
        let done = MultipathHop {
            ttl: 6,
            probes: vec![probe(1, reply.clone()), probe(2, Outcome::Timeout)],
        };
        assert!(done.is_final());
        let silent = MultipathHop {
            ttl: 7,
            probes: vec![probe(1, Outcome::Timeout)],
        };
        assert!(!silent.is_final());
    }

    #[test]
    fn stopping_rule() {
        assert_eq!(mda_probes_needed(0), 6);
        assert_eq!(mda_probes_needed(1), 6);
        assert_eq!(mda_probes_needed(2), 11);
        assert_eq!(mda_probes_needed(5), 27);
        assert_eq!(mda_probes_needed(40), 96);
    }
}
