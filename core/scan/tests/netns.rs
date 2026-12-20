//! Port and LAN scans against real Linux network stacks. Needs the topology
//! from `core/probe/tests/netns-topology.sh` and runs inside the client
//! namespace (as root, for the listener on port 8080):
//!
//!     sudo ./probe/tests/netns-topology.sh up
//!     sudo ip netns exec hl-client env HOPLENS_NETNS=1 cargo test -p hoplens-scan --test netns

use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, TcpListener};
use std::ops::ControlFlow;

use hoplens_scan::{
    ipv6_neighbours, match_ipv4, scan_lan, scan_ports, Lan6Options, LanEvent, LanOptions, LanPhase,
    PortState, ScanOptions,
};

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
        netbios: None,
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

/// A wider scan (a /22, 1022 addresses) covers the routers' links beyond
/// the client's /24 too: every address that answers is found, in order.
#[test]
fn a_wide_scan_covers_a_22() {
    if !enabled() {
        return;
    }
    let opts = LanOptions {
        names: None,
        netbios: None,
        ..LanOptions::default()
    };
    let started = std::time::Instant::now();
    let hosts = scan_lan(Ipv4Addr::new(10, 99, 0, 0), 22, &opts, |_| {
        ControlFlow::Continue(())
    })
    .unwrap();
    let ips: Vec<Ipv4Addr> = hosts.iter().map(|h| h.ip).collect();
    for want in [
        R1,
        CLIENT,
        QUIET,
        Ipv4Addr::new(10, 99, 2, 1), // r1 toward r2
        Ipv4Addr::new(10, 99, 2, 2), // r2
        SERVER,
    ] {
        assert!(ips.contains(&want), "{want} missing: {ips:?}");
    }
    assert!(ips.windows(2).all(|w| w[0] < w[1]), "{ips:?}");
    assert!(started.elapsed().as_secs() < 90, "{:?}", started.elapsed());
}

/// A NetBIOS stand-in on the client's port 137 (the tests run as root in
/// the client namespace) answers Node Status with a computer name and a
/// workgroup; the LAN scan's names phase picks them up for the client.
#[test]
fn lan_scan_reads_netbios_names() {
    if !enabled() {
        return;
    }
    let server = std::net::UdpSocket::bind((CLIENT, 137)).unwrap();
    std::thread::spawn(move || {
        let mut buf = [0u8; 512];
        while let Ok((n, from)) = server.recv_from(&mut buf) {
            if n < 50 {
                continue;
            }
            let id = u16::from_be_bytes([buf[0], buf[1]]);
            let mut p = Vec::new();
            p.extend_from_slice(&id.to_be_bytes());
            p.extend_from_slice(&[0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0]);
            p.extend_from_slice(&buf[12..46]); // the queried name
            p.extend_from_slice(&[0, 0x21, 0, 1, 0, 0, 0, 0]);
            p.extend_from_slice(&((1 + 2 * 18) as u16).to_be_bytes());
            p.push(2);
            for (name, flags) in [("HL-CLIENT", 0x0400u16), ("LABGROUP", 0x8400)] {
                let mut e = [b' '; 15];
                e[..name.len()].copy_from_slice(name.as_bytes());
                p.extend_from_slice(&e);
                p.push(0x00);
                p.extend_from_slice(&flags.to_be_bytes());
            }
            let _ = server.send_to(&p, from);
        }
    });
    let opts = LanOptions {
        names: Some(std::time::Duration::from_millis(300)),
        netbios: Some(std::time::Duration::from_secs(1)),
        ..LanOptions::default()
    };
    let hosts = scan_lan(Ipv4Addr::new(10, 99, 1, 0), 24, &opts, |_| {
        ControlFlow::Continue(())
    })
    .unwrap();
    let client = hosts.iter().find(|h| h.ip == CLIENT).unwrap();
    let nb = client.netbios.as_ref().expect("the stand-in answered");
    assert_eq!(nb.name, "HL-CLIENT");
    assert_eq!(nb.group.as_deref(), Some("LABGROUP"));
    // r1 has no NetBIOS: nothing for it.
    let r1 = hosts.iter().find(|h| h.ip == R1).unwrap();
    assert_eq!(r1.netbios, None);
}

/// The all-nodes ping on the jumbo LAN: the big host once, its link-local
/// and unique-local addresses together with the MAC of its EUI-64
/// identifier; the small host from both its addresses, its unique-local one
/// named and matched to its IPv4 address by that name.
#[test]
fn ipv6_neighbours_on_the_lan() {
    if !enabled() || !std::path::Path::new("/proc/sys/net/ipv6").exists() {
        return;
    }
    let own: Vec<std::net::Ipv6Addr> = hoplens_netinfo::interfaces()
        .unwrap()
        .into_iter()
        .filter(|i| i.name == "c2")
        .flat_map(|i| i.addrs)
        .filter_map(|a| match a.ip {
            IpAddr::V6(v6) => Some(v6),
            IpAddr::V4(_) => None,
        })
        .collect();
    assert!(own.contains(&"fd99:8::2".parse().unwrap()), "{own:?}");
    let found = ipv6_neighbours("c2", &own, &Lan6Options::default()).unwrap();
    let big = found
        .iter()
        .find(|n| n.addrs.contains(&"fd99:8::ff:fe00:801".parse().unwrap()))
        .unwrap_or_else(|| panic!("the big host answers: {found:?}"));
    assert_eq!(
        big.addrs,
        [
            "fe80::ff:fe00:801".parse::<std::net::Ipv6Addr>().unwrap(),
            "fd99:8::ff:fe00:801".parse().unwrap()
        ]
    );
    assert_eq!(big.mac, Some([0x02, 0, 0, 0, 0x08, 0x01]));
    let small = found
        .iter()
        .find(|n| n.addrs.contains(&"fd99:8::3".parse().unwrap()))
        .unwrap_or_else(|| panic!("the small host answers: {found:?}"));
    assert_eq!(small.name.as_deref(), Some("hl-small.lan"));
    assert!(
        found
            .iter()
            .any(|n| n.addrs.iter().all(|a| a.is_unicast_link_local())),
        "the small host's link-local address answers on its own: {found:?}"
    );
    // Its own addresses are left out.
    assert!(found
        .iter()
        .all(|n| n.addrs.iter().all(|a| !own.contains(a))));

    let hosts = scan_lan(
        Ipv4Addr::new(10, 99, 8, 0),
        24,
        &LanOptions::default(),
        |_| ControlFlow::Continue(()),
    )
    .unwrap();
    assert_eq!(match_ipv4(&hosts, small), Some(Ipv4Addr::new(10, 99, 8, 3)));
    assert_eq!(match_ipv4(&hosts, big), None);
}
