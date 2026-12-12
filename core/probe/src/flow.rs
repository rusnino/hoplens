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
//! Dublin traceroute (UDP flows, NAT detection from the IP ID) needs raw
//! sockets and is not possible in a mobile app. See docs/probing.md.

use std::collections::BTreeMap;
use std::io;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use crate::{
    checksum, classify, open_socket, Hop, Outcome, ICMP6_ECHO_REQUEST, ICMP_ECHO_REQUEST, PAYLOAD,
};

/// A load-balancing flow; probes with the same id take the same path through
/// per-flow load balancers.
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
                    probe_flow(target, ttl, flow, &seqs, timeout)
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
}

impl Default for MultipathOptions {
    fn default() -> Self {
        Self {
            max_flows: 32,
            batch: 8,
            timeout: Duration::from_secs(1),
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
) -> io::Result<Vec<FlowProbe>> {
    let mut out: Vec<FlowProbe> = Vec::new();
    loop {
        let seen = distinct_responders(&out);
        let needed = mda_probes_needed(seen).min(opts.max_flows.max(1));
        let sent = out.len() as u16;
        if sent >= needed {
            return Ok(out);
        }
        let n = (needed - sent).min(opts.batch.max(1));
        let flows: Vec<FlowId> = (sent..sent + n)
            .map(|i| flow_base.wrapping_add(i))
            .collect();
        let seq = first_seq.wrapping_add(sent);
        let hop = probe_hop_flows(target, ttl, seq, &flows, opts.timeout)?;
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

/// Send the probes of one flow from one socket and collect their outcomes,
/// in the order of `seqs`.
fn probe_flow(
    target: IpAddr,
    ttl: u8,
    flow: FlowId,
    seqs: &[u16],
    timeout: Duration,
) -> io::Result<Vec<Outcome>> {
    let v6 = target.is_ipv6();
    let socket = open_socket(v6, Some(ttl.into()))?;
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        // The kernel uses the bound "port" as ICMP identifier. If another
        // ping socket holds it, probe with an ephemeral one instead.
        let any = if v6 {
            IpAddr::V6(std::net::Ipv6Addr::UNSPECIFIED)
        } else {
            IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED)
        };
        match socket.bind(&SocketAddr::new(any, flow).into()) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AddrInUse => {}
            Err(e) => return Err(e),
        }
    }
    let sock: UdpSocket = socket.into();
    let started = Instant::now();
    let to = SocketAddr::new(target, 0);
    for &seq in seqs {
        send(&sock, &build_flow_echo_request(v6, flow, seq), to)?;
    }
    wait_all(&sock, v6, seqs, started, timeout)
}

/// Linux / Android report an ICMP error that arrived for an earlier probe of
/// the socket (it stays in the error queue for `wait_all`) on the next send,
/// which then fails without sending: send again.
fn send(sock: &UdpSocket, packet: &[u8], to: SocketAddr) -> io::Result<()> {
    let mut retries = 0;
    loop {
        match sock.send_to(packet, to) {
            Ok(_) => return Ok(()),
            Err(e) if pending_icmp_error(&e) && retries < 8 => retries += 1,
            Err(e) => return Err(e),
        }
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn pending_icmp_error(e: &io::Error) -> bool {
    crate::is_icmp_errno(e)
}

/// Darwin delivers ICMP errors as messages, never as send errors.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn pending_icmp_error(_: &io::Error) -> bool {
    false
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

#[cfg(not(any(target_os = "linux", target_os = "android")))]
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

    #[test]
    fn stopping_rule() {
        assert_eq!(mda_probes_needed(0), 6);
        assert_eq!(mda_probes_needed(1), 6);
        assert_eq!(mda_probes_needed(2), 11);
        assert_eq!(mda_probes_needed(5), 27);
        assert_eq!(mda_probes_needed(40), 96);
    }
}
