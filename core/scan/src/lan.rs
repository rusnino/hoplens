//! LAN scan: the devices of the local IPv4 subnet, found without raw sockets
//! or the ARP table (both mobile platforms hide ARP entries and MAC
//! addresses from apps).
//!
//! 1. **Ping** every address (ICMP sweep, two rounds).
//! 2. **TCP**: addresses that stayed silent get connections to a few ports
//!    devices commonly have; a reset counts as an answer, so devices that
//!    ignore ping (Windows, sleeping iPhones) still show up.
//! 3. **Services**: every device found gets a check of more ports, which
//!    gives a hint of what it is.
//! 4. **Names** from the system resolver: the router's DNS (DHCP leases) or
//!    multicast DNS on Apple platforms.

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::net::{IpAddr, Ipv4Addr};
use std::ops::ControlFlow;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use hoplens_netinfo::{Interface, Scope};
use hoplens_probe::{sweep, SweepOptions};

use crate::netbios::NetbiosNames;
use crate::tcp::{scan_all_with, PortResult, PortState, ScanOptions};

/// Subnets larger than this are scanned in the /24 around the device...
pub const MAX_SCAN_PREFIX: u8 = 24;

/// ...or, when the user asks for more, in the /22 around it (1022
/// addresses, about half a minute), or the whole subnet if that is smaller.
pub const WIDE_SCAN_PREFIX: u8 = 22;

/// Tried on silent addresses: web, SSH, file sharing, iPhone sync.
pub const LIVENESS_PORTS: [u16; 5] = [80, 443, 22, 445, 62078];

/// Checked on every device found; [`crate::device_hint`] reads them.
pub const SERVICE_PORTS: [u16; 16] = [
    22, 53, 80, 443, 445, 554, 631, 3389, 7000, 8008, 8080, 8123, 8291, 8728, 9100, 62078,
];

/// A subnet this device can scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanCandidate {
    pub interface: String,
    /// "Wi-Fi", "Ethernet", "Hotspot" or "VPN".
    pub kind: &'static str,
    pub address: Ipv4Addr,
    pub prefix: u8,
    /// The range a scan covers by default: the subnet, or the /24 around
    /// `address`.
    pub network: Ipv4Addr,
    pub scan_prefix: u8,
}

impl LanCandidate {
    /// Addresses a scan probes.
    pub fn hosts(&self) -> usize {
        host_range(self.network, self.scan_prefix).count()
    }

    pub fn cidr(&self) -> String {
        format!("{}/{}", self.network, self.scan_prefix)
    }

    /// The wider range for a subnet larger than a /24: the /22 around this
    /// device, or the whole /23. `None` when the default covers the subnet.
    pub fn wide(&self) -> Option<(Ipv4Addr, u8)> {
        (self.prefix < MAX_SCAN_PREFIX).then(|| {
            let prefix = self.prefix.max(WIDE_SCAN_PREFIX);
            (network_of(self.address, prefix), prefix)
        })
    }
}

/// What an interface is, by its name; `None` for cellular and others, which
/// are not scanned.
pub fn interface_kind(name: &str) -> Option<&'static str> {
    const VPN: [&str; 6] = ["utun", "tun", "wg", "wt", "tailscale", "ppp"];
    if name.starts_with("wlan") || name == "en0" {
        // en0 is the Wi-Fi interface on iPhone and iPad.
        Some("Wi-Fi")
    } else if name.starts_with("en") || name.starts_with("eth") {
        Some("Ethernet")
    } else if name.starts_with("bridge") || name.starts_with("ap") || name.starts_with("swlan") {
        Some("Hotspot")
    } else if VPN.iter().any(|p| name.starts_with(p)) {
        // WireGuard (wg*), NetBird (wt*), Tailscale, Android's VpnService
        // (tun*), iOS network extensions (utun*), PPP-based VPNs.
        Some("VPN")
    } else {
        None
    }
}

/// IPv4 subnets this device can scan, on interfaces that are up: private
/// ones on Wi-Fi, Ethernet and hotspot interfaces, then a VPN's own subnet
/// (private, or in 100.64.0.0/10 as NetBird and Tailscale use). A carrier's
/// address space is not "your network" and stays out.
pub fn lan_candidates(interfaces: &[Interface]) -> Vec<LanCandidate> {
    let mut out = Vec::new();
    for i in interfaces.iter().filter(|i| i.up && !i.loopback) {
        let Some(kind) = interface_kind(&i.name) else {
            continue;
        };
        for a in &i.addrs {
            let IpAddr::V4(v4) = a.ip else { continue };
            let scope = Scope::of(a.ip);
            let ours = scope == Scope::Private || (kind == "VPN" && scope == Scope::Cgnat);
            if !ours || a.prefix_len > 30 || a.prefix_len < 8 {
                continue;
            }
            let scan_prefix = a.prefix_len.max(MAX_SCAN_PREFIX);
            out.push(LanCandidate {
                interface: i.name.clone(),
                kind,
                address: v4,
                prefix: a.prefix_len,
                network: network_of(v4, scan_prefix),
                scan_prefix,
            });
        }
    }
    // The local networks first; a VPN's after them.
    out.sort_by_key(|c| c.kind == "VPN");
    out
}

