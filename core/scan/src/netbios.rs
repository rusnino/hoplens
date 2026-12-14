//! NetBIOS names of Windows machines and Samba servers: a Node Status
//! request (RFC 1002, NBSTAT) sent by unicast UDP to port 137. Their answer
//! is the machine's name table: the computer name (a unique name with suffix
//! 0x00) and its workgroup or domain (a group name with suffix 0x00).
//!
//! An ordinary UDP datagram from an ephemeral port: no root and no raw
//! socket, so it works inside the iOS and Android app sandbox (on iOS under
//! the Local Network permission, like the rest of the LAN scan). See
//! docs/scanning.md.

use std::collections::HashMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

/// The NetBIOS name service port.
pub const PORT: u16 = 137;

const NBSTAT: u16 = 0x0021;
const CLASS_IN: u16 = 0x0001;
/// Suffix of the workstation (computer) name and the workgroup name.
const WORKSTATION: u8 = 0x00;
const SERVER: u8 = 0x20;
const GROUP_FLAG: u16 = 0x8000;

/// What a device told about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetbiosNames {
    /// The computer name ("DESKTOP-4F2K9", "NAS").
    pub name: String,
    /// Workgroup or domain ("WORKGROUP").
    pub group: Option<String>,
}

/// Node Status request for the wildcard name "*", transaction `id`.
pub fn build_node_status(id: u16) -> Vec<u8> {
    let mut p = Vec::with_capacity(50);
    p.extend_from_slice(&id.to_be_bytes());
    p.extend_from_slice(&[0, 0]); // query, no recursion
    p.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 0]); // 1 question
                                                    // "*" padded with NULs to 16 bytes, each byte as two letters 'A'+nibble.
    p.push(32);
    let mut name = [0u8; 16];
    name[0] = b'*';
    for b in name {
        p.push(b'A' + (b >> 4));
        p.push(b'A' + (b & 0x0f));
    }
    p.push(0);
    p.extend_from_slice(&NBSTAT.to_be_bytes());
    p.extend_from_slice(&CLASS_IN.to_be_bytes());
    p
}

/// The computer name and workgroup from a Node Status response to `id`;
/// `None` for anything else.
pub fn parse_node_status(buf: &[u8], id: u16) -> Option<NetbiosNames> {
    if buf.len() < 12 || u16::from_be_bytes([buf[0], buf[1]]) != id {
        return None;
    }
    let flags = u16::from_be_bytes([buf[2], buf[3]]);
    let answers = u16::from_be_bytes([buf[6], buf[7]]);
    if flags & 0x8000 == 0 || answers == 0 {
        return None; // not a response, or no answer
    }
    // The answer's name: a pointer (2 bytes) or labels ending in 0.
    let mut i = 12;
    loop {
        let len = *buf.get(i)? as usize;
        if len & 0xc0 == 0xc0 {
            i += 2;
            break;
        }
        i += 1 + len;
        if len == 0 {
            break;
        }
    }
    let rtype = u16::from_be_bytes([*buf.get(i)?, *buf.get(i + 1)?]);
    if rtype != NBSTAT {
        return None;
    }
    i += 2 + 2 + 4; // type, class, TTL
    let rdlen = u16::from_be_bytes([*buf.get(i)?, *buf.get(i + 1)?]) as usize;
    i += 2;
    let rdata = buf.get(i..i + rdlen)?;
    let count = *rdata.first()? as usize;
    let mut unique = None;
    let mut server = None;
    let mut group = None;
    let (entries, _) = rdata.get(1..1 + count * 18)?.as_chunks::<18>();
    for e in entries {
        let text = String::from_utf8_lossy(&e[..15]).trim_end().to_string();
        if text.is_empty() || text.chars().any(char::is_control) {
            continue;
        }
        let is_group = u16::from_be_bytes([e[16], e[17]]) & GROUP_FLAG != 0;
        match (e[15], is_group) {
            (WORKSTATION, false) => {
                unique.get_or_insert(text);
            }
            (SERVER, false) => {
                server.get_or_insert(text);
            }
            (WORKSTATION, true) => {
                group.get_or_insert(text);
            }
            _ => {}
        }
    }
    Some(NetbiosNames {
        name: unique.or(server)?,
        group,
    })
}

/// Ask every address in `ips` for its names, all from one UDP socket, and
/// wait `wait` for the answers. Devices without NetBIOS stay silent (or
/// answer "port unreachable", which is ignored).
pub fn node_status(
    ips: &[Ipv4Addr],
    wait: Duration,
) -> io::Result<HashMap<Ipv4Addr, NetbiosNames>> {
    node_status_on(ips, PORT, wait)
}

