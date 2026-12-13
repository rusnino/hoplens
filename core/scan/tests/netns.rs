//! Port and LAN scans against real Linux network stacks. Needs the topology
//! from `core/probe/tests/netns-topology.sh` and runs inside the client
//! namespace (as root, for the listener on port 8080):
//!
//!     sudo ./probe/tests/netns-topology.sh up
//!     sudo ip netns exec hl-client env HOPLENS_NETNS=1 cargo test -p hoplens-scan --test netns

use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, TcpListener};
use std::ops::ControlFlow;

use hoplens_scan::{scan_lan, scan_ports, LanEvent, LanOptions, LanPhase, PortState, ScanOptions};

const CLIENT: Ipv4Addr = Ipv4Addr::new(10, 99, 1, 2);
const R1: Ipv4Addr = Ipv4Addr::new(10, 99, 1, 1);
const QUIET: Ipv4Addr = Ipv4Addr::new(10, 99, 1, 20);
const SERVER: Ipv4Addr = Ipv4Addr::new(10, 99, 3, 2);

fn enabled() -> bool {
    std::env::var("HOPLENS_NETNS").as_deref() == Ok("1")
}

/// A listener on the client that greets like an SSH server.
fn greeter(port: u16) -> u16 {
    let listener = TcpListener::bind((CLIENT, port)).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let _ = s.write_all(b"SSH-2.0-HopLensTest\r\n");
        }
    });
    port
}

#[test]
fn port_scan_tells_open_closed_and_filtered() {
    if !enabled() {
        return;
    }
    let server = IpAddr::V4(SERVER);
    // Nothing listens on the server: 80 resets, 81 is dropped by nftables.
    let r = scan_ports(server, &[80, 81], &ScanOptions::for_target(server), |_| {
        ControlFlow::Continue(())
    })
    .unwrap();
    assert!(matches!(r[0].state, PortState::Closed { .. }), "{r:?}");
    assert_eq!(r[1].state, PortState::Filtered);

    let open = greeter(0);
    let client = IpAddr::V4(CLIENT);
    let r = scan_ports(client, &[open], &ScanOptions::for_target(client), |_| {
        ControlFlow::Continue(())
    })
    .unwrap();
    match &r[0].state {
        PortState::Open { banner, .. } => {
            assert_eq!(banner.as_deref(), Some("SSH-2.0-HopLensTest"));
        }
        s => panic!("{s:?}"),
    }
}

/// The client's /24 holds r1 (answers ping), the client itself (ping, and
/// a service on 8080) and r1's quiet address (no ping, but TCP resets).
#[test]
fn lan_scan_finds_devices_that_ignore_ping() {
    if !enabled() {
        return;
    }
    greeter(8080);
    let opts = LanOptions {
        names: None,
        ..LanOptions::default()
    };
    let mut phases = Vec::new();
    let mut updates = 0;
    let hosts = scan_lan(Ipv4Addr::new(10, 99, 1, 0), 24, &opts, |e| {
        match e {
            LanEvent::Phase { phase, done, total } => {
                assert!(done <= total);
                if phases.last() != Some(&phase) {
                    phases.push(phase);
                }
            }
            LanEvent::Host(_) => updates += 1,
        }
        ControlFlow::Continue(())
    })
    .unwrap();
    assert_eq!(
        phases,
        vec![LanPhase::Ping, LanPhase::Tcp, LanPhase::Services]
    );

    let ips: Vec<Ipv4Addr> = hosts.iter().map(|h| h.ip).collect();
    assert_eq!(ips, vec![R1, CLIENT, QUIET]);
    let [r1, client, quiet] = &hosts[..] else {
        unreachable!()
    };
    assert!(r1.ping_rtt.is_some());
    assert!(client.ping_rtt.is_some());
    assert_eq!(client.open(), vec![8080]);
    assert!(quiet.ping_rtt.is_none(), "{quiet:?}");
    assert!(quiet.tcp_rtt.is_some(), "found by its TCP resets");
    assert!(quiet.open().is_empty());
    assert!(updates >= 4);
}
