//! Wake-on-LAN: the "magic packet" — six bytes of 0xFF, then the target's
//! MAC address sixteen times, and optionally a six-byte SecureOn password —
//! sent over UDP. A sleeping computer has no IP address that answers ARP, so
//! the packet goes to the broadcast address of this network (and to
//! 255.255.255.255); its network adapter reads every frame and wakes on its
//! own MAC. An ordinary UDP socket with `SO_BROADCAST`: no privileges. iOS
//! sends broadcasts only with Apple's multicast entitlement
//! (docs/scanning.md#wake-on-lan).

use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};

/// The port most adapters and tools use; 7 (echo) is the other common one.
pub const WOL_PORT: u16 = 9;

/// Each address gets the packet this many times: UDP has no delivery
/// check, and a Wi-Fi hop may drop one.
pub const WOL_REPEAT: usize = 3;

/// A MAC address in any common spelling: `aa:bb:cc:dd:ee:ff`,
/// `AA-BB-CC-DD-EE-FF`, `aabb.ccdd.eeff` (Cisco) or `aabbccddeeff`.
pub fn parse_mac(s: &str) -> Result<[u8; 6], String> {
    let t = s.trim();
    let bad = || format!("\"{t}\" is not a MAC address (like 00:1a:2b:3c:4d:5e)");
    let groups: Vec<&str> = t.split([':', '-', '.']).collect();
    let hex = |g: &str| g.chars().all(|c| c.is_ascii_hexdigit());
    // Six bytes of one or two digits, three groups of four, or twelve digits.
    let bytes: Vec<u8> = match groups.len() {
        6 if groups.iter().all(|g| (1..=2).contains(&g.len()) && hex(g)) => groups
            .iter()
            .map(|g| u8::from_str_radix(g, 16).unwrap_or_default())
            .collect(),
        3 | 1
            if groups
                .iter()
                .all(|g| g.len() == 12 / groups.len() && hex(g)) =>
        {
            let all = groups.concat();
            (0..6)
                .map(|i| u8::from_str_radix(&all[i * 2..i * 2 + 2], 16).unwrap_or_default())
                .collect()
        }
        _ => return Err(bad()),
    };
    let mut mac = [0u8; 6];
    mac.copy_from_slice(&bytes);
    if mac[0] & 1 == 1 {
        return Err(format!(
            "{}: a multicast address, not a network adapter's",
            format_mac(&mac)
        ));
    }
    Ok(mac)
}

/// `00:1a:2b:3c:4d:5e`.
pub fn format_mac(mac: &[u8; 6]) -> String {
    mac.iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(":")
}

/// The packet: 6 × 0xFF, the MAC 16 times, then the SecureOn password if
/// there is one (102 or 108 bytes).
pub fn magic_packet(mac: &[u8; 6], password: Option<&[u8; 6]>) -> Vec<u8> {
    let mut p = vec![0xFF; 6];
    for _ in 0..16 {
        p.extend_from_slice(mac);
    }
    if let Some(pw) = password {
        p.extend_from_slice(pw);
    }
    p
}

/// The limited broadcast and the broadcast address of each IPv4 network
/// this device is on (not loopback, not a point-to-point /31 or /32; a VPN
/// tunnel's too, which reaches a LAN behind it when the VPN carries
/// broadcasts), each at `port`.
pub fn broadcast_addrs(port: u16) -> Vec<SocketAddr> {
    let mut out = vec![SocketAddr::new(IpAddr::V4(Ipv4Addr::BROADCAST), port)];
    if let Ok(ifs) = hoplens_netinfo::interfaces() {
        for i in ifs.iter().filter(|i| i.up && !i.loopback) {
            for a in &i.addrs {
                if let Some(b) = directed_broadcast(a.ip, a.prefix_len) {
                    let addr = SocketAddr::new(IpAddr::V4(b), port);
                    if !out.contains(&addr) {
                        out.push(addr);
                    }
                }
            }
        }
    }
    out
}

/// 192.168.1.20/24 → 192.168.1.255; none for IPv6, link-local and /31–/32.
pub fn directed_broadcast(ip: IpAddr, prefix: u8) -> Option<Ipv4Addr> {
    let IpAddr::V4(v4) = ip else { return None };
    if prefix == 0 || prefix > 30 || v4.is_loopback() || v4.is_link_local() {
        return None;
    }
    let host_bits = u32::MAX >> prefix;
    Some(Ipv4Addr::from(u32::from(v4) | host_bits))
}