/// `192.168.1.0/24` → (192.168.1.0, 24); the address is masked.
pub fn parse_cidr(s: &str) -> Option<(Ipv4Addr, u8)> {
    let (a, p) = s.trim().split_once('/').unwrap_or((s.trim(), "32"));
    let prefix: u8 = p.parse().ok().filter(|&p| p <= 32)?;
    let addr: Ipv4Addr = a.parse().ok()?;
    Some((network_of(addr, prefix), prefix))
}

fn network_of(a: Ipv4Addr, prefix: u8) -> Ipv4Addr {
    let mask = if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix)
    };
    Ipv4Addr::from(u32::from(a) & mask)
}

/// The addresses of a subnet a scan probes: all but the network and
/// broadcast addresses (a /31 or /32 keeps them all).
fn host_range(network: Ipv4Addr, prefix: u8) -> impl Iterator<Item = Ipv4Addr> {
    let base = u32::from(network_of(network, prefix));
    let size = 1u64 << (32 - u32::from(prefix));
    let (first, last) = if size <= 2 {
        (0, size - 1)
    } else {
        (1, size - 2)
    };
    (first..=last).map(move |i| Ipv4Addr::from(base + i as u32))
}

/// The addresses to probe; a range may hold at most 1024.
pub fn scan_targets(network: Ipv4Addr, prefix: u8) -> io::Result<Vec<Ipv4Addr>> {
    if prefix < 22 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("a /{prefix} is too large to scan; at most a /22"),
        ));
    }
    Ok(host_range(network, prefix).collect())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LanPhase {
    Ping,
    Tcp,
    Services,
    Names,
}

/// A device found on the network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanHost {
    pub ip: Ipv4Addr,
    /// Round-trip time of its ping reply; `None` when it ignored ping.
    pub ping_rtt: Option<Duration>,
    /// Its fastest TCP answer (an open or a closed port).
    pub tcp_rtt: Option<Duration>,
    /// Open ports with their connect time, ascending.
    pub open_ports: Vec<(u16, Duration)>,
    pub name: Option<String>,
    /// Its NetBIOS computer name and workgroup (Windows, Samba).
    pub netbios: Option<NetbiosNames>,
}

impl LanHost {
    pub(crate) fn new(ip: Ipv4Addr) -> Self {
        Self {
            ip,
            ping_rtt: None,
            tcp_rtt: None,
            open_ports: Vec::new(),
            name: None,
            netbios: None,
        }
    }

    /// Open port numbers, ascending.
    pub fn open(&self) -> Vec<u16> {
        self.open_ports.iter().map(|&(p, _)| p).collect()
    }

    /// Record one TCP result; `true` when it changed what is known.
    fn record(&mut self, r: &PortResult) -> bool {
        let rtt = match r.state {
            PortState::Open { rtt, .. } | PortState::Closed { rtt } => rtt,
            _ => return false,
        };
        let mut changed = false;
        if self.tcp_rtt.is_none_or(|t| rtt < t) {
            changed = self.tcp_rtt.is_none();
            self.tcp_rtt = Some(rtt);
        }
        if matches!(r.state, PortState::Open { .. }) {
            if let Err(at) = self.open_ports.binary_search_by_key(&r.port, |&(p, _)| p) {
                self.open_ports.insert(at, (r.port, rtt));
                changed = true;
            }
        }
        changed
    }
}

pub enum LanEvent<'a> {
    /// Progress: `done` of `total` steps of `phase` (addresses for Ping and
    /// TCP, devices for Services and Names).
    Phase {
        phase: LanPhase,
        done: usize,
        total: usize,
    },
    /// A device was found or more is known about it.
    Host(&'a LanHost),
}

#[derive(Debug, Clone)]
pub struct LanOptions {
    pub sweep: SweepOptions,
    pub tcp: ScanOptions,
    /// Look names up, each for at most this long.
    pub names: Option<Duration>,
    /// Ask every device for its NetBIOS names (UDP 137), waiting this long
    /// for all answers; part of the names phase.
    pub netbios: Option<Duration>,
}

