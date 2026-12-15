//! Traceroute against a real routed topology built by `netns-topology.sh`.
//! Runs only when HOPLENS_NETNS=1 (i.e. inside the hl-client namespace);
//! otherwise each test returns early.

#![cfg(any(target_os = "linux", target_os = "android"))]

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::ops::ControlFlow;
use std::time::Duration;

use hoplens_probe::{
    link_mtu, locate_black_hole, path_mtu, ping, ping_v4, probe_hop, probe_hop_flows_with,
    probe_hop_multipath, resolve_with, sweep, traceroute, traceroute_v4, Family, MultipathOptions,
    Outcome, PathFlow, PmtuOptions, SweepOptions, TraceOptions, TraceProtocol,
};

const R1: Ipv4Addr = Ipv4Addr::new(10, 99, 1, 1);
const R2: Ipv4Addr = Ipv4Addr::new(10, 99, 2, 2);
const SERVER: Ipv4Addr = Ipv4Addr::new(10, 99, 3, 2);
const NO_ROUTE: Ipv4Addr = Ipv4Addr::new(10, 99, 9, 9);
/// On the client's jumbo LAN: a host that takes 9000 bytes, and one whose
/// switch port takes 1500.
const JUMBO: Ipv4Addr = Ipv4Addr::new(10, 99, 8, 1);
const JUMBO_DROPPED: Ipv4Addr = Ipv4Addr::new(10, 99, 8, 3);
/// On r1, ignores ping (see netns-topology.sh).
const QUIET: Ipv4Addr = Ipv4Addr::new(10, 99, 1, 20);
/// Reached through r2 or r2b, chosen per flow by r1 (see netns-topology.sh).
const BALANCED: Ipv4Addr = Ipv4Addr::new(10, 99, 6, 1);
const R2B: Ipv4Addr = Ipv4Addr::new(10, 99, 4, 2);

const R1_V6: Ipv6Addr = Ipv6Addr::new(0xfd99, 1, 0, 0, 0, 0, 0, 1);
const R2_V6: Ipv6Addr = Ipv6Addr::new(0xfd99, 2, 0, 0, 0, 0, 0, 2);
const SERVER_V6: Ipv6Addr = Ipv6Addr::new(0xfd99, 3, 0, 0, 0, 0, 0, 2);
const NO_ROUTE_V6: Ipv6Addr = Ipv6Addr::new(0xfd99, 9, 0, 0, 0, 0, 0, 9);
const BALANCED_V6: Ipv6Addr = Ipv6Addr::new(0xfd99, 6, 0, 0, 0, 0, 0, 1);
const R2B_V6: Ipv6Addr = Ipv6Addr::new(0xfd99, 4, 0, 0, 0, 0, 0, 2);

/// IPv6 tests need a kernel with IPv6 (CI runners have it).
fn enabled_v6() -> bool {
    if !enabled() {
        return false;
    }
    let on = std::path::Path::new("/proc/net/if_inet6").exists();
    if !on {
        eprintln!("skipping: no IPv6 in this kernel");
    }
    on
}

fn enabled() -> bool {
    let on = std::env::var("HOPLENS_NETNS").as_deref() == Ok("1");
    if !on {
        eprintln!("skipping: set HOPLENS_NETNS=1 and run inside hl-client netns");
    }
    on
}

#[test]
fn a_name_resolves_to_the_chosen_ip_version() {
    if !enabled() {
        return;
    }
    // Names from /etc/netns/hl-client/hosts (netns-topology.sh).
    let v4 = IpAddr::V4(SERVER);
    assert_eq!(resolve_with("hl-server", Family::V4).unwrap(), v4);
    assert_eq!(resolve_with("hl-server4", Family::Auto).unwrap(), v4);
    if std::path::Path::new("/proc/net/if_inet6").exists() {
        let v6 = IpAddr::V6(SERVER_V6);
        assert_eq!(resolve_with("hl-server", Family::V6).unwrap(), v6);
        let auto = resolve_with("hl-server", Family::Auto).unwrap();
        assert!(auto == v4 || auto == v6, "{auto}");
    }
}

