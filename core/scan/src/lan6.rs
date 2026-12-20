//! IPv6 neighbours on the LAN: an IPv6 /64 cannot be swept, so the scan
//! asks the link's all-nodes group (`ff02::1`) instead and lists whoever
//! answers ping ([`hoplens_probe::all_nodes_v6`]). Asked from the link-local
//! address and from one address of every global or unique-local /64 of the
//! interface, so each neighbour answers from its addresses of both kinds.
//!
//! Without the neighbour table (closed to apps on Android since 10, and on
//! iOS) nothing ties an IPv6 address to a MAC or an IPv4 address; what is
//! left: addresses with the same interface identifier (the low 64 bits) are
//! one device, an EUI-64 identifier carries the MAC, and a name the
//! network's DNS gives both an IPv4 and an IPv6 address matches them
//! ([`match_ipv4`]). See docs/scanning.md#ipv6-neighbours.

use std::collections::BTreeMap;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::ops::ControlFlow;
use std::time::Duration;

use hoplens_probe::{all_nodes_v6, SweepOptions};

use crate::lan::lookup_names;
use crate::LanHost;

/// A device that answered the all-nodes ping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Neighbour6 {
    /// The addresses it answered from: link-local first, then the others
    /// ascending.
    pub addrs: Vec<Ipv6Addr>,
    /// Its fastest answer.
    pub rtt: Duration,
    /// The MAC address its EUI-64 interface identifier carries.
    pub mac: Option<[u8; 6]>,
    /// The network's DNS name for one of its global or unique-local
    /// addresses.
    pub name: Option<String>,
}

impl Neighbour6 {
    /// Its global or unique-local addresses, which tools reach without an
    /// interface zone.
    pub fn routable(&self) -> impl Iterator<Item = Ipv6Addr> + '_ {
        self.addrs
            .iter()
            .copied()
            .filter(|a| !a.is_unicast_link_local())
    }
}

#[derive(Debug, Clone)]
pub struct Lan6Options {
    /// Echo Requests to the group per source, `interval` apart, then
    /// `timeout` for the answers (a few devices answer late or drop one).
    pub ping: SweepOptions,
    /// Look names up, each for at most this long.
    pub names: Option<Duration>,
}

impl Default for Lan6Options {
    fn default() -> Self {
        Self {
            ping: SweepOptions {
                rounds: 2,
                interval: Duration::from_millis(300),
                timeout: Duration::from_millis(1500),
            },
            names: Some(Duration::from_secs(2)),
        }
    }
}

/// The IPv6 neighbours on `interface`, whose own addresses are `own` (they
/// pick the sources and are left out of the answers). Fails only when not
/// even the link-local ping can be sent (iOS without the multicast
/// entitlement, an interface without IPv6).
pub fn ipv6_neighbours(
    interface: &str,
    own: &[Ipv6Addr],
    opts: &Lan6Options,
) -> io::Result<Vec<Neighbour6>> {
    let mut answers: BTreeMap<Ipv6Addr, Duration> = BTreeMap::new();
    for (a, rtt) in all_nodes_v6(interface, None, &opts.ping)? {
        answers.insert(a, rtt);
    }
    // One source per global or unique-local /64.
    let mut nets: Vec<u64> = Vec::new();
    for &src in own {
        if src.is_unicast_link_local() || src.is_loopback() || src.is_multicast() {
            continue;
        }
        let net = (u128::from(src) >> 64) as u64;
        if nets.contains(&net) {
            continue;
        }
        nets.push(net);
        // A prefix that cannot be sent from is only quieter.
        if let Ok(found) = all_nodes_v6(interface, Some(src), &opts.ping) {
            for (a, rtt) in found {
                let e = answers.entry(a).or_insert(rtt);
                *e = (*e).min(rtt);
            }
        }
    }
    for a in own {
        answers.remove(a);
    }
    let mut found = group(&answers);
    if let Some(wait) = opts.names {
        let routable: Vec<(usize, Ipv6Addr)> = found
            .iter()
            .enumerate()
            .flat_map(|(i, n)| n.routable().map(move |a| (i, a)))
            .collect();
        let addrs: Vec<Ipv6Addr> = routable.iter().map(|&(_, a)| a).collect();
        lookup_names(&addrs, wait, |a, name| {
            if let (Some(name), Some(&(i, _))) = (name, routable.iter().find(|(_, r)| *r == a)) {
                // The name, not an address spelled as one.
                if name.parse::<IpAddr>().is_err() {
                    found[i].name.get_or_insert(name);
                }
            }
            ControlFlow::Continue(())
        });
    }
    Ok(found)
}

/// One device per interface identifier: its link-local and global
/// addresses share one when it uses EUI-64 or a stable identifier for all
/// prefixes; privacy addresses stand alone.
fn group(answers: &BTreeMap<Ipv6Addr, Duration>) -> Vec<Neighbour6> {
    let mut by_iid: BTreeMap<u64, Neighbour6> = BTreeMap::new();
    let mut alone = Vec::new();
    for (&a, &rtt) in answers {
        let iid = u128::from(a) as u64;
        let n = Neighbour6 {
            addrs: vec![a],
            rtt,
            mac: eui64_mac(a),
            name: None,
        };
        if iid == 0 || iid == 1 {
            // "::" or "::1" of a prefix (a router's): not one device's.
            alone.push(n);
            continue;
        }
        match by_iid.get_mut(&iid) {
            Some(g) => {
                g.addrs.push(a);
                g.rtt = g.rtt.min(rtt);
            }
            None => {
                by_iid.insert(iid, n);
            }
        }
    }
    let mut out: Vec<Neighbour6> = by_iid.into_values().chain(alone).collect();
    for n in &mut out {
        n.addrs
            .sort_by_key(|a| (!a.is_unicast_link_local(), u128::from(*a)));
    }
    // By the first routable address; the link-local-only ones last.
    out.sort_by_key(|n| match n.routable().next() {
        Some(a) => (false, u128::from(a)),
        None => (true, n.addrs.first().copied().map_or(0, u128::from)),
    });
    out
}

