//! Unprivileged ICMP probing over "ping sockets" (`SOCK_DGRAM` + `IPPROTO_ICMP`).
//!
//! Raw sockets (what `ttl`, `mtr` and `traceroute` use) need root or
//! `CAP_NET_RAW`, which mobile apps never get. Datagram ICMP sockets work
//! without privileges on:
//! - iOS / macOS: always. Received packets include the IPv4 header.
//! - Android / Linux: when the app's GID is in `net.ipv4.ping_group_range`
//!   (Android allows it for apps). Received packets have no IP header and the
//!   kernel rewrites the ICMP identifier.
//!
//! Traceroute needs ICMP Time Exceeded from intermediate routers:
//! - Darwin delivers them to the ping socket directly (handled by [`parse_reply`]).
//! - Linux/Android deliver them only via the socket error queue
//!   (`IP_RECVERR` + `recvmsg(MSG_ERRQUEUE)`). That path is the next milestone
//!   — see docs/probing.md.

use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

use socket2::{Domain, Protocol, Socket, Type};

const ICMP_ECHO_REPLY: u8 = 0;
const ICMP_ECHO_REQUEST: u8 = 8;
const ICMP_TIME_EXCEEDED: u8 = 11;
const PAYLOAD: &[u8; 16] = b"hoplens-probe-v1";

/// What came back for one probe.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// The target answered.
    EchoReply { from: IpAddr, rtt: Duration },
    /// A router on the path dropped the probe because the TTL expired.
    TimeExceeded { from: IpAddr, rtt: Duration },
    /// Nothing matching arrived before the deadline.
    Timeout,
}

/// Kind of ICMP message matched to our probe, without timing information.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyKind {
    EchoReply,
    TimeExceeded,
}

/// Send one ICMP Echo Request to `target` and wait for the matching reply.
///
/// `ttl` limits the hop count (for traceroute-style probing);
/// `None` keeps the OS default.
pub fn ping_v4(
    target: Ipv4Addr,
    seq: u16,
    ttl: Option<u32>,
    timeout: Duration,
) -> io::Result<Outcome> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::ICMPV4))?;
    if let Some(ttl) = ttl {
        socket.set_ttl(ttl)?;
    }
    // A ping socket behaves like a UDP socket at the syscall level,
    // so std's safe send/recv API works on it.
    let sock: UdpSocket = socket.into();

    let packet = build_echo_request(0, seq);
    let started = Instant::now();
    sock.send_to(&packet, SocketAddr::V4(SocketAddrV4::new(target, 0)))?;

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
        match parse_reply(&buf[..n], seq) {
            Some(ReplyKind::EchoReply) => {
                return Ok(Outcome::EchoReply {
                    from: from.ip(),
                    rtt,
                })
            }
            Some(ReplyKind::TimeExceeded) => {
                return Ok(Outcome::TimeExceeded {
                    from: from.ip(),
                    rtt,
                })
            }
            None => continue, // someone else's packet, keep waiting
        }
    }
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
        ICMP_TIME_EXCEEDED => {
            // Payload: original IPv4 header + first 8 bytes of our Echo Request.
            let inner = strip_ipv4_header(&icmp[8..])?;
            (inner.len() >= 8
                && inner[0] == ICMP_ECHO_REQUEST
                && u16::from_be_bytes([inner[6], inner[7]]) == seq)
                .then_some(ReplyKind::TimeExceeded)
        }
        _ => None,
    }
}

/// If `buf` starts with an IPv4 header, return what follows it; otherwise `buf`.
fn strip_ipv4_header(buf: &[u8]) -> Option<&[u8]> {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn ipv4_header(proto: u8) -> Vec<u8> {
        let mut h = vec![0u8; 20];
        h[0] = 0x45;
        h[8] = 64;
        h[9] = proto;
        h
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
        let mut p = ipv4_header(1); // outer IP (Darwin layout)
        p.extend_from_slice(&[ICMP_TIME_EXCEEDED, 0, 0, 0, 0, 0, 0, 0]);
        p.extend(ipv4_header(1)); // original IP header
        p.extend_from_slice(&build_echo_request(1, 9)[..8]);
        assert_eq!(parse_reply(&p, 9), Some(ReplyKind::TimeExceeded));
        assert_eq!(parse_reply(&p, 10), None);
    }

    #[test]
    fn rejects_garbage() {
        assert_eq!(parse_reply(&[], 1), None);
        assert_eq!(parse_reply(&[0x45, 0, 0], 1), None);
        assert_eq!(parse_reply(&[3, 3, 0, 0, 0, 0, 0, 1], 1), None);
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
