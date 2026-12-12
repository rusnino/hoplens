//! Path monitor against the real routed topology from
//! `core/probe/tests/netns-topology.sh`. Runs only with HOPLENS_NETNS=1.

#![cfg(any(target_os = "linux", target_os = "android"))]

use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use hoplens_monitor::{Monitor, MonitorOptions};

#[test]
fn monitor_tracks_every_hop_of_the_path() {
    if std::env::var("HOPLENS_NETNS").as_deref() != Ok("1") {
        eprintln!("skipping: set HOPLENS_NETNS=1 and run inside hl-client netns");
        return;
    }
    let server = Ipv4Addr::new(10, 99, 3, 2);
    let mut m = Monitor::new(
        server,
        MonitorOptions {
            max_hops: 10,
            timeout: Duration::from_millis(500),
            history: 50,
        },
    );
    for _ in 0..5 {
        m.round().unwrap();
    }
    for h in m.hops() {
        eprintln!(
            "{:>2} {:?} loss {:.0}% avg {:?}",
            h.ttl,
            h.address(),
            h.stats.loss_pct(),
            h.stats.avg_ms()
        );
    }
    assert_eq!(m.target_ttl(), Some(3));
    let addrs: Vec<_> = m.hops().iter().map(|h| h.address()).collect();
    assert_eq!(
        addrs,
        vec![
            Some(IpAddr::from([10, 99, 1, 1])),
            Some(IpAddr::from([10, 99, 2, 2])),
            Some(IpAddr::V4(server)),
        ]
    );
    for h in m.hops() {
        assert_eq!(h.history.len(), h.stats.sent() as usize);
        // Allow for an occasional ICMP rate-limit drop.
        assert!(
            h.stats.loss_pct() <= 20.0,
            "hop {} loss {}",
            h.ttl,
            h.stats.loss_pct()
        );
    }
    assert!(m.events().is_empty(), "{:?}", m.events());
}
