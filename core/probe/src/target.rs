//! Turning what the user typed into an address we can probe, on IPv4-only,
//! dual-stack and IPv6-only (NAT64/DNS64) networks.
//!
//! - Names go through the system resolver (`getaddrinfo`), which orders the
//!   addresses for the networks the device has (RFC 6724) and, on iOS and
//!   DNS64 networks, synthesizes IPv6 addresses for IPv4-only hosts. We take
//!   the first address that has a route, or the first of the family the user
//!   chose ([`Family`]).
//! - An IPv4 address on a network without IPv4 (or with IPv6 chosen) is
//!   translated through the network's NAT64 prefix, discovered from
//!   `ipv4only.arpa` (RFC 7050) — what Apple asks apps to do for App Review's
//!   IPv6-only network. Every prefix length of RFC 6052 is understood.

use std::fmt;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs, UdpSocket};

/// The well-known IPv4 addresses of `ipv4only.arpa` (RFC 7050).
const IPV4ONLY_ARPA: [Ipv4Addr; 2] = [Ipv4Addr::new(192, 0, 0, 170), Ipv4Addr::new(192, 0, 0, 171)];

/// Which IP version to probe a target over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Family {
    /// The system's preference order: the first address with a route.
    #[default]
    Auto,
    /// IPv4 only.
    V4,
    /// IPv6, reaching an IPv4-only host through the network's NAT64.
    V6,
}

/// Resolve a host name or IP literal to the address to probe, in the
/// system's preference order.
pub fn resolve(host: &str) -> io::Result<IpAddr> {
    resolve_with(host, Family::Auto)
}

/// Resolve a host name or IP literal to an address of `family`.
pub fn resolve_with(host: &str, family: Family) -> io::Result<IpAddr> {
    let host = host.trim().trim_start_matches('[').trim_end_matches(']');
    if host.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "enter a host name or IP address",
        ));
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        if family == Family::V4 && ip.is_ipv6() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{host} is an IPv6 address"),
            ));
        }
        return choose(host, &[ip], family, has_route, discover_nat64_prefix);
    }
    let addrs: Vec<IpAddr> = (host, 0)
        .to_socket_addrs()
        .map_err(|e| io::Error::new(e.kind(), format!("cannot resolve {host}: {e}")))?
        .map(|a| a.ip())
        .collect();
    choose(host, &addrs, family, has_route, discover_nat64_prefix)
}

/// Pick the address to probe among `addrs` (the resolver's order) for
/// `family`. `route` tells whether the system can reach an address; `nat64`
/// looks up the network's NAT64 prefix (a DNS query, so only when needed).
fn choose(
    host: &str,
    addrs: &[IpAddr],
    family: Family,
    route: impl Fn(IpAddr) -> bool,
    nat64: impl FnOnce() -> Option<Nat64Prefix>,
) -> io::Result<IpAddr> {
    let not_found =
        |what: &str| io::Error::new(io::ErrorKind::NotFound, format!("{host} has no {what}"));
    let no_route = |v: &str| {
        io::Error::new(
            io::ErrorKind::NetworkUnreachable,
            format!("This network has no {v} route"),
        )
    };
    let first_v4 = addrs.iter().find_map(|ip| match ip {
        IpAddr::V4(v4) => Some(*v4),
        IpAddr::V6(_) => None,
    });
    let through_nat64 =
        |v4: Ipv4Addr, nat64: Option<Nat64Prefix>| nat64.map(|p| IpAddr::V6(p.synthesize(v4)));
    match family {
        Family::Auto => {
            if let Some(ip) = addrs.iter().copied().find(|ip| route(*ip)) {
                return Ok(ip);
            }
            // Nothing reachable: an IPv4 address may still be, through NAT64
            // (an IPv6-only network whose resolver does not synthesize).
            if let Some(ip) = first_v4.and_then(|v4| through_nat64(v4, nat64())) {
                return Ok(ip);
            }
            // Let the probe fail with its own plain-language error.
            addrs.first().copied().ok_or_else(|| not_found("address"))
        }
        Family::V4 => {
            let mut v4s = addrs.iter().copied().filter(IpAddr::is_ipv4).peekable();
            if v4s.peek().is_none() {
                return Err(not_found("IPv4 address"));
            }
            v4s.find(|ip| route(*ip)).ok_or_else(|| no_route("IPv4"))
        }
        Family::V6 => {
            let v6s: Vec<IpAddr> = addrs.iter().copied().filter(IpAddr::is_ipv6).collect();
            if let Some(ip) = v6s.iter().copied().find(|ip| route(*ip)) {
                return Ok(ip);
            }
            if !v6s.is_empty() {
                return Err(no_route("IPv6"));
            }
            let Some(v4) = first_v4 else {
                return Err(not_found("IPv6 address"));
            };
            through_nat64(v4, nat64()).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    if host.parse::<IpAddr>().is_ok() {
                        format!("This network has no NAT64 to reach {host} over IPv6")
                    } else {
                        format!("{host} has no IPv6 address and this network has no NAT64")
                    },
                )
            })
        }
    }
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