#[test]
fn ttl_1_gets_time_exceeded_from_first_router() {
    if !enabled() {
        return;
    }
    let out = ping_v4(SERVER, 100, Some(1), Duration::from_secs(2)).unwrap();
    assert!(
        matches!(out, Outcome::TimeExceeded { from, .. } if from == IpAddr::V4(R1)),
        "got {out:?}"
    );
}

#[test]
fn traceroute_finds_both_routers_and_target() {
    if !enabled() {
        return;
    }
    let opts = TraceOptions {
        max_hops: 8,
        probes_per_hop: 2,
        timeout: Duration::from_secs(2),
    };
    let hops = traceroute_v4(SERVER, &opts).unwrap();
    for h in &hops {
        eprintln!("{:>2}  {:?}", h.ttl, h.probes);
    }
    assert_eq!(hops.len(), 3, "client → r1 → r2 → server");
    assert_eq!(hops[0].responders(), vec![IpAddr::V4(R1)]);
    assert_eq!(hops[1].responders(), vec![IpAddr::V4(R2)]);
    assert_eq!(hops[2].responders(), vec![IpAddr::V4(SERVER)]);
    assert!(hops[2]
        .probes
        .iter()
        .all(|p| matches!(p, Outcome::EchoReply { .. })));
}

#[test]
fn parallel_probes_in_one_hop_are_matched_to_their_own_replies() {
    if !enabled() {
        return;
    }
    let opts = TraceOptions {
        max_hops: 8,
        probes_per_hop: 5,
        timeout: Duration::from_secs(2),
    };
    let hop = probe_hop(IpAddr::V4(SERVER), 2, 1000, &opts).unwrap();
    assert_eq!(hop.ttl, 2);
    assert_eq!(hop.probes.len(), 5);
    // The property under test: every reply that arrives is attributed to the
    // right hop. Routers may still drop an ICMP error from a burst (global
    // rate limit), so tolerate one missing reply.
    let answered: Vec<_> = hop.probes.iter().filter(|p| p.rtt().is_some()).collect();
    assert!(
        answered
            .iter()
            .all(|p| matches!(p, Outcome::TimeExceeded { from, .. } if *from == IpAddr::V4(R2))),
        "got {:?}",
        hop.probes
    );
    assert!(answered.len() >= 4, "too many lost: {:?}", hop.probes);
}

#[test]
fn unroutable_target_reports_unreachable() {
    if !enabled() {
        return;
    }
    // r1 has no route to 10.99.9.0/24 → ICMP Destination Unreachable (net).
    // Linux rate-limits these per source (inet_peer token bucket), and a
    // fresh peer can start without tokens — so allow a few spaced attempts,
    // exactly like a real traceroute through a rate-limiting router.
    let mut last = Outcome::Timeout;
    for attempt in 0..4u16 {
        last = ping_v4(NO_ROUTE, 200 + attempt, None, Duration::from_secs(1)).unwrap();
        if matches!(last, Outcome::Unreachable { .. }) {
            break;
        }
    }
    assert!(
        matches!(last, Outcome::Unreachable { from, code: 0, .. } if from == IpAddr::V4(R1)),
        "got {last:?}"
    );
}

#[test]
fn v6_hop_limit_1_gets_time_exceeded_from_first_router() {
    if !enabled_v6() {
        return;
    }
    let out = ping(IpAddr::V6(SERVER_V6), 300, Some(1), Duration::from_secs(2)).unwrap();
    assert!(
        matches!(out, Outcome::TimeExceeded { from, .. } if from == IpAddr::V6(R1_V6)),
        "got {out:?}"
    );
}

#[test]
fn v6_traceroute_finds_both_routers_and_target() {
    if !enabled_v6() {
        return;
    }
    let opts = TraceOptions {
        max_hops: 8,
        probes_per_hop: 2,
        timeout: Duration::from_secs(2),
    };
    let hops = traceroute(IpAddr::V6(SERVER_V6), &opts).unwrap();
    for h in &hops {
        eprintln!("{:>2}  {:?}", h.ttl, h.probes);
    }
    assert_eq!(hops.len(), 3, "client → r1 → r2 → server");
    assert_eq!(hops[0].responders(), vec![IpAddr::V6(R1_V6)]);
    assert_eq!(hops[1].responders(), vec![IpAddr::V6(R2_V6)]);
    assert_eq!(hops[2].responders(), vec![IpAddr::V6(SERVER_V6)]);
    assert!(hops[2]
        .probes
        .iter()
        .all(|p| matches!(p, Outcome::EchoReply { .. })));
}

