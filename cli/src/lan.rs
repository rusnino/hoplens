//! `hoplens lan`: the devices on a local network, as the app's LAN scan
//! (core/scan, docs/scanning.md): a ping sweep, TCP on the addresses that
//! ignore ping, the service ports of each device found, names from the
//! network's DNS and NetBIOS, then the IPv6 neighbours that answer the
//! all-nodes ping (ff02::1) on the same interface. No raw sockets, no root.

use std::io::IsTerminal;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::ops::ControlFlow;
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use anyhow::anyhow;
use clap::Args;
use hoplens_netinfo::Interface;
use hoplens_scan::{self as scan, LanCandidate, LanEvent, LanHost, LanPhase, Neighbour6};
use serde::Serialize;

use crate::text::cell;

/// Milliseconds, to the microsecond, as the app writes them.
fn ms(d: Duration) -> f64 {
    (crate::text::ms(d) * 1000.0).round() / 1000.0
}

#[derive(Args, Debug)]
pub struct LanArgs {
    /// The IPv4 network to scan, such as 192.168.1.0/24 (at most a /22).
    /// By default the first Wi-Fi or Ethernet network this computer is on
    /// (a VPN's when there is no other): its subnet, or the /24 around this
    /// computer when the subnet is larger.
    pub network: Option<String>,
    /// The network of this interface: en0, eth0, wlan0, "Wi-Fi".
    #[arg(short = 'i', long, conflicts_with = "network")]
    pub interface: Option<String>,
    /// For a subnet larger than a /24: the /22 around this computer (1022
    /// addresses, about half a minute), or the whole subnet when smaller.
    #[arg(long, conflicts_with = "network")]
    pub wide: bool,
    /// Skip the IPv6 neighbours.
    #[arg(long)]
    pub no_ipv6: bool,
}

#[derive(Serialize)]
struct Port {
    port: u16,
    service: Option<&'static str>,
    /// The scan reads no banners; kept for the app's field.
    banner: Option<String>,
}

#[derive(Serialize)]
struct Netbios {
    name: String,
    workgroup: Option<String>,
}

#[derive(Serialize)]
struct Host {
    address: Ipv4Addr,
    name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    netbios: Option<Netbios>,
    /// What it probably is, from its open ports or its NetBIOS answer.
    hint: Option<&'static str>,
    this_device: bool,
    ping_ms: Option<f64>,
    tcp_ms: Option<f64>,
    open_ports: Vec<Port>,
}

#[derive(Serialize)]
struct Neighbour {
    /// Link-local first, then global and unique-local ones.
    addresses: Vec<Ipv6Addr>,
    name: Option<String>,
    /// The IPv4 device it also is, matched by its name.
    ipv4: Option<Ipv4Addr>,
    /// From an EUI-64 interface identifier.
    mac: Option<String>,
    ping_ms: f64,
}

#[derive(Serialize)]
struct Neighbours {
    interface: String,
    neighbours: Vec<Neighbour>,
}

#[derive(Serialize)]
struct Report {
    format: &'static str,
    network: String,
    interface: Option<String>,
    /// The first router toward the internet (a TTL 1 probe).
    router: Option<IpAddr>,
    hosts: Vec<Host>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ipv6_neighbours: Option<Neighbours>,
    /// Why the IPv6 neighbours were not asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    ipv6_note: Option<String>,
}

