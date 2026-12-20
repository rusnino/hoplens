//! LAN and port scan API for Dart — adapters over `hoplens-scan`.

use std::net::{IpAddr, Ipv4Addr};
use std::ops::ControlFlow;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context};
use hoplens_scan as scan;

use super::probe::{parse_target, probe_error};
use super::tls::{tls_report, TlsReport};
use crate::frb_generated::StreamSink;
use crate::stream::errors_to_stream;

/// A local subnet this device can scan.
pub struct LanNetwork {
    pub interface: String,
    /// "Wi-Fi", "Ethernet", "Hotspot" or "VPN".
    pub kind: String,
    /// This device's address and prefix on it.
    pub address: String,
    pub prefix: u8,
    /// What a scan covers: the subnet, or the /24 around `address` when the
    /// subnet is larger.
    pub cidr: String,
    pub hosts: u32,
    /// For a subnet larger than a /24: the wider range the user may pick
    /// instead (the /22 around `address`, or the whole /23).
    pub wide_cidr: Option<String>,
    pub wide_hosts: Option<u32>,
}

/// IPv4 subnets with a private address on Wi-Fi, Ethernet and hotspot
/// interfaces, then VPN subnets (private or 100.64.0.0/10). Cellular and
/// IPv6 networks are not scanned.
pub fn lan_networks() -> anyhow::Result<Vec<LanNetwork>> {
    let interfaces = hoplens_netinfo::interfaces().context("cannot list network interfaces")?;
    Ok(scan::lan_candidates(&interfaces)
        .into_iter()
        .map(|c| LanNetwork {
            cidr: c.cidr(),
            hosts: c.hosts() as u32,
            wide_cidr: c.wide().map(|(n, p)| format!("{n}/{p}")),
            wide_hosts: c
                .wide()
                .and_then(|(n, p)| scan::scan_targets(n, p).ok())
                .map(|t| t.len() as u32),
            interface: c.interface,
            kind: c.kind.to_string(),
            address: c.address.to_string(),
            prefix: c.prefix,
        })
        .collect())
}

pub struct OpenPort {
    pub port: u16,
    /// The service usually on this port.
    pub service: Option<String>,
    /// What the service said first (SSH, FTP, SMTP…), readable part only.
    pub banner: Option<String>,
    pub rtt_ms: f64,
}

pub enum LanPhase {
    /// Pinging every address.
    Ping,
    /// TCP connections to the addresses that ignored ping.
    Tcp,
    /// Service ports of the devices found.
    Services,
    /// Names from the network's resolver.
    Names,
    /// The IPv6 all-nodes ping (ff02::1) on the network's interface, after
    /// the rest; Android only.
    Ipv6,
}

/// A device that answered the IPv6 all-nodes ping.
pub struct LanNeighbour6 {
    /// Link-local first (without its interface zone), then global and
    /// unique-local ones.
    pub addresses: Vec<String>,
    pub rtt_ms: f64,
    /// "00:1a:2b:3c:4d:5e", from an EUI-64 interface identifier.
    pub mac: Option<String>,
    /// The network's DNS name for one of its addresses.
    pub name: Option<String>,
    /// The IPv4 device it also is, matched by that name.
    pub ipv4: Option<String>,
}

/// A device on the local network.
pub struct LanHost {
    pub address: String,
    /// Ping round-trip time; `None` when it ignored ping.
    pub ping_ms: Option<f64>,
    /// Fastest TCP answer (open or closed port).
    pub tcp_ms: Option<f64>,
    pub open_ports: Vec<OpenPort>,
    pub name: Option<String>,
    /// Its NetBIOS computer name and workgroup (Windows, Samba), when it
    /// answered on UDP 137.
    pub netbios_name: Option<String>,
    pub workgroup: Option<String>,
    /// What it probably is, from its open ports (or its NetBIOS answer).
    pub hint: Option<String>,
    /// One of this device's own addresses.
    pub is_self: bool,
}