#[test]
fn v6_unroutable_target_reports_unreachable() {
    if !enabled_v6() {
        return;
    }
    // r1 has no route to fd99:9::/64 → ICMPv6 Destination Unreachable,
    // code 0 (no route). Rate-limited per peer like IPv4, so retry.
    let mut last = Outcome::Timeout;
    for attempt in 0..4u16 {
        last = ping(
            IpAddr::V6(NO_ROUTE_V6),
            400 + attempt,
            None,
            Duration::from_secs(1),
        )
        .unwrap();
        if matches!(last, Outcome::Unreachable { .. }) {
            break;
        }
    }
    assert!(
        matches!(last, Outcome::Unreachable { from, code: 0, .. } if from == IpAddr::V6(R1_V6)),
        "got {last:?}"
    );
}

/// The r1 ── r2 link has MTU 1400: r1 reports "Fragmentation Needed".
#[test]
fn path_mtu_through_the_narrow_link() {
    if !enabled() {
        return;
    }
    let r = path_mtu(IpAddr::V4(SERVER), &PmtuOptions::default()).unwrap();
    assert_eq!(r.mtu, Some(1400), "{r:#?}");
    assert!(r.exact && !r.black_hole && !r.local_limit, "{r:#?}");
    assert_eq!(r.reported_mtu, Some(1400), "{r:#?}");
    assert_eq!(r.reported_by, Some(IpAddr::V4(R1)), "{r:#?}");
}

#[test]
fn path_mtu_to_the_next_router_is_the_link_mtu() {
    if !enabled() {
        return;
    }
    let r = path_mtu(IpAddr::V4(R1), &PmtuOptions::default()).unwrap();
    assert_eq!(r.mtu, Some(1500), "{r:#?}");
    assert!(r.exact && r.reported_by.is_none(), "{r:#?}");
}

#[test]
fn path_mtu_v6_through_the_narrow_link() {
    if !enabled_v6() {
        return;
    }
    let r = path_mtu(IpAddr::V6(SERVER_V6), &PmtuOptions::default()).unwrap();
    assert_eq!(r.mtu, Some(1400), "{r:#?}");
    assert!(r.exact && !r.black_hole, "{r:#?}");
    assert_eq!(r.reported_by, Some(IpAddr::V6(R1_V6)), "{r:#?}");
}

#[test]
fn path_mtu_on_a_jumbo_lan() {
    if !enabled() {
        return;
    }
    let opts = PmtuOptions::default();
    assert_eq!(link_mtu(IpAddr::V4(JUMBO)), Some(9000));
    let r = path_mtu(IpAddr::V4(JUMBO), &opts).unwrap();
    assert_eq!(
        (r.mtu, r.exact, r.black_hole, r.link_mtu),
        (Some(9000), true, false, Some(9000)),
        "{r:#?}"
    );
    // The switch drops larger frames silently: about 1500, found as a black
    // hole. A Linux bridge lets a VLAN tag's 4 bytes more through
    // (`is_skb_forwardable`), so 1504 passes on most kernels.
    let r = path_mtu(IpAddr::V4(JUMBO_DROPPED), &opts).unwrap();
    assert!(
        matches!(r.mtu, Some(1500..=1504)) && r.exact && r.black_hole,
        "{r:#?}"
    );
    assert_eq!(r.link_mtu, Some(9000));
    // Without jumbo, or toward a host whose route has a 1500 link: 1500.
    let plain = PmtuOptions {
        jumbo: false,
        ..PmtuOptions::default()
    };
    let r = path_mtu(IpAddr::V4(JUMBO), &plain).unwrap();
    assert_eq!((r.mtu, r.link_mtu), (Some(1500), None), "{r:#?}");
    assert_eq!(link_mtu(IpAddr::V4(SERVER)), Some(1500));
}

#[test]
fn path_mtu_of_an_unreachable_target_is_unknown() {
    if !enabled() {
        return;
    }
    let opts = PmtuOptions {
        timeout: Duration::from_millis(300),
        tries: 1,
        ..PmtuOptions::default()
    };
    let r = path_mtu(IpAddr::V4(NO_ROUTE), &opts).unwrap();
    assert_eq!(r.mtu, None, "{r:#?}");
}