/// The network's NAT64 prefix, if DNS64 synthesizes `ipv4only.arpa`.
fn discover_nat64_prefix() -> Option<Nat64Prefix> {
    let synthesized: Vec<Ipv6Addr> = ("ipv4only.arpa", 0)
        .to_socket_addrs()
        .ok()?
        .filter_map(|a| match a.ip() {
            IpAddr::V6(v6) => Some(v6),
            IpAddr::V4(_) => None,
        })
        .collect();
    nat64_prefix(&synthesized)
}

/// The NAT64 prefix of DNS64-synthesized `ipv4only.arpa` addresses
/// (RFC 7050 §3): the first address that embeds 192.0.0.170 or .171 in one
/// of the RFC 6052 layouts. The u-octet and the suffix must be zero, as
/// RFC 6052 asks, which also leaves only one layout that can match.
pub fn nat64_prefix(synthesized: &[Ipv6Addr]) -> Option<Nat64Prefix> {
    synthesized.iter().find_map(|&addr| {
        Nat64Prefix::LENGTHS.iter().find_map(|&len| {
            let prefix = Nat64Prefix::new(addr, len)?;
            let v4 = prefix.extract(addr)?;
            (IPV4ONLY_ARPA.contains(&v4) && prefix.synthesize(v4) == addr).then_some(prefix)
        })
    })
}

/// A NAT64 prefix (RFC 6052): IPv4 addresses are reached through IPv6
/// addresses that embed them after the prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Nat64Prefix {
    /// The prefix's octets; the rest is zero.
    octets: [u8; 16],
    len: u8,
}

impl Nat64Prefix {
    /// The prefix lengths RFC 6052 §2.2 defines, /96 (the usual one) first.
    pub const LENGTHS: [u8; 6] = [96, 64, 56, 48, 40, 32];

