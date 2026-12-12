//! Turning what the user typed into an address we can probe, on IPv4-only,
//! dual-stack and IPv6-only (NAT64/DNS64) networks.
//!
//! - Names go through the system resolver (`getaddrinfo`), which orders the
//!   addresses for the networks the device has (RFC 6724) and, on iOS and
//!   DNS64 networks, synthesizes IPv6 addresses for IPv4-only hosts. We take
//!   the first address that has a route.
//! - An IPv4 literal on a network without IPv4 is translated through the
//!   network's NAT64 prefix, discovered from `ipv4only.arpa` (RFC 7050) —
//!   what Apple asks apps to do for App Review's IPv6-only network.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs, UdpSocket};

/// The well-known IPv4 addresses of `ipv4only.arpa` (RFC 7050).
const IPV4ONLY_ARPA: [Ipv4Addr; 2] = [Ipv4Addr::new(192, 0, 0, 170), Ipv4Addr::new(192, 0, 0, 171)];

/// Resolve a host name or IP literal to the address to probe.
pub fn resolve(host: &str) -> io::Result<IpAddr> {
    let host = host.trim().trim_start_matches('[').trim_end_matches(']');
    if host.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "enter a host name or IP address",
        ));
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        if let IpAddr::V4(v4) = ip {
            if !has_route(ip) {
                if let Some(prefix) = discover_nat64_prefix() {
                    return Ok(IpAddr::V6(synthesize_nat64(prefix, v4)));
                }
            }
        }
        return Ok(ip);
    }
    let addrs: Vec<IpAddr> = (host, 0)
        .to_socket_addrs()
        .map_err(|e| io::Error::new(e.kind(), format!("cannot resolve {host}: {e}")))?
        .map(|a| a.ip())
        .collect();
    addrs
        .iter()
        .copied()
        .find(|ip| has_route(*ip))
        .or_else(|| addrs.first().copied())
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("{host} has no address")))
}

/// Whether `ip` is a private, link-local or unique-local address — the
/// networks Apple's Local Network privacy may cover (it applies to on-link
/// addresses; this is the cheap superset).
pub fn is_local_network(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
        }
    }
}

/// Whether the system has a route to `ip`. Connecting a UDP socket sends
/// nothing; it only fails when there is no route (e.g. IPv4 on an
/// IPv6-only network).
fn has_route(ip: IpAddr) -> bool {
    let bind: (IpAddr, u16) = match ip {
        IpAddr::V4(_) => (Ipv4Addr::UNSPECIFIED.into(), 0),
        IpAddr::V6(_) => (Ipv6Addr::UNSPECIFIED.into(), 0),
    };
    UdpSocket::bind(bind)
        .and_then(|s| s.connect((ip, 9)))
        .is_ok()
}

/// The network's NAT64 /96 prefix, if DNS64 synthesizes `ipv4only.arpa`.
fn discover_nat64_prefix() -> Option<[u8; 12]> {
    ("ipv4only.arpa", 0)
        .to_socket_addrs()
        .ok()?
        .find_map(|a| match a.ip() {
            IpAddr::V6(v6) => nat64_prefix_from(v6),
            IpAddr::V4(_) => None,
        })
}

/// The /96 prefix of a DNS64-synthesized `ipv4only.arpa` address.
/// Other prefix lengths (RFC 6052 §2.2) are rare and not supported.
pub fn nat64_prefix_from(synthesized: Ipv6Addr) -> Option<[u8; 12]> {
    let o = synthesized.octets();
    let embedded = Ipv4Addr::new(o[12], o[13], o[14], o[15]);
    IPV4ONLY_ARPA.contains(&embedded).then(|| {
        let mut prefix = [0u8; 12];
        prefix.copy_from_slice(&o[..12]);
        prefix
    })
}

/// The IPv6 address that reaches `v4` through NAT64 with a /96 `prefix`.
pub fn synthesize_nat64(prefix: [u8; 12], v4: Ipv4Addr) -> Ipv6Addr {
    let mut o = [0u8; 16];
    o[..12].copy_from_slice(&prefix);
    o[12..].copy_from_slice(&v4.octets());
    Ipv6Addr::from(o)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn well_known_prefix_round_trip() {
        let synthesized: Ipv6Addr = "64:ff9b::c000:aa".parse().unwrap();
        let prefix = nat64_prefix_from(synthesized).expect("ipv4only.arpa embedded");
        assert_eq!(
            synthesize_nat64(prefix, Ipv4Addr::new(1, 1, 1, 1)),
            "64:ff9b::101:101".parse::<Ipv6Addr>().unwrap()
        );
    }

    #[test]
    fn network_specific_prefix() {
        let synthesized: Ipv6Addr = "2001:db8:64::c000:ab".parse().unwrap();
        let prefix = nat64_prefix_from(synthesized).unwrap();
        assert_eq!(
            synthesize_nat64(prefix, Ipv4Addr::new(8, 8, 8, 8)),
            "2001:db8:64::808:808".parse::<Ipv6Addr>().unwrap()
        );
    }

    #[test]
    fn real_ipv6_address_is_not_a_prefix() {
        assert_eq!(
            nat64_prefix_from("2606:4700:4700::1111".parse().unwrap()),
            None
        );
    }

    #[test]
    fn local_network_ranges() {
        for local in [
            "10.0.0.1",
            "172.16.5.4",
            "192.168.1.1",
            "169.254.1.1",
            "fd00::1",
            "fe80::1",
        ] {
            assert!(is_local_network(local.parse().unwrap()), "{local}");
        }
        for public in [
            "1.1.1.1",
            "100.64.0.1",
            "2606:4700:4700::1111",
            "64:ff9b::101:101",
        ] {
            assert!(!is_local_network(public.parse().unwrap()), "{public}");
        }
    }

    #[test]
    fn literals_and_brackets() {
        assert_eq!(
            resolve(" [2001:db8::1] ").unwrap(),
            "2001:db8::1".parse::<IpAddr>().unwrap()
        );
        assert_eq!(resolve("").unwrap_err().kind(), io::ErrorKind::InvalidInput);
        // A routable IPv4 literal stays as is (no NAT64 lookup).
        if has_route("127.0.0.1".parse().unwrap()) {
            assert_eq!(
                resolve("127.0.0.1").unwrap(),
                IpAddr::V4(Ipv4Addr::LOCALHOST)
            );
        }
    }
}