const T: Duration = Duration::from_secs(1);

/// Paris: the probes of one flow all take the same path, while different
/// flows are spread over both routers of the load-balanced hop.
fn paris_keeps_each_flow_on_one_path(
    protocol: TraceProtocol,
    target: IpAddr,
    r2: IpAddr,
    r2b: IpAddr,
) {
    let mut seen = Vec::new();
    for (i, flow) in (FLOWS + 100..FLOWS + 116).enumerate() {
        let seq = 100 + 3 * i as u16;
        let hop = probe_hop_flows_with(protocol, target, 2, seq, &[flow; 3], T).unwrap();
        let responders = hop.responders();
        assert_eq!(responders.len(), 1, "flow {flow:#x}: {:?}", hop.probes);
        if !seen.contains(&responders[0]) {
            seen.push(responders[0]);
        }
    }
    seen.sort();
    let mut both = vec![r2, r2b];
    both.sort();
    assert_eq!(seen, both, "16 flows should use both paths");
}

#[test]
fn paris_flows_stay_on_one_path() {
    if !enabled() {
        return;
    }
    for protocol in [TraceProtocol::Icmp, TraceProtocol::Udp] {
        paris_keeps_each_flow_on_one_path(
            protocol,
            IpAddr::V4(BALANCED),
            IpAddr::V4(R2),
            IpAddr::V4(R2B),
        );
    }
}

#[test]
fn paris_flows_stay_on_one_path_v6() {
    if !enabled_v6() {
        return;
    }
    for protocol in [TraceProtocol::Icmp, TraceProtocol::Udp] {
        paris_keeps_each_flow_on_one_path(
            protocol,
            IpAddr::V6(BALANCED_V6),
            IpAddr::V6(R2_V6),
            IpAddr::V6(R2B_V6),
        );
    }
}

/// A UDP trace: Time Exceeded from each router, the target's Port
/// Unreachable counted as its reply.
fn udp_trace_reaches_the_target(target: IpAddr, r1: IpAddr) {
    let flow = FLOWS + 200;
    let udp = TraceProtocol::Udp;
    let first = probe_hop_flows_with(udp, target, 1, 500, &[flow; 3], T).unwrap();
    assert_eq!(first.responders(), [r1], "{:?}", first.probes);
    assert!(matches!(first.probes[0], Outcome::TimeExceeded { .. }));
    assert!(!first.is_final());
    let last = probe_hop_flows_with(udp, target, 3, 510, &[flow; 3], T).unwrap();
    assert_eq!(last.responders(), [target], "{:?}", last.probes);
    assert!(
        last.probes
            .iter()
            .all(|p| matches!(p, Outcome::EchoReply { .. })),
        "{:?}",
        last.probes
    );
    assert!(last.is_final());
}

#[test]
fn udp_trace_reaches_the_target_v4() {
    if !enabled() {
        return;
    }
    udp_trace_reaches_the_target(IpAddr::V4(BALANCED), IpAddr::V4(R1));
}

#[test]
fn udp_trace_reaches_the_target_v6() {
    if !enabled_v6() {
        return;
    }
    udp_trace_reaches_the_target(IpAddr::V6(BALANCED_V6), IpAddr::V6(R1_V6));
}

/// The path monitor's flow: one socket probes every TTL of the balanced
/// path, round after round, and all of it stays on one path; other flows
/// take the other path.
fn one_path_flow_keeps_every_ttl_on_one_path(target: IpAddr, r2: IpAddr, r2b: IpAddr) {
    let mut seen = Vec::new();
    for (i, flow) in (FLOWS + 200..FLOWS + 208).enumerate() {
        let path = PathFlow::open(target, flow).unwrap();
        let mut at_hop_2 = Vec::new();
        for round in 0..5u16 {
            let seq = 500 + 100 * i as u16 + 3 * round;
            let out = path.probe(&[1, 2, 3], seq, T).unwrap();
            assert_eq!(out[2].from(), Some(target), "round {round}: {out:?}");
            at_hop_2.extend(out[1].from());
        }
        at_hop_2.dedup();
        assert_eq!(at_hop_2.len(), 1, "flow {flow}: hop 2 was {at_hop_2:?}");
        // The bind worked: the probes carried the flow id itself.
        assert_eq!(path.identifier(), flow);
        if !seen.contains(&at_hop_2[0]) {
            seen.push(at_hop_2[0]);
        }
    }
    seen.sort();
    let mut both = vec![r2, r2b];
    both.sort();
    assert_eq!(seen, both, "8 flows should use both paths");
}