    /// The well-known prefix `64:ff9b::/96`.
    pub const WELL_KNOWN: Self = Self {
        octets: [0, 0x64, 0xff, 0x9b, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        len: 96,
    };

    /// The first `len` bits of `addr`, for a length RFC 6052 allows.
    pub fn new(addr: Ipv6Addr, len: u8) -> Option<Self> {
        if !Self::LENGTHS.contains(&len) {
            return None;
        }
        let mut octets = [0u8; 16];
        let n = usize::from(len / 8);
        octets[..n].copy_from_slice(&addr.octets()[..n]);
        Some(Self { octets, len })
    }

    /// Prefix length in bits.
    pub fn bits(&self) -> u8 {
        self.len
    }

    /// Where the four IPv4 octets go: right after the prefix, skipping
    /// octet 8 (bits 64–71, which must be zero).
    fn positions(&self) -> [usize; 4] {
        match self.len {
            32 => [4, 5, 6, 7],
            40 => [5, 6, 7, 9],
            48 => [6, 7, 9, 10],
            56 => [7, 9, 10, 11],
            64 => [9, 10, 11, 12],
            _ => [12, 13, 14, 15],
        }
    }

    /// The IPv6 address that reaches `v4` through this prefix.
    pub fn synthesize(&self, v4: Ipv4Addr) -> Ipv6Addr {
        let mut o = self.octets;
        for (pos, byte) in self.positions().into_iter().zip(v4.octets()) {
            o[pos] = byte;
        }
        Ipv6Addr::from(o)
    }

    /// The IPv4 address embedded in `v6`, if `v6` is under this prefix
    /// (and its u-octet is zero, for prefixes shorter than /96).
    pub fn extract(&self, v6: Ipv6Addr) -> Option<Ipv4Addr> {
        let o = v6.octets();
        let n = usize::from(self.len / 8);
        if o[..n] != self.octets[..n] || (self.len < 96 && o[8] != 0) {
            return None;
        }
        Some(Ipv4Addr::from(self.positions().map(|p| o[p])))
    }
}

impl fmt::Display for Nat64Prefix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", Ipv6Addr::from(self.octets), self.len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v6(s: &str) -> Ipv6Addr {
        s.parse().unwrap()
    }

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    /// The examples of RFC 6052 §2.4, for 192.0.2.33.
    const RFC6052_EXAMPLES: [(&str, u8, &str); 7] = [
        ("2001:db8::", 32, "2001:db8:c000:221::"),
        ("2001:db8:100::", 40, "2001:db8:1c0:2:21::"),
        ("2001:db8:122::", 48, "2001:db8:122:c000:2:2100::"),
        ("2001:db8:122:300::", 56, "2001:db8:122:3c0:0:221::"),
        ("2001:db8:122:344::", 64, "2001:db8:122:344:c0:2:2100:0"),
        ("2001:db8:122:344::", 96, "2001:db8:122:344::c000:221"),
        ("64:ff9b::", 96, "64:ff9b::c000:221"),
    ];

    #[test]
    fn rfc6052_layouts() {
        let v4 = Ipv4Addr::new(192, 0, 2, 33);
        for (prefix, len, synthesized) in RFC6052_EXAMPLES {
            let p = Nat64Prefix::new(v6(prefix), len).unwrap();
            assert_eq!(p.synthesize(v4), v6(synthesized), "/{len}");
            assert_eq!(p.extract(v6(synthesized)), Some(v4), "/{len}");
            assert_eq!(p.to_string(), format!("{prefix}/{len}"));
        }
        assert_eq!(Nat64Prefix::new(v6("2001:db8::"), 80), None);
    }

    #[test]
    fn prefix_of_every_length_is_found() {
        let wka = Ipv4Addr::new(192, 0, 0, 170);
        for (prefix, len, _) in RFC6052_EXAMPLES {
            let p = Nat64Prefix::new(v6(prefix), len).unwrap();
            let found = nat64_prefix(&[p.synthesize(wka)]).expect("ipv4only.arpa embedded");
            assert_eq!(found, p, "/{len}");
        }
    }

    #[test]
    fn well_known_prefix_round_trip() {
        let p = nat64_prefix(&[v6("64:ff9b::c000:aa"), v6("64:ff9b::c000:ab")]).unwrap();
        assert_eq!(p, Nat64Prefix::WELL_KNOWN);
        assert_eq!(
            p.synthesize(Ipv4Addr::new(1, 1, 1, 1)),
            v6("64:ff9b::101:101")
        );
    }

    #[test]
    fn network_specific_prefix() {
        let p = nat64_prefix(&[v6("2001:db8:64::c000:ab")]).unwrap();
        assert_eq!(
            p.synthesize(Ipv4Addr::new(8, 8, 8, 8)),
            v6("2001:db8:64::808:808")
        );
    }

    #[test]
    fn real_ipv6_address_is_not_a_prefix() {
        assert_eq!(nat64_prefix(&[v6("2606:4700:4700::1111")]), None);
        assert_eq!(nat64_prefix(&[]), None);
        // ipv4only.arpa embedded as /64 but with a non-zero u-octet.
        assert_eq!(nat64_prefix(&[v6("2001:db8:122:344:ffc0:0:aa00:0")]), None);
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
        assert_eq!(resolve(" [2001:db8::1] ").unwrap(), ip("2001:db8::1"));
        assert_eq!(resolve("").unwrap_err().kind(), io::ErrorKind::InvalidInput);
        assert_eq!(
            resolve_with("2001:db8::1", Family::V4).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        // A routable IPv4 literal stays as is (no NAT64 lookup).
        if has_route(ip("127.0.0.1")) {
            assert_eq!(
                resolve("127.0.0.1").unwrap(),
                IpAddr::V4(Ipv4Addr::LOCALHOST)
            );
            assert_eq!(
                resolve_with("127.0.0.1", Family::V4).unwrap(),
                IpAddr::V4(Ipv4Addr::LOCALHOST)
            );
        }
    }

    /// Dual-stack name, IPv6 first (as RFC 6724 orders it on such networks).
    const DUAL: [&str; 2] = ["2001:db8::10", "192.0.2.10"];

    fn pick(
        addrs: &[&str],
        family: Family,
        routes: &[&str],
        nat64: Option<Nat64Prefix>,
    ) -> io::Result<IpAddr> {
        let addrs: Vec<IpAddr> = addrs.iter().map(|a| ip(a)).collect();
        let routes: Vec<IpAddr> = routes.iter().map(|a| ip(a)).collect();
        choose(
            "example.net",
            &addrs,
            family,
            |a| routes.iter().any(|r| r.is_ipv4() == a.is_ipv4()),
            || nat64,
        )
    }

    #[test]
    fn family_choice_on_a_dual_stack_network() {
        let both = ["192.0.2.1", "2001:db8::1"];
        assert_eq!(pick(&DUAL, Family::Auto, &both, None).unwrap(), ip(DUAL[0]));
        assert_eq!(pick(&DUAL, Family::V4, &both, None).unwrap(), ip(DUAL[1]));
        assert_eq!(pick(&DUAL, Family::V6, &both, None).unwrap(), ip(DUAL[0]));
    }

    #[test]
    fn family_choice_on_an_ipv4_only_network() {
        let v4 = ["192.0.2.1"];
        assert_eq!(pick(&DUAL, Family::Auto, &v4, None).unwrap(), ip(DUAL[1]));
        assert_eq!(pick(&DUAL, Family::V4, &v4, None).unwrap(), ip(DUAL[1]));
        let e = pick(&DUAL, Family::V6, &v4, None).unwrap_err();
        assert_eq!(e.to_string(), "This network has no IPv6 route");
        let e = pick(&["2001:db8::10"], Family::V4, &v4, None).unwrap_err();
        assert_eq!(e.to_string(), "example.net has no IPv4 address");
    }

    #[test]
    fn family_choice_on_an_ipv6_only_network_with_nat64() {
        let v6only = ["2001:db8::1"];
        let nat64 = Some(Nat64Prefix::WELL_KNOWN);
        // An IPv4-only name the resolver did not synthesize: through NAT64.
        for family in [Family::Auto, Family::V6] {
            assert_eq!(
                pick(&["192.0.2.10"], family, &v6only, nat64).unwrap(),
                ip("64:ff9b::c000:20a"),
                "{family:?}"
            );
        }
        let e = pick(&["192.0.2.10"], Family::V4, &v6only, nat64).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::NetworkUnreachable);
        assert_eq!(e.to_string(), "This network has no IPv4 route");
        // Without NAT64 Auto hands the IPv4 address on (the probe explains);
        // IPv6 says why it cannot.
        assert_eq!(
            pick(&["192.0.2.10"], Family::Auto, &v6only, None).unwrap(),
            ip("192.0.2.10")
        );
        let e = pick(&["192.0.2.10"], Family::V6, &v6only, None).unwrap_err();
        assert_eq!(
            e.to_string(),
            "example.net has no IPv6 address and this network has no NAT64"
        );
    }

    #[test]
    fn nat64_is_looked_up_only_when_needed() {
        let both = ["192.0.2.1", "2001:db8::1"];
        let addrs = [ip(DUAL[0]), ip(DUAL[1])];
        for family in [Family::Auto, Family::V4, Family::V6] {
            choose(
                "example.net",
                &addrs,
                family,
                |a| both.iter().any(|r| ip(r).is_ipv4() == a.is_ipv4()),
                || panic!("no NAT64 lookup for {family:?}"),
            )
            .unwrap();
        }
    }
}