pub fn run(args: &LanArgs, json: bool) -> anyhow::Result<ExitCode> {
    let interfaces = hoplens_netinfo::interfaces()
        .map_err(|e| anyhow!("cannot list network interfaces: {e}"))?;
    let (network, prefix, interface) = choose(args, &interfaces)?;
    let targets = scan::scan_targets(network, prefix)?;
    let cidr = format!("{network}/{prefix}");
    let own: Vec<IpAddr> = interfaces
        .iter()
        .flat_map(|i| &i.addrs)
        .map(|a| a.ip)
        .collect();
    let progress = !json && std::io::stderr().is_terminal();
    if !json {
        let on = interface
            .as_deref()
            .map(|i| format!(" on {i}"))
            .unwrap_or_default();
        println!("Scanning {cidr}{on}: {} addresses", targets.len());
    }
    // The router is asked meanwhile: one probe, a second at most.
    let router = thread::spawn(first_router);
    let mut phase = None;
    let hosts = scan::scan_lan(network, prefix, &scan::LanOptions::default(), |e| {
        if let LanEvent::Phase {
            phase: p, total, ..
        } = e
        {
            if progress && phase != Some(p) {
                eprintln!("  {}", phase_text(p, total));
            }
            phase = Some(p);
        }
        ControlFlow::Continue(())
    })
    .map_err(|e| crate::errors::probe_error(IpAddr::V4(first_host(network)), e))?;
    let router = router.join().ok().flatten();

    let (ipv6_neighbours, ipv6_note) = if args.no_ipv6 {
        (None, None)
    } else {
        match interface
            .as_deref()
            .and_then(|n| interfaces.iter().find(|i| i.name == n))
        {
            None => (
                None,
                Some("no interface of this computer is on that network".into()),
            ),
            Some(i) => {
                if progress {
                    eprintln!("  Asking the IPv6 neighbours (ff02::1) on {}", i.name);
                }
                neighbours6(i, &hosts)
            }
        }
    };

    let report = Report {
        format: "hoplens-lan/1",
        network: cidr,
        interface,
        router,
        hosts: hosts.iter().map(|h| host(h, &own)).collect(),
        ipv6_neighbours,
        ipv6_note,
    };
    if json {
        crate::print_json(&report)?;
    } else {
        print_text(&report);
    }
    Ok(ExitCode::SUCCESS)
}

/// The network, its prefix and the interface on it: the one given, the
/// interface's, or the first candidate (Wi-Fi and Ethernet before VPNs).
fn choose(
    args: &LanArgs,
    interfaces: &[Interface],
) -> anyhow::Result<(Ipv4Addr, u8, Option<String>)> {
    if let Some(n) = &args.network {
        let (network, prefix) = scan::parse_cidr(n)
            .ok_or_else(|| anyhow!("{n}: not an IPv4 network such as 192.168.1.0/24"))?;
        return Ok((network, prefix, interface_on(interfaces, network, prefix)));
    }
    let candidates = scan::lan_candidates(interfaces);
    let c: &LanCandidate = match &args.interface {
        Some(name) => candidates
            .iter()
            .find(|c| c.interface.eq_ignore_ascii_case(name))
            .ok_or_else(|| {
                anyhow!(
                    "{name} has no private IPv4 network to scan{}",
                    names(&candidates)
                )
            })?,
        None => candidates.first().ok_or_else(|| {
            anyhow!(
                "no Wi-Fi, Ethernet or VPN network with a private IPv4 address to scan (mobile data \
                 and IPv6-only networks are not scanned); name one: hoplens lan 192.168.1.0/24"
            )
        })?,
    };
    let (network, prefix) = match c.wide() {
        Some(wide) if args.wide => wide,
        _ => (c.network, c.scan_prefix),
    };
    Ok((network, prefix, Some(c.interface.clone())))
}

/// "; these have one: en0 (192.168.1.0/24), utun4 (100.64.0.0/24)".
fn names(candidates: &[LanCandidate]) -> String {
    if candidates.is_empty() {
        return String::new();
    }
    let list: Vec<String> = candidates
        .iter()
        .map(|c| format!("{} ({})", c.interface, c.cidr()))
        .collect();
    format!("; these have one: {}", list.join(", "))
}

/// The interface with an IPv4 address in `network`/`prefix`.
fn interface_on(interfaces: &[Interface], network: Ipv4Addr, prefix: u8) -> Option<String> {
    let mask = u32::MAX.checked_shl(32 - u32::from(prefix)).unwrap_or(0);
    interfaces
        .iter()
        .find(|i| {
            i.addrs.iter().any(|a| match a.ip {
                IpAddr::V4(v4) => u32::from(v4) & mask == u32::from(network) & mask,
                IpAddr::V6(_) => false,
            })
        })
        .map(|i| i.name.clone())
}

fn first_host(network: Ipv4Addr) -> Ipv4Addr {
    Ipv4Addr::from(u32::from(network).saturating_add(1))
}

/// The router on the first hop: a TTL 1 probe toward a public address,
/// IPv4 first, as the app does.
fn first_router() -> Option<IpAddr> {
    let seq = 0xf000 | (std::process::id() as u16 & 0x0fff);
    [
        IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1)),
        IpAddr::V6(Ipv6Addr::new(0x2606, 0x4700, 0x4700, 0, 0, 0, 0, 0x1111)),
    ]
    .into_iter()
    .find_map(|to| {
        match hoplens_probe::ping(to, seq, Some(1), Duration::from_secs(1)).ok()? {
            hoplens_probe::Outcome::TimeExceeded { from, .. }
            | hoplens_probe::Outcome::Unreachable { from, .. } => Some(from),
            _ => None,
        }
    })
}