/// Progress of a LAN scan: `done` of `total` steps of `phase` (addresses
/// while pinging and in TCP, devices after). `host`: a device found, or more
/// known about one (same address again).
pub struct LanEvent {
    pub phase: LanPhase,
    pub done: u32,
    pub total: u32,
    pub host: Option<LanHost>,
    /// At the end of the IPv6 phase: who answered (empty otherwise).
    pub neighbours6: Vec<LanNeighbour6>,
    /// The interface the IPv6 phase asked on ("wlan0").
    pub interface6: Option<String>,
}

/// Scan an IPv4 subnet (at most 1024 addresses, e.g. "192.168.1.0/24").
/// Stops when the Dart side stops listening.
pub fn lan_scan(cidr: String, events: StreamSink<LanEvent>) -> anyhow::Result<()> {
    errors_to_stream(&events, || lan_scan_to(cidr, &events))
}

fn lan_scan_to(cidr: String, events: &StreamSink<LanEvent>) -> anyhow::Result<()> {
    let (network, prefix) =
        scan::parse_cidr(&cidr).ok_or_else(|| anyhow!("not an IPv4 subnet: {cidr}"))?;
    let own: Vec<IpAddr> = hoplens_netinfo::interfaces()
        .map(|list| {
            list.into_iter()
                .flat_map(|i| i.addrs)
                .map(|a| a.ip)
                .collect()
        })
        .unwrap_or_default();
    let (mut phase, mut done, mut total) = (scan::LanPhase::Ping, 0, 0);
    let mut stopped = false;
    let hosts = scan::scan_lan(network, prefix, &scan::LanOptions::default(), |e| {
        let host = match e {
            scan::LanEvent::Phase {
                phase: p,
                done: d,
                total: t,
            } => {
                (phase, done, total) = (p, d, t);
                None
            }
            scan::LanEvent::Host(h) => Some(to_host(h, &own)),
        };
        let event = LanEvent {
            phase: match phase {
                scan::LanPhase::Ping => LanPhase::Ping,
                scan::LanPhase::Tcp => LanPhase::Tcp,
                scan::LanPhase::Services => LanPhase::Services,
                scan::LanPhase::Names => LanPhase::Names,
            },
            done: done as u32,
            total: total as u32,
            host,
            neighbours6: Vec::new(),
            interface6: None,
        };
        match events.add(event) {
            Ok(()) => ControlFlow::Continue(()),
            Err(_) => {
                stopped = true;
                ControlFlow::Break(())
            }
        }
    })
    .map_err(|e| probe_error(IpAddr::V4(first_host(network)), e))?;
    if !stopped && !cfg!(target_os = "ios") {
        neighbours6(network, prefix, &hosts, events);
    }
    Ok(())
}

/// The IPv6 phase: who answers the all-nodes ping on the interface of the
/// scanned network. Not on iOS: multicast needs Apple's entitlement there
/// (docs/scanning.md). Nothing when the interface has no IPv6.
fn neighbours6(
    network: Ipv4Addr,
    prefix: u8,
    hosts: &[scan::LanHost],
    events: &StreamSink<LanEvent>,
) {
    let mask = u32::MAX.checked_shl(32 - u32::from(prefix)).unwrap_or(0);
    let Some(iface) = hoplens_netinfo::interfaces().ok().and_then(|list| {
        list.into_iter().find(|i| {
            i.addrs.iter().any(|a| match a.ip {
                IpAddr::V4(v4) => u32::from(v4) & mask == u32::from(network) & mask,
                IpAddr::V6(_) => false,
            })
        })
    }) else {
        return;
    };
    let own: Vec<std::net::Ipv6Addr> = iface
        .addrs
        .iter()
        .filter_map(|a| match a.ip {
            IpAddr::V6(v6) => Some(v6),
            IpAddr::V4(_) => None,
        })
        .collect();
    if own.is_empty() || iface.loopback {
        return;
    }
    let event = |done: u32, neighbours6: Vec<LanNeighbour6>| LanEvent {
        phase: LanPhase::Ipv6,
        done,
        total: 1,
        host: None,
        neighbours6,
        interface6: Some(iface.name.clone()),
    };
    if events.add(event(0, Vec::new())).is_err() {
        return;
    }
    let found =
        scan::ipv6_neighbours(&iface.name, &own, &scan::Lan6Options::default()).unwrap_or_default();
    let list = found
        .iter()
        .map(|n| LanNeighbour6 {
            addresses: n.addrs.iter().map(ToString::to_string).collect(),
            rtt_ms: ms(n.rtt),
            mac: n.mac.as_ref().map(scan::format_mac),
            name: n.name.clone(),
            ipv4: scan::match_ipv4(hosts, n).map(|a| a.to_string()),
        })
        .collect();
    let _ = events.add(event(1, list));
}

