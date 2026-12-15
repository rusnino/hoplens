//! Paris traceroute over UDP (Linux and Android).
//!
//! Some networks treat UDP differently from ICMP: load balancers hash its
//! ports, firewalls pass or drop it on their own rules, and games, calls and
//! QUIC travel over it. An ordinary UDP socket gets the ICMP errors its
//! datagrams cause on its error queue (`IP_RECVERR`), so no raw socket is
//! needed. iOS does not deliver Time Exceeded to UDP sockets, so there the
//! trace stays ICMP.
//!
//! A flow is the UDP source port (the flow id), with destination port
//! [`UDP_TRACE_PORT`]: every probe of a flow has the same five-tuple. The
//! payload starts with the sequence number and its complement, so the UDP
//! checksum stays the same too; routers that quote more than the UDP header
//! (RFC 1812 asks for as much as fits) give the sequence number back. A
//! router that quotes only the 8-byte header answers the oldest probe still
//! waiting: the probes of one call share a TTL, so the hop is right either
//! way.
//!
//! The target answers a closed port with Port Unreachable: that counts as
//! its reply. An open port's reply (any datagram back) does too.

use std::io;
use std::net::IpAddr;
use std::time::Duration;

use crate::{Outcome, PAYLOAD};

/// Destination port of UDP probes: traceroute's traditional base port,
/// closed on nearly every host, so the target answers Port Unreachable.
pub const UDP_TRACE_PORT: u16 = 33434;

/// Whether this platform can trace over UDP (it needs ICMP errors on UDP
/// sockets: Linux and Android).
pub fn udp_trace_supported() -> bool {
    cfg!(any(target_os = "linux", target_os = "android"))
}

/// The probe's payload: sequence number, its complement (a constant UDP
/// checksum for every `seq`), then the marker.
#[cfg_attr(
    not(any(target_os = "linux", target_os = "android")),
    allow(dead_code) // used by the Linux / Android probe and the tests
)]
pub(crate) fn payload(seq: u16) -> Vec<u8> {
    let mut p = Vec::with_capacity(4 + PAYLOAD.len());
    p.extend_from_slice(&seq.to_be_bytes());
    p.extend_from_slice(&(!seq).to_be_bytes());
    p.extend_from_slice(PAYLOAD);
    p
}

/// The sequence number a router quoted back, if it quoted enough of the
/// payload (and it is ours: the complement must match).
#[cfg_attr(
    not(any(target_os = "linux", target_os = "android")),
    allow(dead_code) // used by the Linux / Android probe and the tests
)]
pub(crate) fn quoted_seq(head: &[u8]) -> Option<u16> {
    let h = head.get(..4)?;
    let seq = u16::from_be_bytes([h[0], h[1]]);
    (u16::from_be_bytes([h[2], h[3]]) == !seq).then_some(seq)
}

/// What an ICMP error for a UDP probe means.
#[cfg_attr(
    not(any(target_os = "linux", target_os = "android")),
    allow(dead_code) // used by the Linux / Android probe and the tests
)]
pub(crate) fn outcome(
    target: IpAddr,
    from: IpAddr,
    icmp_type: u8,
    code: u8,
    rtt: Duration,
) -> Option<Outcome> {
    let v6 = target.is_ipv6();
    let (time_exceeded, unreachable, port_unreachable) = if v6 {
        (crate::ICMP6_TIME_EXCEEDED, crate::ICMP6_DEST_UNREACHABLE, 4)
    } else {
        (crate::ICMP_TIME_EXCEEDED, crate::ICMP_DEST_UNREACHABLE, 3)
    };
    if icmp_type == time_exceeded {
        Some(Outcome::TimeExceeded { from, rtt })
    } else if icmp_type == unreachable && code == port_unreachable && from == target {
        // The probe reached the target, whose port is closed.
        Some(Outcome::EchoReply { from, rtt })
    } else if icmp_type == unreachable {
        Some(Outcome::Unreachable { from, code, rtt })
    } else {
        None
    }
}