fn phase_text(p: LanPhase, total: usize) -> String {
    match p {
        LanPhase::Ping => format!("Pinging {total} addresses"),
        LanPhase::Tcp => format!("Trying TCP on {total} addresses that ignore ping"),
        LanPhase::Services => format!("Checking the services of {total} devices"),
        LanPhase::Names => format!("Looking up the names of {total} devices"),
    }
}

fn host(h: &LanHost, own: &[IpAddr]) -> Host {
    Host {
        address: h.ip,
        name: h.name.clone(),
        netbios: h.netbios.as_ref().map(|n| Netbios {
            name: n.name.clone(),
            workgroup: n.group.clone(),
        }),
        hint: scan::device_hint(&h.open())
            .or(h.netbios.as_ref().map(|_| "Windows or Samba (NetBIOS)")),
        this_device: own.contains(&IpAddr::V4(h.ip)),
        ping_ms: h.ping_rtt.map(ms),
        tcp_ms: h.tcp_rtt.map(ms),
        open_ports: h
            .open_ports
            .iter()
            .map(|&(port, _)| Port {
                port,
                service: scan::service_name(port),
                banner: None,
            })
            .collect(),
    }
}

/// The all-nodes ping on `iface` from each of its prefixes, the IPv4
/// devices matched by name. A note instead where it cannot be sent
/// (Windows; an interface without IPv6).
fn neighbours6(iface: &Interface, hosts: &[LanHost]) -> (Option<Neighbours>, Option<String>) {
    let own: Vec<Ipv6Addr> = iface
        .addrs
        .iter()
        .filter_map(|a| match a.ip {
            IpAddr::V6(v6) => Some(v6),
            IpAddr::V4(_) => None,
        })
        .collect();
    if own.is_empty() {
        return (None, Some(format!("{} has no IPv6 address", iface.name)));
    }
    match scan::ipv6_neighbours(&iface.name, &own, &scan::Lan6Options::default()) {
        Ok(found) => (
            Some(Neighbours {
                interface: iface.name.clone(),
                neighbours: found.iter().map(|n| neighbour(n, hosts)).collect(),
            }),
            None,
        ),
        Err(e) => (None, Some(format!("not asked: {e}"))),
    }
}

fn neighbour(n: &Neighbour6, hosts: &[LanHost]) -> Neighbour {
    Neighbour {
        addresses: n.addrs.clone(),
        name: n.name.clone(),
        ipv4: scan::match_ipv4(hosts, n),
        mac: n.mac.as_ref().map(scan::format_mac),
        ping_ms: ms(n.rtt),
    }
}

fn print_text(r: &Report) {
    if let Some(gw) = r.router {
        println!("Router: {gw}");
    }
    if !r.hosts.is_empty() {
        let rows: Vec<[String; 5]> = r
            .hosts
            .iter()
            .map(|h| {
                let mut address = h.address.to_string();
                if h.this_device {
                    address.push_str(" (this computer)");
                } else if r.router == Some(IpAddr::V4(h.address)) {
                    address.push_str(" (router)");
                }
                [
                    address,
                    h.name
                        .clone()
                        .or_else(|| h.netbios.as_ref().map(|n| n.name.clone()))
                        .unwrap_or_default(),
                    h.hint.unwrap_or("").to_owned(),
                    cell(h.ping_ms),
                    h.open_ports
                        .iter()
                        .map(|p| p.port.to_string())
                        .collect::<Vec<_>>()
                        .join(" "),
                ]
            })
            .collect();
        print_table(
            &["Address", "Name", "Looks like", "Ping ms", "Open ports"],
            &rows,
        );
    }
    let ignored = r.hosts.iter().filter(|h| h.ping_ms.is_none()).count();
    let mut line = format!(
        "{} device{} on {}",
        r.hosts.len(),
        if r.hosts.len() == 1 { "" } else { "s" },
        r.network
    );
    if ignored > 0 {
        line.push_str(&format!(", {ignored} found by TCP (they ignore ping)"));
    }
    println!("{line}");
    match (&r.ipv6_neighbours, &r.ipv6_note) {
        (Some(n), _) => {
            println!();
            println!(
                "IPv6 neighbours on {} (ff02::1): {}",
                n.interface,
                n.neighbours.len()
            );
            if !n.neighbours.is_empty() {
                let rows: Vec<[String; 5]> = n
                    .neighbours
                    .iter()
                    .map(|x| {
                        let also = [
                            x.ipv4.map(|v4| format!("also {v4}")),
                            x.mac.as_ref().map(|m| format!("MAC {m}")),
                        ]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join(", ");
                        [
                            x.addresses
                                .iter()
                                .map(ToString::to_string)
                                .collect::<Vec<_>>()
                                .join(", "),
                            x.name.clone().unwrap_or_default(),
                            also,
                            format!("{:.1}", x.ping_ms),
                            String::new(),
                        ]
                    })
                    .collect();
                print_table(&["Addresses", "Name", "Also", "Ping ms", ""], &rows);
            }
        }
        (None, Some(note)) => println!("IPv6 neighbours: {note}"),
        (None, None) => {}
    }
}