#[test]
fn a_path_flow_stays_on_one_path() {
    if !enabled() {
        return;
    }
    one_path_flow_keeps_every_ttl_on_one_path(
        IpAddr::V4(BALANCED),
        IpAddr::V4(R2),
        IpAddr::V4(R2B),
    );
}

#[test]
fn a_path_flow_stays_on_one_path_v6() {
    if !enabled_v6() {
        return;
    }
    one_path_flow_keeps_every_ttl_on_one_path(
        IpAddr::V6(BALANCED_V6),
        IpAddr::V6(R2_V6),
        IpAddr::V6(R2B_V6),
    );
}

/// A PMTU black hole: r2 drops forwarded packets over 1200 bytes to this
/// address without any ICMP report (netns-topology.sh).
const BLACK_HOLE: Ipv4Addr = Ipv4Addr::new(10, 99, 7, 1);
const BLACK_HOLE_V6: Ipv6Addr = Ipv6Addr::new(0xfd99, 7, 0, 0, 0, 0, 0, 1);

/// The search finds the limit by timeouts and calls it a black hole; the
/// hop-by-hop probes then show large packets reaching r2 and vanishing
/// after it.
fn black_hole_is_located_after_r2(target: IpAddr, r1: IpAddr, r2: IpAddr) {
    let opts = PmtuOptions::default();
    let r = path_mtu(target, &opts).unwrap();
    assert_eq!(r.mtu, Some(1200), "{r:?}");
    assert!(r.black_hole && r.exact, "{r:?}");
    // r1 does report its 1400-byte link; below that, r2 drops silently.
    assert_eq!((r.reported_by, r.reported_mtu), (Some(r1), Some(1400)));

    let t = locate_black_hole(target, 1200, 1201, 10, &opts)
        .unwrap()
        .expect("Don't Fragment is available on Linux");
    assert_eq!(t.hops.len(), 3, "{:?}", t.hops);
    assert_eq!(t.hops[0].responder(), Some(r1));
    assert_eq!(t.hops[1].responder(), Some(r2));
    assert_eq!(t.reached, Some((2, r2)), "{:?}", t.hops);
    assert_eq!(t.lost_at, Some(3), "{:?}", t.hops);
}

#[test]
fn a_black_hole_is_located_hop_by_hop() {
    if !enabled() {
        return;
    }
    black_hole_is_located_after_r2(IpAddr::V4(BLACK_HOLE), IpAddr::V4(R1), IpAddr::V4(R2));
}

#[test]
fn a_black_hole_is_located_hop_by_hop_v6() {
    if !enabled_v6() {
        return;
    }
    black_hole_is_located_after_r2(
        IpAddr::V6(BLACK_HOLE_V6),
        IpAddr::V6(R1_V6),
        IpAddr::V6(R2_V6),
    );
}

/// Why the app keeps a list of the flow ids its sockets hold: Linux lets a
/// second ping socket bind an id another holds (so a flow's path does not
/// change), but delivers the replies to the newest socket only. If this
/// test fails, the kernel changed and docs/probing.md needs a look.
#[test]
fn a_shared_flow_id_sends_replies_to_the_newest_socket() {
    if !enabled() {
        return;
    }
    let any = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), FLOWS + 900);
    let open = || {
        let s = socket2::Socket::new(
            socket2::Domain::IPV4,
            socket2::Type::DGRAM,
            Some(socket2::Protocol::ICMPV4),
        )
        .unwrap();
        s.bind(&any.into())
            .expect("a second bind to the id succeeds");
        let s: std::net::UdpSocket = s.into();
        s.set_read_timeout(Some(Duration::from_millis(500)))
            .unwrap();
        s
    };
    let older = open();
    let newer = open();
    let echo = [8u8, 0, 0, 0, 0, 0, 0, 9, 1, 2, 3, 4];
    older
        .send_to(&echo, SocketAddr::new(IpAddr::V4(R1), 0))
        .unwrap();
    let mut buf = [0u8; 64];
    assert!(
        older.recv_from(&mut buf).is_err(),
        "the sender lost its reply"
    );
    assert!(
        newer.recv_from(&mut buf).is_ok(),
        "the newest socket got it"
    );
}