/// The MAC address an EUI-64 interface identifier carries (`ff:fe` in its
/// middle, the universal/local bit inverted): `fe80::21a:2bff:fe3c:4d5e`
/// is `00:1a:2b:3c:4d:5e`.
pub fn eui64_mac(a: Ipv6Addr) -> Option<[u8; 6]> {
    let o = a.octets();
    if o[11] != 0xff || o[12] != 0xfe {
        return None;
    }
    Some([o[8] ^ 0x02, o[9], o[10], o[13], o[14], o[15]])
}

/// The IPv4 device that `n` also is, when the network's DNS names both
/// alike ("nas.lan" for 192.168.1.10 and 2a02:…:10), or `n`'s name is a
/// device's NetBIOS name.
pub fn match_ipv4(hosts: &[LanHost], n: &Neighbour6) -> Option<Ipv4Addr> {
    let name = n.name.as_deref()?;
    let label = first_label(name);
    hosts
        .iter()
        .find(|h| {
            h.name
                .as_deref()
                .is_some_and(|m| m.eq_ignore_ascii_case(name))
        })
        .or_else(|| {
            hosts.iter().find(|h| {
                h.name
                    .as_deref()
                    .map(first_label)
                    .or(h.netbios.as_ref().map(|nb| nb.name.as_str()))
                    .is_some_and(|m| m.eq_ignore_ascii_case(label))
            })
        })
        .map(|h| h.ip)
}

fn first_label(name: &str) -> &str {
    name.split('.').next().unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NetbiosNames;

    fn a(s: &str) -> Ipv6Addr {
        s.parse().unwrap()
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn the_mac_in_an_eui64_identifier() {
        assert_eq!(
            eui64_mac(a("fe80::21a:2bff:fe3c:4d5e")),
            Some([0x00, 0x1a, 0x2b, 0x3c, 0x4d, 0x5e])
        );
        assert_eq!(
            eui64_mac(a("fe80::ff:fe00:801")),
            Some([0x02, 0x00, 0x00, 0x00, 0x08, 0x01])
        );
        assert_eq!(eui64_mac(a("fe80::1c2d:3e4f:5a6b:7c8d")), None);
    }

    #[test]
    fn one_device_per_interface_identifier() {
        let answers = BTreeMap::from([
            (a("fe80::ff:fe00:801"), ms(3)),
            (a("fd99:8::ff:fe00:801"), ms(2)),
            (a("fe80::1c2d:3e4f:5a6b:7c8d"), ms(5)),
            (a("2a02:6b8:1:2::1"), ms(1)),
            (a("2a02:6b8:1:2:aaaa:bbbb:cccc:dddd"), ms(9)),
        ]);
        let found = group(&answers);
        assert_eq!(found.len(), 4);
        // Sorted by the first routable address, link-local-only ones last.
        assert_eq!(found[0].addrs, [a("2a02:6b8:1:2::1")]);
        assert_eq!(found[1].addrs, [a("2a02:6b8:1:2:aaaa:bbbb:cccc:dddd")]);
        let paired = &found[2];
        assert_eq!(
            paired.addrs,
            [a("fe80::ff:fe00:801"), a("fd99:8::ff:fe00:801")]
        );
        assert_eq!(paired.rtt, ms(2));
        assert_eq!(paired.mac, Some([2, 0, 0, 0, 8, 1]));
        assert_eq!(
            paired.routable().collect::<Vec<_>>(),
            [a("fd99:8::ff:fe00:801")]
        );
        assert_eq!(found[3].addrs, [a("fe80::1c2d:3e4f:5a6b:7c8d")]);
    }

    #[test]
    fn matched_to_an_ipv4_device_by_name() {
        let mut nas = LanHost::new(Ipv4Addr::new(192, 168, 1, 10));
        nas.name = Some("nas.lan".into());
        let mut pc = LanHost::new(Ipv4Addr::new(192, 168, 1, 20));
        pc.netbios = Some(NetbiosNames {
            name: "DESKTOP-4F2K9".into(),
            group: None,
        });
        let hosts = [nas, pc];
        let mut n = Neighbour6 {
            addrs: vec![a("fd00::10")],
            rtt: ms(1),
            mac: None,
            name: Some("NAS.lan".into()),
        };
        assert_eq!(match_ipv4(&hosts, &n), Some(Ipv4Addr::new(192, 168, 1, 10)));
        n.name = Some("desktop-4f2k9.home.arpa".into());
        assert_eq!(match_ipv4(&hosts, &n), Some(Ipv4Addr::new(192, 168, 1, 20)));
        n.name = Some("printer.lan".into());
        assert_eq!(match_ipv4(&hosts, &n), None);
        n.name = None;
        assert_eq!(match_ipv4(&hosts, &n), None);
    }
}