fn first_host(network: Ipv4Addr) -> Ipv4Addr {
    Ipv4Addr::from(u32::from(network).saturating_add(1))
}

fn to_host(h: &scan::LanHost, own: &[IpAddr]) -> LanHost {
    LanHost {
        address: h.ip.to_string(),
        ping_ms: h.ping_rtt.map(ms),
        tcp_ms: h.tcp_rtt.map(ms),
        open_ports: h
            .open_ports
            .iter()
            .map(|&(port, rtt)| OpenPort {
                port,
                service: scan::service_name(port).map(str::to_string),
                banner: None,
                rtt_ms: ms(rtt),
            })
            .collect(),
        name: h.name.clone(),
        netbios_name: h.netbios.as_ref().map(|n| n.name.clone()),
        workgroup: h.netbios.as_ref().and_then(|n| n.group.clone()),
        hint: scan::device_hint(&h.open())
            .or(h.netbios.as_ref().map(|_| "Windows or Samba (NetBIOS)"))
            .map(str::to_string),
        is_self: own.contains(&IpAddr::V4(h.ip)),
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// The common ports (about 100 services), ascending.
pub fn common_ports() -> Vec<u16> {
    scan::common_ports()
}

/// Parse a port list such as "22, 80, 8000-8100" (at most 4096 ports); the
/// error says what is wrong.
pub fn parse_ports(spec: String) -> anyhow::Result<Vec<u16>> {
    scan::parse_ports(&spec).map_err(|e| anyhow!("{e}"))
}

/// What an open web or TLS port answered, asked after the scan.
pub struct PortWeb {
    pub port: u16,
    /// The HTTP status of `GET /`.
    pub status: Option<u16>,
    /// The `Server` header.
    pub server: Option<String>,
    /// Where a redirect points.
    pub location: Option<String>,
    /// The TLS check of the port (HTTPS, IMAPS…).
    pub tls: Option<TlsReport>,
}

/// Progress of a port scan; `open_port` is set once for each open port,
/// `web` once for each web or TLS port that answered.
pub struct PortScanEvent {
    pub done: u32,
    pub total: u32,
    pub open: u32,
    /// Answered with a reset: the host is up, nothing listens.
    pub closed: u32,
    /// No answer in time (a firewall drops the probes).
    pub filtered: u32,
    /// No route, the host is down, or refused locally.
    pub unreachable: u32,
    pub open_port: Option<OpenPort>,
    /// Web and TLS ports still being asked, after the scan.
    pub web_pending: u32,
    pub web: Option<PortWeb>,
}

/// TCP connect scan of `ports` on `target` (an IP address): at most 64
/// connections at once and 250 new ones a second. Then the open web and TLS
/// ports are asked what they are (`GET /`, a TLS check), as `host` when the
/// user gave a name. Stops when the Dart side stops listening.
pub fn scan_ports(
    target: String,
    host: Option<String>,
    ports: Vec<u16>,
    events: StreamSink<PortScanEvent>,
) -> anyhow::Result<()> {
    errors_to_stream(&events, || scan_ports_to(target, host, ports, &events))
}

fn scan_ports_to(
    target: String,
    host: Option<String>,
    ports: Vec<u16>,
    events: &StreamSink<PortScanEvent>,
) -> anyhow::Result<()> {
    let ip = parse_target(&target)?;
    if ports.is_empty() || ports.len() > scan::MAX_PORTS {
        return Err(anyhow!(
            "{} ports; one scan covers 1 to {}",
            ports.len(),
            scan::MAX_PORTS
        ));
    }
    let total = ports.len() as u32;
    let mut e = PortScanEvent {
        done: 0,
        total,
        open: 0,
        closed: 0,
        filtered: 0,
        unreachable: 0,
        open_port: None,
        web_pending: 0,
        web: None,
    };
    let mut last = Instant::now();
    let mut open = Vec::new();
    let mut stopped = false;
    scan::scan_ports(ip, &ports, &scan::ScanOptions::for_target(ip), |r| {
        e.done += 1;
        let mut open_port = None;
        match &r.state {
            scan::PortState::Open { rtt, banner } => {
                e.open += 1;
                open.push(r.port);
                open_port = Some(OpenPort {
                    port: r.port,
                    service: scan::service_name(r.port).map(str::to_string),
                    banner: banner.clone(),
                    rtt_ms: ms(*rtt),
                });
            }
            scan::PortState::Closed { .. } => e.closed += 1,
            scan::PortState::Filtered => e.filtered += 1,
            scan::PortState::Unreachable => e.unreachable += 1,
        }
        // Every open port, and progress about ten times a second.
        if open_port.is_none() && e.done < total && last.elapsed() < Duration::from_millis(100) {
            return ControlFlow::Continue(());
        }
        last = Instant::now();
        let event = PortScanEvent {
            open_port,
            ..clone_counts(&e)
        };
        match events.add(event) {
            Ok(()) => ControlFlow::Continue(()),
            Err(_) => {
                stopped = true;
                ControlFlow::Break(())
            }
        }
    })
    .map_err(|err| probe_error(ip, err))?;
    // iOS refuses every connection to the local network without the Local
    // Network permission: say so instead of a list of unreachable ports.
    if e.unreachable == total {
        return Err(probe_error(
            ip,
            std::io::Error::from_raw_os_error(unreachable_errno()),
        ));
    }
    if !stopped {
        ask_web_ports(ip, host.as_deref(), &open, &mut e, events);
    }
    Ok(())
}

/// The open web and TLS ports, asked what they are.
fn ask_web_ports(
    ip: IpAddr,
    host: Option<&str>,
    open: &[u16],
    e: &mut PortScanEvent,
    events: &StreamSink<PortScanEvent>,
) {
    let asked = open
        .iter()
        .filter(|&&p| scan::web_kind(p).is_some())
        .count() as u32;
    if asked == 0 {
        return;
    }
    // A name only: an address is what the scan already has.
    let host = host
        .map(str::trim)
        .filter(|h| !h.is_empty() && h.parse::<IpAddr>().is_err());
    e.web_pending = asked;
    if events.add(clone_counts(e)).is_err() {
        return;
    }
    let trust = crate::device_trust::trust();
    scan::web_answers_trusting(ip, host, open, scan::WEB_TIMEOUT, &trust, |a| {
        e.web_pending = e.web_pending.saturating_sub(1);
        let event = PortScanEvent {
            web: Some(PortWeb {
                port: a.port,
                status: a.http.as_ref().map(|h| h.status),
                server: a.http.as_ref().and_then(|h| h.server.clone()),
                location: a.http.as_ref().and_then(|h| h.location.clone()),
                tls: a.tls.as_ref().map(tls_report),
            }),
            ..clone_counts(e)
        };
        match events.add(event) {
            Ok(()) => ControlFlow::Continue(()),
            Err(_) => ControlFlow::Break(()),
        }
    });
    e.web_pending = 0;
    let _ = events.add(clone_counts(e));
}

fn clone_counts(e: &PortScanEvent) -> PortScanEvent {
    PortScanEvent {
        done: e.done,
        total: e.total,
        open: e.open,
        closed: e.closed,
        filtered: e.filtered,
        unreachable: e.unreachable,
        open_port: None,
        web_pending: e.web_pending,
        web: None,
    }
}

/// EHOSTUNREACH.
const fn unreachable_errno() -> i32 {
    if cfg!(any(target_os = "ios", target_os = "macos")) {
        65
    } else {
        113
    }
}