/// Flow ids in the ephemeral range, as the app uses them.
const FLOWS: u16 = 40000;

/// Multipath discovery finds both routers of hop 2 and stops by the MDA rule.
fn multipath_finds_both_routers(
    protocol: TraceProtocol,
    target: IpAddr,
    r1: IpAddr,
    r2: IpAddr,
    r2b: IpAddr,
) {
    let opts = MultipathOptions {
        protocol,
        ..MultipathOptions::default()
    };
    let first = probe_hop_multipath(target, 1, 1000, FLOWS, &opts).unwrap();
    assert_eq!(first.probes.len(), 6, "one router: 6 probes");
    let routers = first.routers();
    assert_eq!(routers.len(), 1, "{first:?}");
    assert_eq!((routers[0].address, routers[0].flows.len()), (r1, 6));
    assert!(!first.is_final());

    let second = probe_hop_multipath(target, 2, 2000, FLOWS, &opts).unwrap();
    let mut routers: Vec<IpAddr> = second.routers().iter().map(|r| r.address).collect();
    routers.sort();
    let mut both = vec![r2, r2b];
    both.sort();
    assert_eq!(routers, both, "{second:?}");
    assert_eq!(second.probes.len(), 11, "two routers: 11 probes");
    assert_eq!(second.lost(), 0);

    // The same flow ids again take the same paths.
    let again = probe_hop_multipath(target, 2, 3000, FLOWS, &opts).unwrap();
    for (a, b) in second.probes.iter().zip(&again.probes) {
        assert_eq!(a.flow, b.flow);
        assert_eq!(a.outcome.from(), b.outcome.from(), "flow {:#x}", a.flow);
    }

    let last = probe_hop_multipath(target, 3, 4000, FLOWS, &opts).unwrap();
    assert!(last.is_final(), "{last:?}");
    let routers = last.routers();
    assert_eq!(routers.len(), 1);
    assert_eq!(routers[0].address, target);
}

#[test]
fn multipath_discovery_finds_every_router() {
    if !enabled() {
        return;
    }
    for protocol in [TraceProtocol::Icmp, TraceProtocol::Udp] {
        multipath_finds_both_routers(
            protocol,
            IpAddr::V4(BALANCED),
            IpAddr::V4(R1),
            IpAddr::V4(R2),
            IpAddr::V4(R2B),
        );
    }
}

#[test]
fn multipath_discovery_finds_every_router_v6() {
    if !enabled_v6() {
        return;
    }
    for protocol in [TraceProtocol::Icmp, TraceProtocol::Udp] {
        multipath_finds_both_routers(
            protocol,
            IpAddr::V6(BALANCED_V6),
            IpAddr::V6(R1_V6),
            IpAddr::V6(R2_V6),
            IpAddr::V6(R2B_V6),
        );
    }
}

/// One sweep finds every address that answers ping; the quiet one, a dead
/// address on the client's subnet and one without a route stay silent.
#[test]
fn sweep_finds_who_answers_ping() {
    if !enabled() {
        return;
    }
    let dead = Ipv4Addr::new(10, 99, 1, 99);
    let targets: Vec<IpAddr> = [R1, R2, SERVER, QUIET, dead, NO_ROUTE]
        .iter()
        .map(|&a| IpAddr::V4(a))
        .collect();
    let mut replies = Vec::new();
    let rtts = sweep(&targets, &SweepOptions::default(), |i, _| {
        replies.push(i);
        ControlFlow::Continue(())
    })
    .unwrap();
    replies.sort();
    assert_eq!(replies, vec![0, 1, 2]);
    assert!(rtts[..3].iter().all(Option::is_some), "{rtts:?}");
    assert!(rtts[3..].iter().all(Option::is_none), "{rtts:?}");
}
