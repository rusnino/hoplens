//! Traceroute against a real routed topology built by `netns-topology.sh`.
//! Runs only when HOPLENS_NETNS=1 (i.e. inside the hl-client namespace);
//! otherwise each test returns early.

#![cfg(any(target_os = "linux", target_os = "android"))]

use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use hoplens_probe::{ping_v4, probe_hop, traceroute_v4, Outcome, TraceOptions};

const R1: Ipv4Addr = Ipv4Addr::new(10, 99, 1, 1);
const R2: Ipv4Addr = Ipv4Addr::new(10, 99, 2, 2);
const SERVER: Ipv4Addr = Ipv4Addr::new(10, 99, 3, 2);
const NO_ROUTE: Ipv4Addr = Ipv4Addr::new(10, 99, 9, 9);

fn enabled() -> bool {
    let on = std::env::var("HOPLENS_NETNS").as_deref() == Ok("1");
    if !on {
        eprintln!("skipping: set HOPLENS_NETNS=1 and run inside hl-client netns");
    }
    on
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
    let hop = probe_hop(SERVER, 2, 1000, &opts).unwrap();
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