/// [`node_status`] to another port (tests use a local responder).
pub fn node_status_on(
    ips: &[Ipv4Addr],
    port: u16,
    wait: Duration,
) -> io::Result<HashMap<Ipv4Addr, NetbiosNames>> {
    let mut found = HashMap::new();
    if ips.is_empty() {
        return Ok(found);
    }
    let sock = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    let base = crate::random_u16();
    let id_of: HashMap<Ipv4Addr, u16> = ips
        .iter()
        .enumerate()
        .map(|(i, &ip)| (ip, base.wrapping_add(i as u16)))
        .collect();
    for (&ip, &id) in &id_of {
        // A send can fail for one address (no route, an earlier ICMP
        // error reported on this socket); the others still go.
        let _ = sock.send_to(&build_node_status(id), SocketAddrV4::new(ip, port));
    }
    let deadline = Instant::now() + wait;
    let mut buf = [0u8; 1500];
    while found.len() < ips.len() {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        sock.set_read_timeout(Some(left))?;
        match sock.recv_from(&mut buf) {
            Ok((n, from)) => {
                let std::net::SocketAddr::V4(from) = from else {
                    continue;
                };
                let Some(&id) = id_of.get(from.ip()) else {
                    continue;
                };
                if let Some(names) = parse_node_status(&buf[..n], id) {
                    found.insert(*from.ip(), names);
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                break
            }
            // "Port unreachable" from a device without NetBIOS.
            Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => {}
            Err(e) if e.kind() == io::ErrorKind::ConnectionReset => {}
            Err(e) => return Err(e),
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Node Status response as Windows sends it (pointer-free name).
    pub(crate) fn response(id: u16, entries: &[(&str, u8, bool)]) -> Vec<u8> {
        let mut p = Vec::new();
        p.extend_from_slice(&id.to_be_bytes());
        p.extend_from_slice(&[0x84, 0x00]); // response, authoritative
        p.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 0]); // 1 answer
        let q = build_node_status(0);
        p.extend_from_slice(&q[12..12 + 34]); // the name again
        p.extend_from_slice(&NBSTAT.to_be_bytes());
        p.extend_from_slice(&CLASS_IN.to_be_bytes());
        p.extend_from_slice(&[0, 0, 0, 0]); // TTL
        let rd_len = 1 + entries.len() * 18 + 46; // + statistics
        p.extend_from_slice(&(rd_len as u16).to_be_bytes());
        p.push(entries.len() as u8);
        for &(name, suffix, group) in entries {
            let mut n = [b' '; 15];
            n[..name.len()].copy_from_slice(name.as_bytes());
            p.extend_from_slice(&n);
            p.push(suffix);
            p.extend_from_slice(&(if group { 0x8400u16 } else { 0x0400 }).to_be_bytes());
        }
        p.extend_from_slice(&[0u8; 46]); // MAC address and statistics
        p
    }

    #[test]
    fn request_is_the_wildcard_node_status_query() {
        let q = build_node_status(0xbeef);
        assert_eq!(q.len(), 50);
        assert_eq!(&q[..2], &[0xbe, 0xef]);
        assert_eq!(q[12], 32);
        assert_eq!(&q[13..15], b"CK"); // '*' = 0x2a → 'C' 'K'
        assert_eq!(&q[15..45], [b'A'; 30].as_slice());
        assert_eq!(&q[46..], &[0x00, 0x21, 0x00, 0x01]);
    }

    #[test]
    fn computer_name_and_workgroup_from_the_table() {
        let r = response(
            7,
            &[
                ("WORKGROUP", 0x00, true),
                ("DESKTOP-4F2K9", 0x00, false),
                ("DESKTOP-4F2K9", 0x20, false),
                ("WORKGROUP", 0x1e, true),
            ],
        );
        assert_eq!(
            parse_node_status(&r, 7),
            Some(NetbiosNames {
                name: "DESKTOP-4F2K9".into(),
                group: Some("WORKGROUP".into()),
            })
        );
        assert_eq!(parse_node_status(&r, 8), None); // another query's
        assert_eq!(parse_node_status(&build_node_status(7), 7), None); // a query
        assert_eq!(parse_node_status(&r[..40], 7), None); // cut short
    }

    #[test]
    fn a_server_name_when_there_is_no_workstation_name() {
        let r = response(1, &[("NAS", 0x20, false)]);
        assert_eq!(parse_node_status(&r, 1).unwrap().name, "NAS");
        assert_eq!(parse_node_status(&response(1, &[]), 1), None);
    }

    #[test]
    fn answers_from_a_local_responder() {
        // A NetBIOS stand-in on loopback answers with its table.
        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let t = std::thread::spawn(move || {
            let mut buf = [0u8; 512];
            let (n, from) = server.recv_from(&mut buf).unwrap();
            assert_eq!(&buf[2..n], &build_node_status(0)[2..]);
            let id = u16::from_be_bytes([buf[0], buf[1]]);
            server
                .send_to(&response(id, &[("PRINTER-1", 0x00, false)]), from)
                .unwrap();
        });
        let ips = [Ipv4Addr::LOCALHOST];
        let found = node_status_on(&ips, port, Duration::from_secs(2)).unwrap();
        t.join().unwrap();
        assert_eq!(found[&Ipv4Addr::LOCALHOST].name, "PRINTER-1");
        // Nobody on the port: an empty answer after the wait, no error.
        let quiet = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = quiet.local_addr().unwrap().port();
        drop(quiet);
        let none = node_status_on(&ips, port, Duration::from_millis(300)).unwrap();
        assert!(none.is_empty());
    }
}