/// Sends the packet [WOL_REPEAT] times to each address and returns those it
/// went to. Fails only when it went nowhere: the first error then (on iOS
/// without the multicast entitlement, "No route to host").
pub fn wake(
    mac: &[u8; 6],
    password: Option<&[u8; 6]>,
    to: &[SocketAddr],
) -> io::Result<Vec<SocketAddr>> {
    let packet = magic_packet(mac, password);
    let mut sent = Vec::new();
    let mut first_err = None;
    let v4 = to.iter().any(SocketAddr::is_ipv4).then(|| {
        let s = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        s.set_broadcast(true)?;
        io::Result::Ok(s)
    });
    let v6 = to
        .iter()
        .any(SocketAddr::is_ipv6)
        .then(|| UdpSocket::bind((std::net::Ipv6Addr::UNSPECIFIED, 0)));
    for addr in to {
        let socket = match (addr, &v4, &v6) {
            (SocketAddr::V4(_), Some(Ok(s)), _) | (SocketAddr::V6(_), _, Some(Ok(s))) => s,
            (SocketAddr::V4(_), Some(Err(e)), _) | (SocketAddr::V6(_), _, Some(Err(e))) => {
                first_err.get_or_insert_with(|| io::Error::new(e.kind(), e.to_string()));
                continue;
            }
            _ => continue,
        };
        let mut ok = false;
        for _ in 0..WOL_REPEAT {
            match socket.send_to(&packet, addr) {
                Ok(_) => ok = true,
                Err(e) => {
                    first_err.get_or_insert(e);
                    break;
                }
            }
        }
        if ok {
            sent.push(*addr);
        }
    }
    match (sent.is_empty(), first_err) {
        (true, Some(e)) => Err(e),
        (true, None) => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "no address to send the magic packet to",
        )),
        _ => Ok(sent),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_spellings() {
        let want = [0x00, 0x1a, 0x2b, 0x3c, 0x4d, 0x5e];
        for s in [
            "00:1a:2b:3c:4d:5e",
            "00-1A-2B-3C-4D-5E",
            "001a.2b3c.4d5e",
            "001a2b3c4d5e",
            " 00:1a:2b:3c:4d:5e ",
            "0:1a:2b:3c:4d:5e",
        ] {
            assert_eq!(parse_mac(s), Ok(want), "{s}");
        }
        for s in [
            "",
            "00:1a:2b:3c:4d",
            "00:1a:2b:3c:4d:5e:6f",
            "00:1a:2b:3c:4d:zz",
            "001a2b:3c4d5e",
            "00:1a:2b:3c:4d5e",
        ] {
            assert!(parse_mac(s).is_err(), "{s}");
        }
        let multicast = parse_mac("01:00:5e:00:00:fb").unwrap_err();
        assert!(multicast.contains("multicast"), "{multicast}");
        assert_eq!(format_mac(&want), "00:1a:2b:3c:4d:5e");
    }

    #[test]
    fn the_packet() {
        let mac = [1, 2, 3, 4, 5, 6].map(|b: u8| b * 2);
        let p = magic_packet(&mac, None);
        assert_eq!(p.len(), 102);
        assert_eq!(&p[..6], &[0xFF; 6]);
        for i in 0..16 {
            assert_eq!(&p[6 + i * 6..12 + i * 6], &mac);
        }
        let p = magic_packet(&mac, Some(&[9; 6]));
        assert_eq!(p.len(), 108);
        assert_eq!(&p[102..], &[9; 6]);
    }

    #[test]
    fn broadcasts() {
        let b = |s: &str, p| directed_broadcast(s.parse().unwrap(), p);
        assert_eq!(b("192.168.1.20", 24), Some(Ipv4Addr::new(192, 168, 1, 255)));
        assert_eq!(b("10.1.2.3", 8), Some(Ipv4Addr::new(10, 255, 255, 255)));
        assert_eq!(b("172.20.5.9", 22), Some(Ipv4Addr::new(172, 20, 7, 255)));
        assert_eq!(b("10.0.0.1", 31), None);
        assert_eq!(b("10.0.0.1", 32), None);
        assert_eq!(b("127.0.0.1", 8), None);
        assert_eq!(b("169.254.3.4", 16), None);
        assert_eq!(b("fe80::1", 64), None);
        let all = broadcast_addrs(WOL_PORT);
        assert_eq!(all[0], "255.255.255.255:9".parse().unwrap());
    }

    /// The packet arrives as sent (unicast to loopback: no broadcast needed).
    #[test]
    fn a_packet_reaches_a_listener() {
        let listener = UdpSocket::bind("127.0.0.1:0").unwrap();
        listener
            .set_read_timeout(Some(std::time::Duration::from_secs(2)))
            .unwrap();
        let to = listener.local_addr().unwrap();
        let mac = [0x00, 0x1a, 0x2b, 0x3c, 0x4d, 0x5e];
        let sent = wake(&mac, None, &[to]).unwrap();
        assert_eq!(sent, [to]);
        let mut buf = [0u8; 200];
        for _ in 0..WOL_REPEAT {
            let (n, _) = listener.recv_from(&mut buf).unwrap();
            assert_eq!(&buf[..n], magic_packet(&mac, None).as_slice());
        }
        assert!(wake(&mac, None, &[]).is_err());
    }
}