impl Default for LanOptions {
    fn default() -> Self {
        Self {
            sweep: SweepOptions::default(),
            tcp: ScanOptions {
                timeout: Duration::from_millis(500),
                concurrency: 96,
                interval: Duration::from_millis(1),
                banner: None,
            },
            names: Some(Duration::from_secs(2)),
            netbios: Some(Duration::from_secs(1)),
        }
    }
}

/// Scan `network/prefix`; `on_event` follows the progress and may stop the
/// scan with `Break`. Returns the devices found, by address.
pub fn scan_lan(
    network: Ipv4Addr,
    prefix: u8,
    opts: &LanOptions,
    mut on_event: impl FnMut(LanEvent) -> ControlFlow<()>,
) -> io::Result<Vec<LanHost>> {
    let targets = scan_targets(network, prefix)?;
    crate::raise_fd_limit();
    let mut hosts: BTreeMap<Ipv4Addr, LanHost> = BTreeMap::new();
    let done = |hosts: BTreeMap<Ipv4Addr, LanHost>| Ok(hosts.into_values().collect());
    let n = targets.len();

    // 1. Ping.
    if on_event(LanEvent::Phase {
        phase: LanPhase::Ping,
        done: 0,
        total: n,
    })
    .is_break()
    {
        return done(hosts);
    }
    let addrs: Vec<IpAddr> = targets.iter().map(|&a| IpAddr::V4(a)).collect();
    let mut stopped = false;
    let rtts = sweep(&addrs, &opts.sweep, |i, rtt| {
        let h = hosts
            .entry(targets[i])
            .or_insert_with(|| LanHost::new(targets[i]));
        h.ping_rtt = Some(rtt);
        stopped = on_event(LanEvent::Host(h)).is_break();
        if stopped {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    })?;
    if stopped {
        return done(hosts);
    }

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;

    // 2. TCP on the silent addresses.
    let silent: Vec<Ipv4Addr> = targets
        .iter()
        .zip(&rtts)
        .filter(|(_, r)| r.is_none())
        .map(|(&a, _)| a)
        .collect();
    let mut probed: HashMap<Ipv4Addr, usize> = HashMap::new();
    if !silent.is_empty() {
        let pairs: Vec<(IpAddr, u16)> = silent
            .iter()
            .flat_map(|&a| LIVENESS_PORTS.iter().map(move |&p| (IpAddr::V4(a), p)))
            .collect();
        if run_phase(
            &rt,
            LanPhase::Tcp,
            &pairs,
            LIVENESS_PORTS.len(),
            silent.len(),
            &opts.tcp,
            &mut hosts,
            &mut probed,
            &mut on_event,
        ) {
            return done(hosts);
        }
    }

    // 3. Service ports on every device found.
    let found: Vec<Ipv4Addr> = hosts.keys().copied().collect();
    let pairs: Vec<(IpAddr, u16)> = found
        .iter()
        .flat_map(|&a| {
            // Silent addresses already had the liveness ports checked.
            let skip: &[u16] = if probed.contains_key(&a) {
                &LIVENESS_PORTS
            } else {
                &[]
            };
            SERVICE_PORTS
                .iter()
                .filter(move |p| !skip.contains(p))
                .map(move |&p| (IpAddr::V4(a), p))
        })
        .collect();
    let per_host: HashMap<Ipv4Addr, usize> = found
        .iter()
        .map(|&a| {
            let left = SERVICE_PORTS.len()
                - if probed.contains_key(&a) {
                    LIVENESS_PORTS.len()
                } else {
                    0
                };
            (a, left)
        })
        .collect();
    let mut seen: HashMap<Ipv4Addr, usize> = HashMap::new();
    let mut finished = 0;
    if on_event(LanEvent::Phase {
        phase: LanPhase::Services,
        done: 0,
        total: found.len(),
    })
    .is_break()
    {
        return done(hosts);
    }
    let mut stop = false;
    rt.block_on(scan_all_with(&pairs, &opts.tcp, |ip, r| {
        let IpAddr::V4(a) = ip else {
            return ControlFlow::Continue(());
        };
        if let Some(h) = hosts.get_mut(&a) {
            if h.record(r) && on_event(LanEvent::Host(h)).is_break() {
                stop = true;
                return ControlFlow::Break(());
            }
        }
        let count = seen.entry(a).or_default();
        *count += 1;
        if Some(&*count) == per_host.get(&a) {
            finished += 1;
            if on_event(LanEvent::Phase {
                phase: LanPhase::Services,
                done: finished,
                total: found.len(),
            })
            .is_break()
            {
                stop = true;
                return ControlFlow::Break(());
            }
        }
        ControlFlow::Continue(())
    }));
    if stop {
        return done(hosts);
    }

    // 4. Names.
    if let Some(wait) = opts.names {
        let mut finished = 0;
        if on_event(LanEvent::Phase {
            phase: LanPhase::Names,
            done: 0,
            total: found.len(),
        })
        .is_break()
        {
            return done(hosts);
        }
        // NetBIOS first: one round for every device, a second at most.
        // Windows machines often have no DNS name the router knows.
        if let Some(nb_wait) = opts.netbios {
            if let Ok(names) = crate::netbios::node_status(&found, nb_wait) {
                for (a, n) in names {
                    if let Some(h) = hosts.get_mut(&a) {
                        h.netbios = Some(n);
                        if on_event(LanEvent::Host(h)).is_break() {
                            return done(hosts);
                        }
                    }
                }
            }
        }
        lookup_names(&found, wait, |a, name| {
            finished += 1;
            if let (Some(name), Some(h)) = (name, hosts.get_mut(&a)) {
                h.name = Some(name);
                if on_event(LanEvent::Host(h)).is_break() {
                    return ControlFlow::Break(());
                }
            }
            on_event(LanEvent::Phase {
                phase: LanPhase::Names,
                done: finished,
                total: found.len(),
            })
        });
    }
    done(hosts)
}

/// The TCP liveness phase: `per_host` attempts for each of `total`
/// addresses. Returns `true` when the caller stopped the scan.
#[allow(clippy::too_many_arguments)]
fn run_phase(
    rt: &tokio::runtime::Runtime,
    phase: LanPhase,
    pairs: &[(IpAddr, u16)],
    per_host: usize,
    total: usize,
    opts: &ScanOptions,
    hosts: &mut BTreeMap<Ipv4Addr, LanHost>,
    probed: &mut HashMap<Ipv4Addr, usize>,
    on_event: &mut impl FnMut(LanEvent) -> ControlFlow<()>,
) -> bool {
    if on_event(LanEvent::Phase {
        phase,
        done: 0,
        total,
    })
    .is_break()
    {
        return true;
    }
    let mut finished = 0;
    let mut stop = false;
    rt.block_on(scan_all_with(pairs, opts, |ip, r| {
        let IpAddr::V4(a) = ip else {
            return ControlFlow::Continue(());
        };
        if r.state.alive() {
            let h = hosts.entry(a).or_insert_with(|| LanHost::new(a));
            if h.record(r) && on_event(LanEvent::Host(h)).is_break() {
                stop = true;
                return ControlFlow::Break(());
            }
        }
        let count = probed.entry(a).or_default();
        *count += 1;
        if *count == per_host {
            finished += 1;
            if on_event(LanEvent::Phase {
                phase,
                done: finished,
                total,
            })
            .is_break()
            {
                stop = true;
                return ControlFlow::Break(());
            }
        }
        ControlFlow::Continue(())
    }));
    stop
}

/// Names for `ips` from the system resolver, 16 lookups at a time, each
/// given about `wait`; a lookup still running past the deadline is left to
/// finish on its own.
pub(crate) fn lookup_names<A: Copy + Into<IpAddr> + Send + 'static>(
    ips: &[A],
    wait: Duration,
    mut on_name: impl FnMut(A, Option<String>) -> ControlFlow<()>,
) {
    const WORKERS: usize = 16;
    if ips.is_empty() {
        return;
    }
    let queue = Arc::new(Mutex::new(ips.to_vec()));
    let (tx, rx) = mpsc::channel();
    for _ in 0..WORKERS.min(ips.len()) {
        let queue = Arc::clone(&queue);
        let tx = tx.clone();
        std::thread::spawn(move || loop {
            let Some(ip) = queue.lock().ok().and_then(|mut q| q.pop()) else {
                return;
            };
            let name = hoplens_lookup::system_name(ip.into());
            if tx.send((ip, name)).is_err() {
                return;
            }
        });
    }
    drop(tx);
    let rounds = ips.len().div_ceil(WORKERS) as u32;
    let deadline = Instant::now() + wait * rounds;
    for _ in 0..ips.len() {
        let left = deadline.saturating_duration_since(Instant::now());
        let Ok((ip, name)) = rx.recv_timeout(left) else {
            return;
        };
        if on_name(ip, name).is_break() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hoplens_netinfo::IfAddr;

    fn iface(name: &str, ip: &str, prefix: u8) -> Interface {
        Interface {
            name: name.into(),
            up: true,
            running: true,
            loopback: false,
            addrs: vec![IfAddr {
                ip: ip.parse().unwrap(),
                prefix_len: prefix,
            }],
        }
    }

    #[test]
    fn private_local_subnets_then_vpns() {
        let list = lan_candidates(&[
            iface("utun3", "100.92.10.5", 16), // NetBird on iOS
            iface("en0", "192.168.1.23", 24),
            iface("pdp_ip0", "10.120.4.7", 30), // cellular: not ours
            iface("rmnet_data0", "100.70.1.2", 24), // carrier NAT: not ours
            iface("wg0", "10.8.0.2", 24),
            iface("wlan0", "10.20.30.40", 16),
            iface("eth0", "203.0.113.5", 24), // public
            iface("bridge100", "172.20.10.1", 28),
            iface("wlan1", "100.64.3.4", 24), // carrier range off a VPN
        ]);
        let got: Vec<(String, &str, String, usize)> = list
            .iter()
            .map(|c| (c.interface.clone(), c.kind, c.cidr(), c.hosts()))
            .collect();
        assert_eq!(
            got,
            vec![
                ("en0".into(), "Wi-Fi", "192.168.1.0/24".into(), 254),
                // A /16 is scanned in the /24 around the device.
                ("wlan0".into(), "Wi-Fi", "10.20.30.0/24".into(), 254),
                ("bridge100".into(), "Hotspot", "172.20.10.0/28".into(), 14),
                ("utun3".into(), "VPN", "100.92.10.0/24".into(), 254),
                ("wg0".into(), "VPN", "10.8.0.0/24".into(), 254),
            ]
        );
        assert_eq!(list[1].prefix, 16);
    }

    #[test]
    fn a_large_subnet_offers_a_wider_range() {
        let list = lan_candidates(&[
            iface("wlan0", "10.20.30.40", 16),
            iface("eth0", "192.168.5.9", 23),
            iface("en0", "192.168.1.23", 24),
        ]);
        let wide: Vec<Option<String>> = list
            .iter()
            .map(|c| c.wide().map(|(n, p)| format!("{n}/{p}")))
            .collect();
        assert_eq!(
            wide,
            [
                Some("10.20.28.0/22".to_string()),  // the /22 around it
                Some("192.168.4.0/23".to_string()), // the whole /23
                None,                               // a /24 is all of it
            ]
        );
        let (n, p) = list[0].wide().unwrap();
        assert_eq!(scan_targets(n, p).unwrap().len(), 1022);
    }

    #[test]
    fn ranges_skip_network_and_broadcast() {
        let t = scan_targets(Ipv4Addr::new(192, 168, 1, 0), 30).unwrap();
        assert_eq!(
            t,
            vec![Ipv4Addr::new(192, 168, 1, 1), Ipv4Addr::new(192, 168, 1, 2)]
        );
        assert_eq!(
            scan_targets(Ipv4Addr::new(10, 0, 0, 0), 22).unwrap().len(),
            1022
        );
        assert!(scan_targets(Ipv4Addr::new(10, 0, 0, 0), 21).is_err());
        assert_eq!(
            scan_targets(Ipv4Addr::new(127, 0, 0, 1), 32).unwrap(),
            vec![Ipv4Addr::new(127, 0, 0, 1)]
        );
        assert_eq!(
            parse_cidr("192.168.1.77/24"),
            Some((Ipv4Addr::new(192, 168, 1, 0), 24))
        );
        assert_eq!(
            parse_cidr("10.0.0.1"),
            Some((Ipv4Addr::new(10, 0, 0, 1), 32))
        );
        assert_eq!(parse_cidr("10.0.0.1/33"), None);
    }

    #[test]
    fn recording_keeps_open_ports_sorted() {
        let mut h = LanHost::new(Ipv4Addr::new(10, 0, 0, 2));
        let ms = Duration::from_millis;
        assert!(h.record(&PortResult {
            port: 443,
            state: PortState::Open {
                rtt: ms(4),
                banner: None
            }
        }));
        assert!(h.record(&PortResult {
            port: 22,
            state: PortState::Open {
                rtt: ms(3),
                banner: None
            }
        }));
        assert!(!h.record(&PortResult {
            port: 80,
            state: PortState::Closed { rtt: ms(9) }
        }));
        assert!(!h.record(&PortResult {
            port: 81,
            state: PortState::Filtered
        }));
        assert_eq!(h.open(), vec![22, 443]);
        assert_eq!(h.tcp_rtt, Some(ms(3)));
    }
}