/// Send one UDP probe per sequence number of `seqs` with TTL `ttl` from
/// source port `flow` and wait for what comes back.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub(crate) fn probe_flow(
    target: IpAddr,
    ttl: u8,
    flow: u16,
    seqs: &[u16],
    timeout: Duration,
) -> io::Result<Vec<Outcome>> {
    use crate::errqueue;
    use socket2::{Domain, Protocol, Socket, Type};
    use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
    use std::os::fd::AsRawFd;
    use std::time::Instant;

    let v6 = target.is_ipv6();
    let (domain, any) = if v6 {
        (Domain::IPV6, IpAddr::V6(Ipv6Addr::UNSPECIFIED))
    } else {
        (Domain::IPV4, IpAddr::V4(Ipv4Addr::UNSPECIFIED))
    };
    let socket = Socket::new(domain, Type::DGRAM, Some(Protocol::UDP))?;
    // The flow's source port. If something else holds it, the socket gets
    // an ephemeral port: this call's probes still share it.
    let _ = socket.bind(&SocketAddr::new(any, flow).into());
    if v6 {
        socket.set_unicast_hops_v6(ttl.into())?;
    } else {
        socket.set_ttl_v4(ttl.into())?;
    }
    errqueue::enable(socket.as_raw_fd(), v6)?;
    socket.connect(&SocketAddr::new(target, UDP_TRACE_PORT).into())?;
    let sock: UdpSocket = socket.into();
    let fd = sock.as_raw_fd();

    let started = Instant::now();
    for &seq in seqs {
        let mut retries = 0;
        loop {
            match sock.send(&payload(seq)) {
                Ok(_) => break,
                // An earlier probe's ICMP error, reported on this send.
                Err(e) if crate::is_pending_icmp_error(&e) && retries < 8 => retries += 1,
                Err(e) => return Err(e),
            }
        }
    }

    let mut out = vec![Outcome::Timeout; seqs.len()];
    let pending = |out: &[Outcome]| out.iter().filter(|o| **o == Outcome::Timeout).count();
    // The probe an answer belongs to: by quoted sequence number, else the
    // oldest one still waiting.
    let slot = |out: &[Outcome], seq: Option<u16>| {
        (0..seqs.len()).find(|&i| out[i] == Outcome::Timeout && seq.is_none_or(|s| s == seqs[i]))
    };
    let mut buf = [0u8; 1500];
    while pending(&out) > 0 {
        let elapsed = started.elapsed();
        if elapsed >= timeout {
            break;
        }
        let ready = errqueue::wait(fd, timeout - elapsed)?;
        if ready.error {
            while let Some(err) = errqueue::recv(fd)? {
                let Some(from) = err.offender else { continue };
                let seq = if err.head_len == 0 {
                    None
                } else {
                    // Quoted bytes that are not ours: another probe's error.
                    match quoted_seq(&err.head[..err.head_len]) {
                        Some(s) => Some(s),
                        None if err.head_len < 4 => None,
                        None => continue,
                    }
                };
                let Some(i) = slot(&out, seq) else { continue };
                let rtt = started.elapsed();
                if let Some(o) = outcome(target, from, err.icmp_type, err.icmp_code, rtt) {
                    out[i] = o;
                }
            }
        }
        if ready.readable {
            match sock.recv(&mut buf) {
                // An open port answered: the target was reached.
                Ok(_) => {
                    if let Some(i) = slot(&out, None) {
                        out[i] = Outcome::EchoReply {
                            from: target,
                            rtt: started.elapsed(),
                        };
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(e) if crate::is_icmp_errno(&e) => {}
                Err(e) => return Err(e),
            }
        }
    }
    Ok(out)
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
pub(crate) fn probe_flow(
    _target: IpAddr,
    _ttl: u8,
    _flow: u16,
    _seqs: &[u16],
    _timeout: Duration,
) -> io::Result<Vec<Outcome>> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "this system does not report ICMP errors to UDP sockets; trace over ICMP",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_checksum_stays_the_same_for_every_probe() {
        // The UDP checksum covers the payload (and a pseudo-header and the
        // header, the same for every probe of a flow).
        let sums: Vec<u16> = [0u16, 1, 2, 0x8000, 0xfffe, 0xffff]
            .iter()
            .map(|&s| crate::checksum(&payload(s)))
            .collect();
        assert!(sums.windows(2).all(|w| w[0] == w[1]), "{sums:x?}");
    }

    #[test]
    fn quoted_sequence_numbers() {
        assert_eq!(quoted_seq(&payload(0x1234)), Some(0x1234));
        assert_eq!(quoted_seq(&payload(0x1234)[..4]), Some(0x1234));
        assert_eq!(quoted_seq(&[0x12, 0x34, 0, 0]), None); // not ours
        assert_eq!(quoted_seq(&[0x12]), None);
    }

    #[test]
    fn port_unreachable_from_the_target_is_its_reply() {
        let rtt = Duration::from_millis(5);
        let target: IpAddr = "192.0.2.1".parse().unwrap();
        let router: IpAddr = "198.51.100.1".parse().unwrap();
        assert_eq!(
            outcome(target, target, 3, 3, rtt),
            Some(Outcome::EchoReply { from: target, rtt })
        );
        assert_eq!(
            outcome(target, router, 11, 0, rtt),
            Some(Outcome::TimeExceeded { from: router, rtt })
        );
        // A firewall's "administratively prohibited" stays unreachable.
        assert_eq!(
            outcome(target, router, 3, 13, rtt),
            Some(Outcome::Unreachable {
                from: router,
                code: 13,
                rtt
            })
        );
        let t6: IpAddr = "2001:db8::1".parse().unwrap();
        assert_eq!(
            outcome(t6, t6, 1, 4, rtt),
            Some(Outcome::EchoReply { from: t6, rtt })
        );
        assert_eq!(outcome(t6, t6, 128, 0, rtt), None);
    }
}