/// Columns padded to their widest cell; the numeric fourth right-aligned,
/// an empty last column left out.
fn print_table(head: &[&str; 5], rows: &[[String; 5]]) {
    let mut width = head.map(str::len);
    for r in rows {
        for (w, c) in width.iter_mut().zip(r) {
            *w = (*w).max(c.chars().count());
        }
    }
    let line = |c: [&str; 5]| {
        let mut out = format!(
            "{:<w0$}  {:<w1$}  {:<w2$}  {:>w3$}",
            c[0],
            c[1],
            c[2],
            c[3],
            w0 = width[0],
            w1 = width[1],
            w2 = width[2],
            w3 = width[3]
        );
        if !c[4].is_empty() || !head[4].is_empty() {
            out.push_str("  ");
            out.push_str(c[4]);
        }
        out.trim_end().to_owned()
    };
    println!("{}", line(*head));
    for r in rows {
        println!(
            "{}",
            line([&r[0], &r[1], &r[2], &r[3], &r[4]].map(String::as_str))
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(interface: &str, address: [u8; 4], prefix: u8) -> LanCandidate {
        let address = Ipv4Addr::from(address);
        let scan_prefix = prefix.max(scan::MAX_SCAN_PREFIX);
        let mask = u32::MAX << (32 - scan_prefix);
        LanCandidate {
            interface: interface.into(),
            kind: "Wi-Fi",
            address,
            prefix,
            network: Ipv4Addr::from(u32::from(address) & mask),
            scan_prefix,
        }
    }

    #[test]
    fn hosts_as_the_app_writes_them() {
        let mut h = LanHost {
            ip: Ipv4Addr::new(192, 168, 1, 20),
            ping_rtt: Some(Duration::from_micros(1500)),
            tcp_rtt: None,
            open_ports: vec![(445, Duration::from_millis(2))],
            name: None,
            netbios: Some(scan::NetbiosNames {
                name: "DESKTOP-1".into(),
                group: Some("WORKGROUP".into()),
            }),
        };
        let own = [IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20))];
        let j = serde_json::to_value(host(&h, &own)).unwrap();
        assert_eq!(j["address"], "192.168.1.20");
        assert_eq!(j["this_device"], true);
        assert_eq!(j["ping_ms"], 1.5);
        assert_eq!(j["netbios"]["workgroup"], "WORKGROUP");
        assert_eq!(j["open_ports"][0]["port"], 445);
        assert!(j["hint"].is_string());
        h.netbios = None;
        let j = serde_json::to_value(host(&h, &[])).unwrap();
        assert!(j.get("netbios").is_none());
        assert_eq!(j["this_device"], false);
    }

    #[test]
    fn candidates_named_in_an_error() {
        assert_eq!(names(&[]), "");
        assert_eq!(
            names(&[
                candidate("en0", [192, 168, 1, 20], 24),
                candidate("utun4", [100, 64, 0, 7], 10)
            ]),
            "; these have one: en0 (192.168.1.0/24), utun4 (100.64.0.0/24)"
        );
    }

    #[test]
    fn a_network_given_or_chosen() {
        let args = |network: Option<&str>, interface: Option<&str>, wide: bool| LanArgs {
            network: network.map(str::to_owned),
            interface: interface.map(str::to_owned),
            wide,
            no_ipv6: false,
        };
        let (n, p, _) = choose(&args(Some("10.0.5.77/23"), None, false), &[]).unwrap();
        assert_eq!((n, p), (Ipv4Addr::new(10, 0, 4, 0), 23));
        assert!(choose(&args(Some("10.0.5.0/33"), None, false), &[]).is_err());
        let err = choose(&args(None, None, false), &[])
            .unwrap_err()
            .to_string();
        assert!(err.contains("hoplens lan 192.168.1.0/24"), "{err}");
    }
}
