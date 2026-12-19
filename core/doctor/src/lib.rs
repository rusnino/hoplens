//! "Why doesn't it work": the network checked layer by layer — interfaces,
//! gateway, internet, DNS, the web (captive portal, clock, HTTPS
//! interception), IPv6, path MTU and, optionally, one host (with its TLS
//! certificate on a TLS port) — with the first layer that breaks named and
//! what to do about it.
//!
//! Everything is unprivileged and blocking (ICMP through ping sockets, TCP
//! connects, DNS and SNTP over UDP, plain HTTP, TLS through rustls), so it
//! can run on a worker thread in a phone app as well as in the `hoplens
//! doctor` command.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use hoplens_lookup::{self as lookup, DnsConfig, RecordType};
use hoplens_netinfo::{Interface, Scope};
use hoplens_probe::{Outcome, PmtuOptions};
use hoplens_tls::Verdict as TlsVerdict;

pub mod baseline;
pub mod http;
pub mod json;
mod ldap;
pub mod mask;
pub mod ntp;
pub mod profile;
pub mod resolv;

/// The layers, in the order they are checked: a lower one that fails
/// explains the ones above it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Layer {
    Interfaces,
    Gateway,
    Internet,
    Dns,
    Web,
    Ipv6,
    Mtu,
    Target,
}

impl Layer {
    pub const ALL: [Layer; 8] = [
        Layer::Interfaces,
        Layer::Gateway,
        Layer::Internet,
        Layer::Dns,
        Layer::Web,
        Layer::Ipv6,
        Layer::Mtu,
        Layer::Target,
    ];

    /// Stable id (JSON).
    pub fn id(self) -> &'static str {
        match self {
            Layer::Interfaces => "interfaces",
            Layer::Gateway => "gateway",
            Layer::Internet => "internet",
            Layer::Dns => "dns",
            Layer::Web => "web",
            Layer::Ipv6 => "ipv6",
            Layer::Mtu => "mtu",
            Layer::Target => "target",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Layer::Interfaces => "Interfaces",
            Layer::Gateway => "Gateway",
            Layer::Internet => "Internet",
            Layer::Dns => "DNS",
            Layer::Web => "Web",
            Layer::Ipv6 => "IPv6",
            Layer::Mtu => "Path MTU",
            Layer::Target => "Host",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Status {
    Ok,
    /// Worth knowing, not a problem (no IPv6, a smaller MTU).
    Info,
    /// Not checked (needs a layer that failed, or ICMP is not permitted).
    Skip,
    /// Works, but something is off.
    Warn,
    Fail,
}

impl Status {
    pub fn id(self) -> &'static str {
        match self {
            Status::Ok => "ok",
            Status::Info => "info",
            Status::Skip => "skip",
            Status::Warn => "warn",
            Status::Fail => "fail",
        }
    }
}

/// The result of one layer.
#[derive(Debug, Clone)]
pub struct Step {
    pub layer: Layer,
    pub status: Status,
    /// One line: what was found.
    pub summary: String,
    /// More lines: addresses, times, what else was seen.
    pub details: Vec<String>,
    /// What to do, for a warning or a failure.
    pub advice: Option<String>,
    pub elapsed: Duration,
}

/// The configuration seen, for a ticket.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    pub interfaces: Vec<Interface>,
    /// Interfaces that look like VPN tunnels, with an address: "utun4 10.8.0.2".
    pub vpn: Vec<String>,
    /// The first router (it answered a TTL 1 probe).
    pub gateway: Option<IpAddr>,
    /// The system's DNS servers (`/etc/resolv.conf`; empty on phones).
    pub dns_servers: Vec<IpAddr>,
    pub public_v4: Option<IpAddr>,
    pub public_v6: Option<IpAddr>,
    /// Origin AS of the public IPv4 address: "AS21299 KAR-TEL-AS - Kar-Tel LLC".
    pub asn: Option<String>,
    /// This device's clock against NTP, or the web's `Date` header.
    pub clock: Option<Clock>,
    /// A public DNS server (1.1.1.1, 8.8.8.8) answered.
    pub public_dns_answers: bool,
}

/// How far this device's clock is off, and by which source.
#[derive(Debug, Clone, PartialEq)]
pub struct Clock {
    /// The source's time minus this device's, in seconds: positive when
    /// this device's clock is slow.
    pub skew_s: f64,
    pub source: ClockSource,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClockSource {
    /// An SNTP server (UDP 123), to a few milliseconds: its name.
    Ntp(String),
    /// The `Date` header of the captive-portal check (port 80), to the
    /// second: the host.
    HttpDate(String),
}

impl ClockSource {
    /// Stable id (JSON).
    pub fn id(&self) -> &'static str {
        match self {
            ClockSource::Ntp(_) => "ntp",
            ClockSource::HttpDate(_) => "http",
        }
    }

    pub fn server(&self) -> &str {
        match self {
            ClockSource::Ntp(s) | ClockSource::HttpDate(s) => s,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Verdict {
    /// The layer that breaks first; `None` when nothing fails.
    pub layer: Option<Layer>,
    pub status: Status,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct Report {
    pub steps: Vec<Step>,
    pub facts: Facts,
    pub verdict: Verdict,
}

/// A host to check at the end: its name resolved, its port connected to.
#[derive(Debug, Clone)]
pub struct Target {
    pub host: String,
    pub port: u16,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub target: Option<Target>,
    /// Wait for each probe, connection or DNS answer.
    pub timeout: Duration,
    /// Path MTU search (a few seconds more).
    pub mtu: bool,
    /// The system's DNS servers when the caller knows them better than
    /// `/etc/resolv.conf` does: a phone app asks the platform (Android's
    /// `LinkProperties`, iOS's resolver configuration). `None` reads the
    /// file.
    pub dns_servers: Option<Vec<IpAddr>>,
    /// The trust the HTTPS checks use; `None` is `hoplens_tls::Trust::load()`.
    /// A phone app passes its platform's own verifier
    /// (`hoplens_tls::Trust::with_device`), so a CA a profile installed is
    /// known rather than "cannot be read here".
    pub trust: Option<hoplens_tls::Trust>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            target: None,
            timeout: Duration::from_secs(2),
            mtu: true,
            dns_servers: None,
            trust: None,
        }
    }
}

/// Anycast addresses that answer ping and TCP 443 everywhere.
const CLOUDFLARE_V4: IpAddr = IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1));
const GOOGLE_V4: IpAddr = IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8));
const CLOUDFLARE_V6: IpAddr = IpAddr::V6(Ipv6Addr::new(0x2606, 0x4700, 0x4700, 0, 0, 0, 0, 0x1111));
const GOOGLE_V6: IpAddr = IpAddr::V6(Ipv6Addr::new(0x2001, 0x4860, 0x4860, 0, 0, 0, 0, 0x8888));
/// Resolved to test DNS: reserved for examples, so it always exists.
const DNS_TEST_NAME: &str = "example.com";
/// Answers 204 with an empty body; anything else is a portal or a proxy.
const PORTAL_CHECK_HOST: &str = "connectivitycheck.gstatic.com";
const PORTAL_CHECK_PATH: &str = "/generate_204";
/// Clock skew that breaks TLS certificates' validity and Kerberos.
const SKEW_WARN_S: f64 = 300.0;
/// All NTP servers together; asked while plain HTTP is, so it adds nothing
/// to the run unless both stall.
const NTP_BUDGET: Duration = Duration::from_secs(2);
/// A site whose certificate always comes from a public CA: one from
/// anywhere else means something on the way, or on this device, issues its
/// own (HTTPS interception).
const HTTPS_CHECK_HOST: &str = "www.google.com";

/// Runs every layer in order; `progress` hears of each before it starts.
pub fn run(opts: &Options, mut progress: impl FnMut(Layer)) -> Report {
    let mut facts = Facts {
        dns_servers: opts
            .dns_servers
            .clone()
            .unwrap_or_else(resolv::system_nameservers),
        ..Facts::default()
    };
    // The public address and its AS only fill in the ticket: in the
    // background, while the layers are checked.
    let public = {
        let timeout = opts.timeout;
        std::thread::spawn(move || public_addresses(timeout))
    };
    let trust = opts.trust.clone().unwrap_or_else(hoplens_tls::Trust::load);
    let mut steps: Vec<Step> = Vec::new();
    for layer in Layer::ALL {
        if layer == Layer::Target && opts.target.is_none() {
            continue;
        }
        if layer == Layer::Mtu && !opts.mtu {
            continue;
        }
        progress(layer);
        let started = Instant::now();
        let mut step = match layer {
            Layer::Interfaces => interfaces(&mut facts),
            Layer::Gateway => {
                let (s, gw) = gateway_step(&facts, opts.timeout);
                facts.gateway = gw;
                s
            }
            Layer::Internet => internet(&facts, opts.timeout, gateway_permitted(&steps)),
            Layer::Dns => dns(&mut facts, opts.timeout),
            Layer::Web => web(&steps, opts.timeout, &trust, &mut facts.clock),
            Layer::Ipv6 => ipv6(&facts, opts.timeout),
            Layer::Mtu => mtu(&facts, &steps, opts.timeout),
            Layer::Target => target(
                opts.target.as_ref().expect("checked above"),
                opts.timeout,
                &trust,
            ),
        };
        step.elapsed = started.elapsed();
        steps.push(step);
    }
    refine(&mut steps, &facts);
    if let Ok((v4, v6, asn)) = public.join() {
        facts.public_v4 = v4;
        facts.public_v6 = v6;
        facts.asn = asn;
    }
    let verdict = verdict(&steps, opts.target.as_ref());
    Report {
        steps,
        facts,
        verdict,
    }
}

fn step(layer: Layer, status: Status, summary: impl Into<String>) -> Step {
    Step {
        layer,
        status,
        summary: summary.into(),
        details: Vec::new(),
        advice: None,
        elapsed: Duration::ZERO,
    }
}

fn with_advice(mut s: Step, advice: &str) -> Step {
    s.advice = Some(advice.to_owned());
    s
}

/// Usable addresses: what a connection to the internet can come from. Not
/// only private and global ones: VPN clients and proxies in fake-IP mode
/// (sing-box, Clash) use 198.18.0.0/15, labs use documentation ranges.
fn usable(ip: IpAddr) -> bool {
    !matches!(Scope::of(ip), Scope::Loopback | Scope::LinkLocal)
        && !ip.is_multicast()
        && !ip.is_unspecified()
}

fn has_v4(facts: &Facts) -> bool {
    facts
        .interfaces
        .iter()
        .any(|i| i.addrs.iter().any(|a| a.ip.is_ipv4() && usable(a.ip)))
}

fn has_global_v6(facts: &Facts) -> bool {
    facts.interfaces.iter().any(|i| {
        i.addrs
            .iter()
            .any(|a| a.ip.is_ipv6() && Scope::of(a.ip) == Scope::Global)
    })
}

/// Interface names that VPN clients use; with an address other than
/// link-local (macOS keeps idle utun interfaces with only fe80::). Windows
/// adapters carry names people can change ("Ethernet 2"), so only the
/// clients that name their own adapter are recognised there.
fn is_vpn(iface: &Interface) -> bool {
    const PREFIXES: &[&str] = &[
        "tun",
        "tap",
        "utun",
        "wg",
        "ppp",
        "ipsec",
        "tailscale",
        "zt",
        "nordlynx",
        "gpd",
        "cscotun",
        "vpn",
    ];
    /// Windows adapter names: "OpenVPN Wintun", "WireGuard Tunnel", "ZeroTier One [...]".
    const ANYWHERE: &[&str] = &["vpn", "wireguard", "wintun", "zerotier"];
    let name = iface.name.to_ascii_lowercase();
    (PREFIXES.iter().any(|p| name.starts_with(p)) || ANYWHERE.iter().any(|w| name.contains(w)))
        && iface
            .addrs
            .iter()
            .any(|a| Scope::of(a.ip) != Scope::LinkLocal)
}

fn interfaces(facts: &mut Facts) -> Step {
    let list = match hoplens_netinfo::interfaces() {
        Ok(l) => l,
        Err(e) => {
            return step(
                Layer::Interfaces,
                Status::Warn,
                format!("the interfaces could not be listed: {e}"),
            )
        }
    };
    facts.interfaces = list
        .into_iter()
        .filter(|i| i.up && !i.loopback && !i.addrs.is_empty())
        .collect();
    facts.vpn = facts
        .interfaces
        .iter()
        .filter(|i| is_vpn(i))
        .map(|i| {
            let addr = i
                .addrs
                .iter()
                .find(|a| Scope::of(a.ip) != Scope::LinkLocal)
                .map(|a| a.ip.to_string())
                .unwrap_or_default();
            format!("{} {addr}", i.name)
        })
        .collect();
    let active: Vec<&Interface> = facts.interfaces.iter().filter(|i| i.running).collect();
    let apipa = active.iter().any(|i| {
        i.addrs
            .iter()
            .any(|a| a.ip.is_ipv4() && Scope::of(a.ip) == Scope::LinkLocal)
    });
    let mut s = if active.is_empty() {
        with_advice(
            step(
                Layer::Interfaces,
                Status::Fail,
                "no network interface is connected",
            ),
            "Plug in the cable or join a Wi-Fi network, and check that the adapter is on.",
        )
    } else if !has_v4(facts) && !has_global_v6(facts) {
        if apipa {
            with_advice(
                step(
                    Layer::Interfaces,
                    Status::Fail,
                    "only a self-assigned address (169.254.x.x): DHCP did not answer",
                ),
                "Check the cable or Wi-Fi, and that the router hands out addresses (DHCP); then renew the lease or reconnect.",
            )
        } else {
            with_advice(
                step(Layer::Interfaces, Status::Fail, "connected, but without an IP address"),
                "Reconnect to the network, or check the address settings (DHCP or the static address).",
            )
        }
    } else {
        let names: Vec<String> = active
            .iter()
            .filter(|i| !is_vpn(i))
            .filter_map(|i| describe_interface(i))
            .collect();
        step(Layer::Interfaces, Status::Ok, names.join("; "))
    };
    if !facts.vpn.is_empty() {
        s.details.push(format!("VPN: {}", facts.vpn.join("; ")));
    }
    s
}

/// An interface in one line for people: "en0 192.168.1.5/24,
/// 2a11:6c7:1104:8900::/64 (9 addresses)". IPv6 link-local addresses are
/// left out, and so is an interface that has only those (macOS keeps awdl0,
/// llw0 and idle utun interfaces up). IPv6 addresses of one /64 — macOS adds a
/// new temporary one each day — are counted, not listed.
pub fn describe_interface(i: &Interface) -> Option<String> {
    let mut parts: Vec<String> = i
        .addrs
        .iter()
        // A self-assigned 169.254.x.x stays: it says DHCP did not answer.
        .filter(|a| a.ip.is_ipv4())
        .map(|a| format!("{}/{}", a.ip, a.prefix_len))
        .collect();
    let mut nets: Vec<(Ipv6Addr, u8, Vec<Ipv6Addr>)> = Vec::new();
    for a in &i.addrs {
        let IpAddr::V6(v6) = a.ip else { continue };
        if Scope::of(a.ip) == Scope::LinkLocal {
            continue;
        }
        let s = v6.segments();
        let net = Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0);
        match nets
            .iter_mut()
            .find(|(n, len, _)| *n == net && *len == a.prefix_len)
        {
            Some((_, _, list)) => list.push(v6),
            None => nets.push((net, a.prefix_len, vec![v6])),
        }
    }
    for (net, len, list) in nets {
        parts.push(match list.as_slice() {
            [one] => format!("{one}/{len}"),
            many => format!("{net}/{len} ({} addresses)", many.len()),
        });
    }
    (!parts.is_empty()).then(|| format!("{} {}", i.name, parts.join(", ")))
}

/// Errors that mean there is no route at all.
fn no_route(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::NetworkUnreachable | io::ErrorKind::HostUnreachable
    ) || matches!(e.raw_os_error(), Some(code) if code == libc_enetunreach())
}

fn libc_enetunreach() -> i32 {
    // ENETUNREACH: 101 on Linux, 51 on Darwin.
    if cfg!(any(target_os = "macos", target_os = "ios")) {
        51
    } else {
        101
    }
}

/// A sequence number for this run's probes: different runs stay apart.
fn seq_base() -> u16 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    (nanos % 40_000) as u16 + 1
}

/// Whether ICMP worked in the gateway step (not skipped for permissions).
fn gateway_permitted(steps: &[Step]) -> bool {
    steps
        .iter()
        .find(|s| s.layer == Layer::Gateway)
        .is_some_and(|s| s.status != Status::Skip)
}

fn probe_target(facts: &Facts) -> IpAddr {
    if has_v4(facts) || !has_global_v6(facts) {
        CLOUDFLARE_V4
    } else {
        CLOUDFLARE_V6
    }
}

/// The gateway step and the gateway found; `run` keeps the address.
fn gateway_step(facts: &Facts, timeout: Duration) -> (Step, Option<IpAddr>) {
    let toward = probe_target(facts);
    let seq = seq_base();
    let first = match hoplens_probe::ping(toward, seq, Some(1), timeout) {
        Ok(o) => o,
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            return (
                with_advice(
                    step(Layer::Gateway, Status::Skip, "ICMP is not permitted for this user"),
                    "On Linux allow unprivileged ping: sudo sysctl -w net.ipv4.ping_group_range=\"0 2147483647\".",
                ),
                None,
            )
        }
        Err(e) if no_route(&e) => {
            return (
                with_advice(
                    step(Layer::Gateway, Status::Fail, "no route to the internet: there is no default gateway"),
                    "The network gave no router: reconnect, or check the gateway in the address settings.",
                ),
                None,
            )
        }
        Err(e) => return (step(Layer::Gateway, Status::Skip, format!("the probe failed: {e}")), None),
    };
    let gw = match first {
        Outcome::TimeExceeded { from, .. } | Outcome::Unreachable { from, .. } => from,
        Outcome::EchoReply { from, .. } => from,
        Outcome::Timeout => {
            return (
                step(
                    Layer::Gateway,
                    Status::Warn,
                    "the first router did not answer (some do not); the layers above tell whether it forwards",
                ),
                None,
            )
        }
    };
    let mut rtts = Vec::new();
    for i in 1..=3u16 {
        if let Ok(Outcome::EchoReply { rtt, .. }) =
            hoplens_probe::ping(gw, seq.wrapping_add(i), None, timeout)
        {
            rtts.push(rtt);
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    let s = match rtts.len() {
        0 => step(
            Layer::Gateway,
            Status::Ok,
            format!("{gw}; it does not answer ping (many routers do not)"),
        ),
        n => {
            let avg = rtts.iter().sum::<Duration>() / n as u32;
            let text = format!("{gw}: {n}/3 replies, {:.1} ms", avg.as_secs_f64() * 1000.0);
            if n < 3 {
                with_advice(
                    step(Layer::Gateway, Status::Warn, format!("{text}: loss on the local network")),
                    "Loss to the router itself: move closer to the Wi-Fi access point, or check the cable and switch port.",
                )
            } else if avg > Duration::from_millis(50) && hoplens_probe::is_local_network(gw) {
                with_advice(
                    step(Layer::Gateway, Status::Warn, format!("{text}: slow for the local network")),
                    "The local network is slow (a busy or weak Wi-Fi): try a cable or another channel.",
                )
            } else {
                step(Layer::Gateway, Status::Ok, text)
            }
        }
    };
    (s, Some(gw))
}

/// TCP connect to `addr` within `timeout`: the time, or the error.
fn connect(addr: SocketAddr, timeout: Duration) -> Result<Duration, io::Error> {
    let started = Instant::now();
    TcpStream::connect_timeout(&addr, timeout).map(|_| started.elapsed())
}

fn ms(d: Duration) -> String {
    format!("{:.0} ms", d.as_secs_f64() * 1000.0)
}

fn internet(facts: &Facts, timeout: Duration, icmp: bool) -> Step {
    let targets: Vec<IpAddr> = if has_v4(facts) || !has_global_v6(facts) {
        vec![CLOUDFLARE_V4, GOOGLE_V4]
    } else {
        vec![CLOUDFLARE_V6, GOOGLE_V6]
    };
    let tcp: Vec<(IpAddr, Result<Duration, io::Error>)> = std::thread::scope(|s| {
        let jobs: Vec<_> = targets
            .iter()
            .map(|&ip| {
                (
                    ip,
                    s.spawn(move || {
                        connect(
                            SocketAddr::new(ip, 443),
                            timeout.max(Duration::from_secs(3)),
                        )
                    }),
                )
            })
            .collect();
        jobs.into_iter()
            .map(|(ip, j)| {
                (
                    ip,
                    j.join()
                        .unwrap_or_else(|_| Err(io::Error::other("panicked"))),
                )
            })
            .collect()
    });
    let pings = if icmp {
        let seq = seq_base().wrapping_add(100);
        (0..2u16)
            .filter(|i| {
                matches!(
                    hoplens_probe::ping(targets[0], seq.wrapping_add(*i), None, timeout),
                    Ok(Outcome::EchoReply { .. })
                )
            })
            .count()
    } else {
        0
    };
    let ok: Vec<String> = tcp
        .iter()
        .filter_map(|(ip, r)| r.as_ref().ok().map(|d| format!("{ip} in {}", ms(*d))))
        .collect();
    let icmp_text = if icmp {
        format!("; ping {pings}/2")
    } else {
        String::new()
    };
    if !ok.is_empty() {
        return step(
            Layer::Internet,
            Status::Ok,
            format!("TCP 443 to {}{icmp_text}", ok.join(", ")),
        );
    }
    let why: Vec<String> = tcp
        .iter()
        .filter_map(|(ip, r)| r.as_ref().err().map(|e| format!("{ip}: {e}")))
        .collect();
    let mut s = if pings > 0 {
        with_advice(
            step(
                Layer::Internet,
                Status::Fail,
                "ping gets through but TCP 443 does not: a firewall, or the network requires a proxy",
            ),
            "Ask the network's administrator for the proxy settings, or check the firewall.",
        )
    } else if tcp.iter().all(|(_, r)| r.as_ref().is_err_and(no_route)) {
        with_advice(
            step(Layer::Internet, Status::Fail, "no route to the internet"),
            "The device has no way out: check the gateway step and the router's internet connection.",
        )
    } else {
        with_advice(
            step(Layer::Internet, Status::Fail, "nothing beyond the gateway answers"),
            "The router has no internet: check its WAN light or modem, restart it, or call the provider.",
        )
    };
    s.details = why;
    s
}

/// The system resolver's addresses for `name`, within `wait`.
fn system_resolve(
    name: &str,
    port: u16,
    wait: Duration,
) -> Result<(Vec<SocketAddr>, Duration), String> {
    let (tx, rx) = mpsc::channel();
    let name = name.to_owned();
    std::thread::spawn(move || {
        let started = Instant::now();
        let r = (name.as_str(), port)
            .to_socket_addrs()
            .map(|it| it.collect::<Vec<_>>())
            .map_err(|e| e.to_string());
        let _ = tx.send(r.map(|a| (a, started.elapsed())));
    });
    match rx.recv_timeout(wait) {
        Ok(Ok((addrs, t))) if !addrs.is_empty() => Ok((addrs, t)),
        Ok(Ok(_)) => Err("no addresses".to_owned()),
        Ok(Err(e)) => Err(e),
        Err(_) => Err(format!("no answer in {} s", wait.as_secs())),
    }
}

/// Addresses a server gave and how long it took, or why it failed.
type Answer = Result<(Vec<IpAddr>, Duration), String>;

/// A query to one public server.
fn public_query(name: &str, server: IpAddr, timeout: Duration) -> Answer {
    let cfg = DnsConfig {
        servers: vec![SocketAddr::new(server, 53)],
        timeout,
    };
    let rtype = RecordType::A;
    lookup::query(name, rtype, &cfg)
        .map(|a| {
            let ips = a
                .records
                .iter()
                .filter_map(|r| r.data.parse().ok())
                .collect();
            (ips, a.elapsed)
        })
        .map_err(|e| e.to_string())
}

fn dns(facts: &mut Facts, timeout: Duration) -> Step {
    let servers = if facts.dns_servers.is_empty() {
        String::new()
    } else {
        let list: Vec<String> = facts.dns_servers.iter().map(ToString::to_string).collect();
        format!(" ({})", list.join(", "))
    };
    let (system, public) = std::thread::scope(|s| {
        let system = s.spawn(|| system_resolve(DNS_TEST_NAME, 0, Duration::from_secs(5)));
        let public: Vec<_> = [CLOUDFLARE_V4, GOOGLE_V4]
            .iter()
            .map(|&ip| {
                (
                    ip,
                    s.spawn(move || public_query(DNS_TEST_NAME, ip, timeout)),
                )
            })
            .collect();
        let system = system.join().unwrap_or_else(|_| Err("panicked".into()));
        let public: Vec<(IpAddr, Answer)> = public
            .into_iter()
            .map(|(ip, j)| (ip, j.join().unwrap_or_else(|_| Err("panicked".into()))))
            .collect();
        (system, public)
    });
    let public_ok: Vec<String> = public
        .iter()
        .filter_map(|(ip, r)| r.as_ref().ok().map(|(_, t)| format!("{ip} {}", ms(*t))))
        .collect();
    facts.public_dns_answers = !public_ok.is_empty();
    let public_text = if public_ok.is_empty() {
        "public DNS (1.1.1.1, 8.8.8.8) does not answer".to_owned()
    } else {
        format!("public {}", public_ok.join(", "))
    };
    match system {
        Ok((_, t)) => {
            let text = format!("the system resolver{servers} answers in {}; {public_text}", ms(t));
            let mut s = if t > Duration::from_millis(1500) {
                with_advice(
                    step(Layer::Dns, Status::Warn, format!("{text}: slow")),
                    "Name lookups are slow: the network's DNS server is overloaded or one of its servers is down.",
                )
            } else {
                step(Layer::Dns, Status::Ok, text)
            };
            if public_ok.is_empty() {
                s.details.push("public DNS is blocked: normal on company networks".to_owned());
            }
            s
        }
        Err(e) if !public_ok.is_empty() => with_advice(
            step(
                Layer::Dns,
                Status::Fail,
                format!("the system's DNS server{servers} does not resolve names ({e}); {public_text}"),
            ),
            "The network's DNS server fails: restart the router, or set DNS to 1.1.1.1 / 8.8.8.8 (on a company network, tell IT).",
        ),
        Err(e) => with_advice(
            step(
                Layer::Dns,
                Status::Fail,
                format!("no DNS server answers: the system's{servers} ({e}) nor public DNS"),
            ),
            "If the internet layer works, DNS (UDP 53) is blocked: check the firewall or ask IT for the DNS servers.",
        ),
    }
}

/// Plain HTTP (captive portal), the clock (NTP, else the HTTP `Date`
/// header), then HTTPS (interception): the worse leads the summary.
fn web(
    steps: &[Step],
    timeout: Duration,
    trust: &hoplens_tls::Trust,
    clock: &mut Option<Clock>,
) -> Step {
    let failed = |l: Layer| {
        steps
            .iter()
            .any(|s| s.layer == l && s.status == Status::Fail)
    };
    // Without the internet there is nothing to ask.
    if failed(Layer::Dns) || failed(Layer::Internet) {
        return step(Layer::Web, Status::Skip, "needs DNS and the internet");
    }
    // NTP while plain HTTP is asked: milliseconds instead of the Date
    // header's whole seconds, and UDP 123 may get through where port 80
    // does not. Waited for a little past its budget at most (the system
    // resolver has no timeout of ours).
    let ntp_deadline = Instant::now() + NTP_BUDGET + Duration::from_millis(500);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(ntp::offset(NTP_BUDGET));
    });
    let (mut s, date_skew) = web_http(timeout);
    let ntp = rx
        .recv_timeout(ntp_deadline.saturating_duration_since(Instant::now()))
        .unwrap_or_else(|_| Err(Vec::new()));
    *clock = match ntp {
        Ok((server, sample)) => Some(Clock {
            skew_s: sample.offset,
            source: ClockSource::Ntp(server),
        }),
        Err(errors) => {
            // Worth a line: company networks often keep UDP 123 to
            // themselves, and then only their own time servers work.
            s.details.push(ntp_failure(&errors));
            date_skew.map(|d| Clock {
                skew_s: d as f64,
                source: ClockSource::HttpDate(PORTAL_CHECK_HOST.to_owned()),
            })
        }
    };
    if let Some(c) = clock {
        add_clock(&mut s, c);
    }
    // Behind a captive portal HTTPS meets the portal, not the web.
    if s.status == Status::Fail {
        return s;
    }
    let opts = hoplens_tls::Options {
        timeout: timeout.max(Duration::from_secs(4)),
        ..hoplens_tls::Options::default()
    };
    let f = https_finding(
        HTTPS_CHECK_HOST,
        hoplens_tls::check_trusting(HTTPS_CHECK_HOST, 443, &opts, trust),
    );
    merge(&mut s, f);
    s
}

/// One check's result inside a step.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Finding {
    status: Status,
    line: String,
    advice: Option<&'static str>,
}

/// The worse finding leads; a lesser one is a detail.
fn merge(s: &mut Step, f: Finding) {
    if f.status > s.status {
        s.status = f.status;
        s.summary = format!("{}; {}", f.line, s.summary);
        if f.advice.is_some() {
            s.advice = f.advice.map(str::to_owned);
        }
    } else {
        s.details.push(f.line);
    }
}

/// What HTTPS to a site with a public certificate shows.
fn https_finding(host: &str, r: io::Result<hoplens_tls::Report>) -> Finding {
    let finding = |status, line: String, advice| Finding {
        status,
        line,
        advice,
    };
    let r = match r {
        Ok(r) => r,
        Err(e) => return finding(Status::Warn, format!("HTTPS to {host}: {e}"), None),
    };
    let root = r.root_issuer().unwrap_or("?").to_owned();
    match &r.verdict {
        TlsVerdict::Ok | TlsVerdict::ExpiresSoon { .. } => finding(
            Status::Ok,
            format!(
                "HTTPS to {host}: {}, a public certificate from {root}",
                r.version.as_deref().unwrap_or("TLS")
            ),
            None,
        ),
        TlsVerdict::Intercepted { by } => finding(
            Status::Warn,
            format!("HTTPS is intercepted by {by}: {host}'s certificate comes from {root}, not a public CA"),
            Some(INTERCEPTED_ADVICE),
        ),
        TlsVerdict::SystemOnly { issuer } => finding(
            Status::Warn,
            format!("HTTPS is intercepted: {host}'s certificate comes from {issuer}, a CA installed on this device, not a public CA"),
            Some(INTERCEPTED_ADVICE),
        ),
        // Without this device's trust store (a phone app cannot read it),
        // a CA the device trusts and one it does not look alike.
        TlsVerdict::Untrusted { issuer } if r.system.is_none() => finding(
            Status::Warn,
            format!("HTTPS is intercepted: {host}'s certificate comes from {issuer}, not a public CA (whether this device trusts it cannot be read here)"),
            Some("Browsers refuse it unless a profile or the network's administrator installed that CA on this device. On a company network a TLS-inspecting proxy does this; elsewhere it is an antivirus, a captive portal or software that should not be there."),
        ),
        TlsVerdict::Untrusted { issuer } => finding(
            Status::Fail,
            format!("HTTPS certificates are replaced: {host}'s comes from {issuer}, which this device does not trust"),
            Some("Something on the way (a proxy, a filter, a captive portal) issues its own certificates and browsers will refuse them: sign in to the network, or install the network's CA as its administrator says."),
        ),
        TlsVerdict::Expired | TlsVerdict::NotYetValid => finding(
            Status::Fail,
            format!("{host}'s certificate is not valid at this device's time: {}", r.summary()),
            Some("Turn on automatic date and time: secure sites fail while the clock is off."),
        ),
        TlsVerdict::Revoked(_) => finding(
            Status::Fail,
            format!("HTTPS to {host}: {}", r.summary()),
            None,
        ),
        TlsVerdict::WrongName | TlsVerdict::Invalid(_) => finding(
            Status::Fail,
            format!("HTTPS to {host} gets a wrong certificate: {}", r.summary()),
            Some("Something on the way answers HTTPS for the site: check proxy, VPN and filtering settings."),
        ),
        TlsVerdict::HandshakeFailed(e) => finding(
            Status::Warn,
            format!("TLS to {host} breaks off: {e}"),
            Some("A filter or DPI cuts TLS to this site; others may still work. A VPN or another network tells whether it is this one."),
        ),
        // Not for HTTPS, which has no STARTTLS.
        TlsVerdict::StartTlsRefused(_)
        | TlsVerdict::StartTlsStripped(_)
        | TlsVerdict::StartTlsFailed(_) => {
            finding(Status::Warn, format!("TLS to {host}: {}", r.summary()), None)
        }
    }
}

const INTERCEPTED_ADVICE: &str = "On a company network a TLS-inspecting proxy does this and is expected. Elsewhere it is an antivirus scanning HTTPS, or software that should not be there: check what installed that certificate.";

/// What the host's TLS certificate shows, on a TLS port.
fn tls_target_finding(host: &str, r: &hoplens_tls::Report) -> Finding {
    let finding = |status, line: String, advice| Finding {
        status,
        line,
        advice,
    };
    let until = r
        .chain
        .first()
        .map(|c| hoplens_tls::date(c.not_after))
        .unwrap_or_default();
    let via = if r.starttls.is_some() {
        " via STARTTLS"
    } else {
        ""
    };
    match &r.verdict {
        TlsVerdict::Ok => finding(
            Status::Ok,
            format!(
                "{}{via}, certificate from {}, valid until {until} ({} days)",
                r.version.as_deref().unwrap_or("TLS"),
                r.root_issuer().unwrap_or("?"),
                r.days_left().unwrap_or(0)
            ),
            None,
        ),
        TlsVerdict::SystemOnly { issuer } => finding(
            Status::Ok,
            format!("certificate from {issuer}, a CA this system trusts and the public web does not (a company CA, or interception); valid until {until}"),
            None,
        ),
        TlsVerdict::Untrusted { issuer } if r.system.is_none() => finding(
            Status::Warn,
            format!("certificate from {issuer}, which the public web does not trust; valid until {until}"),
            Some("Fine if it is a company CA this device has installed (that cannot be read here); otherwise clients will refuse it."),
        ),
        TlsVerdict::ExpiresSoon { .. } => finding(
            Status::Warn,
            format!("{host}: {}", r.summary()),
            Some("Renew the certificate before it expires: clients will refuse it then."),
        ),
        TlsVerdict::Intercepted { .. } => finding(
            Status::Warn,
            format!("{host}: {}", r.summary()),
            Some(INTERCEPTED_ADVICE),
        ),
        TlsVerdict::HandshakeFailed(e) => finding(
            Status::Fail,
            format!("{host}: connected, but the TLS handshake failed: {e}"),
            Some("The service speaks no TLS on this port, or a filter cuts the handshake."),
        ),
        TlsVerdict::StartTlsRefused(_) => finding(
            Status::Warn,
            format!("{host}: {}", r.summary()),
            Some("Clients that require TLS will not connect, and the others send passwords and data unencrypted: turn on TLS for this service."),
        ),
        TlsVerdict::StartTlsStripped(_) => finding(
            Status::Warn,
            format!("{host}: {}", r.summary()),
            Some("Allow STARTTLS in the firewall's SMTP inspection (Cisco ASA or FTD: allow-tls in the ESMTP inspection policy map), or turn that inspection off for mail."),
        ),
        TlsVerdict::StartTlsFailed(_) => finding(
            Status::Fail,
            format!("{host}: connected, but {}", r.summary()),
            Some("Another service answers on this port, or it stops answering before TLS: check the port."),
        ),
        TlsVerdict::Revoked(_) => finding(
            Status::Fail,
            format!("{host}: {}", r.summary()),
            Some("Replace the certificate: its CA revoked it, and clients that check revocation refuse it."),
        ),
        _ => finding(
            Status::Fail,
            format!("{host}: {}", r.summary()),
            Some("Clients will refuse this certificate: renew it, fix its names, or install its CA where it is used."),
        ),
    }
}

/// The captive-portal check, and the clock skew its `Date` header gives
/// (server minus this device, whole seconds) when the web answered.
fn web_http(timeout: Duration) -> (Step, Option<i64>) {
    let wait = timeout.max(Duration::from_secs(4));
    match http::get(PORTAL_CHECK_HOST, PORTAL_CHECK_PATH, wait) {
        Ok((r, t)) if r.status == 204 => {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let skew = r
                .date
                .as_deref()
                .and_then(http::parse_http_date)
                .map(|server| server - now);
            let s = step(
                Layer::Web,
                Status::Ok,
                format!("no captive portal (HTTP 204 in {})", ms(t)),
            );
            (s, skew)
        }
        Ok((r, _)) => {
            let to = r.location.map(|l| format!(" → {l}")).unwrap_or_default();
            let s = with_advice(
                step(
                    Layer::Web,
                    Status::Fail,
                    format!("a captive portal or a proxy answers instead of the web (HTTP {}{to})", r.status),
                ),
                "Open a web page in a browser and sign in to the network (hotel, café or guest Wi-Fi).",
            );
            (s, None)
        }
        Err(e) => {
            let s = with_advice(
                step(
                    Layer::Web,
                    Status::Warn,
                    format!("plain HTTP (port 80) does not get through: {e}"),
                ),
                "Port 80 is blocked or the network requires a proxy: browsers may still work with HTTPS.",
            );
            (s, None)
        }
    }
}

/// Why NTP gave no time: "NTP (UDP 123) does not answer: time.cloudflare.com:
/// no answer, time.google.com: no answer".
fn ntp_failure(errors: &[(String, io::Error)]) -> String {
    if errors.is_empty() {
        return "NTP (UDP 123) does not answer in time".to_owned();
    }
    let each: Vec<String> = errors.iter().map(|(h, e)| format!("{h}: {e}")).collect();
    format!("NTP (UDP 123) does not answer: {}", each.join(", "))
}

const CLOCK_ADVICE: &str = "Turn on automatic date and time: with the clock this far off, secure sites and company sign-ins (Kerberos) fail.";

/// The clock as a finding: in sync, off by a little (fine), or off by
/// enough to break TLS and Kerberos (a warning). The source is named, since
/// NTP measures milliseconds and the `Date` header whole seconds.
fn clock_finding(c: &Clock) -> Finding {
    let d = c.skew_s;
    let ntp = matches!(c.source, ClockSource::Ntp(_));
    let source = match &c.source {
        ClockSource::Ntp(server) => format!("NTP {server}"),
        ClockSource::HttpDate(_) => "HTTP Date".to_owned(),
    };
    let way = if d > 0.0 { "slow" } else { "fast" };
    let off = skew_text(d, ntp);
    if d.abs() >= SKEW_WARN_S {
        return Finding {
            status: Status::Warn,
            line: format!("this device's clock is off by {off} ({way}, {source})"),
            advice: Some(CLOCK_ADVICE),
        };
    }
    // The Date header counts whole seconds: ±1 is as close as it can tell.
    let line = if ntp && d.abs() < 1.0 {
        format!("clock in sync ({}, {source})", signed_seconds(d))
    } else if !ntp && d.abs() <= 1.0 {
        format!("clock in sync ({source})")
    } else {
        format!("clock off by {off} ({way}, {source})")
    };
    Finding {
        status: Status::Ok,
        line,
        advice: None,
    }
}

/// The clock into the web step: a clock off by minutes leads the summary
/// with its advice (before another warning's); in sync, it follows it; a
/// failed step (a captive portal) keeps it as a detail.
fn add_clock(s: &mut Step, c: &Clock) {
    let f = clock_finding(c);
    if f.status > Status::Ok && f.status >= s.status {
        s.status = f.status;
        s.summary = format!("{}; {}", f.line, s.summary);
        s.advice = match (f.advice, s.advice.take()) {
            (Some(a), Some(b)) => Some(format!("{a} {b}")),
            (a, b) => a.map(str::to_owned).or(b),
        };
    } else if s.status == Status::Fail {
        s.details.push(f.line);
    } else {
        s.summary = format!("{}; {}", s.summary, f.line);
    }
}

/// "0.35 s", "3.4 s", "42 s", "7 min", "1.5 h" (docs/ux/figures.md);
/// below a minute whole seconds unless `fine` (NTP).
fn skew_text(seconds: f64, fine: bool) -> String {
    let a = seconds.abs();
    if a >= 3600.0 {
        format!("{:.1} h", a / 3600.0)
    } else if a >= 60.0 {
        format!("{} min", (a / 60.0) as i64)
    } else if !fine || a >= 10.0 {
        format!("{a:.0} s")
    } else if a >= 1.0 {
        format!("{a:.1} s")
    } else {
        format!("{a:.2} s")
    }
}

/// An NTP offset under a second, with its sign: "+0.12 s", "-0.04 s",
/// "0 s".
fn signed_seconds(d: f64) -> String {
    if (d * 100.0).round() == 0.0 {
        "0 s".to_owned()
    } else {
        format!("{d:+.2} s")
    }
}

fn ipv6(facts: &Facts, timeout: Duration) -> Step {
    if !has_global_v6(facts) {
        return step(Layer::Ipv6, Status::Info, "no IPv6 on this network");
    }
    let wait = timeout.max(Duration::from_secs(3));
    for ip in [CLOUDFLARE_V6, GOOGLE_V6] {
        if let Ok(t) = connect(SocketAddr::new(ip, 443), wait) {
            return step(
                Layer::Ipv6,
                Status::Ok,
                format!("TCP 443 to {ip} in {}", ms(t)),
            );
        }
    }
    with_advice(
        step(
            Layer::Ipv6,
            Status::Warn,
            "IPv6 is set up but does not reach the internet: apps may wait before they fall back to IPv4",
        ),
        "Turn IPv6 off on the router, or have its IPv6 (prefix delegation) fixed.",
    )
}

fn mtu(facts: &Facts, steps: &[Step], timeout: Duration) -> Step {
    let blocked = steps.iter().any(|s| {
        (s.layer == Layer::Gateway && s.status == Status::Skip)
            || (s.layer == Layer::Internet && s.status == Status::Fail)
    });
    if blocked {
        return step(Layer::Mtu, Status::Skip, "needs ICMP and the internet");
    }
    let opts = PmtuOptions {
        timeout: timeout.min(Duration::from_secs(1)),
        jumbo: false,
        ..PmtuOptions::default()
    };
    let toward = probe_target(facts);
    match hoplens_probe::path_mtu(toward, &opts) {
        Ok(r) => match r.mtu {
            None => step(Layer::Mtu, Status::Skip, format!("{toward} does not answer ping")),
            Some(m) if r.black_hole => with_advice(
                step(
                    Layer::Mtu,
                    Status::Warn,
                    format!("packets over {m} bytes vanish without an ICMP error (a path MTU black hole)"),
                ),
                "Large downloads, uploads or a VPN may hang: lower the MTU (for example to 1400) on the router or the VPN.",
            ),
            Some(m) if m < 1500 => {
                let by = r.reported_by.map(|a| format!(", reported by {a}")).unwrap_or_default();
                step(
                    Layer::Mtu,
                    Status::Info,
                    format!("{m} bytes{by} (PPPoE or a tunnel on the way)"),
                )
            }
            Some(m) => step(Layer::Mtu, Status::Ok, format!("{m} bytes")),
        },
        Err(e) => step(Layer::Mtu, Status::Skip, format!("the search failed: {e}")),
    }
}

fn target(t: &Target, timeout: Duration, trust: &hoplens_tls::Trust) -> Step {
    let host = t.host.trim().trim_start_matches('[').trim_end_matches(']');
    let mut details = Vec::new();
    let addrs: Vec<SocketAddr> = if let Ok(ip) = host.parse::<IpAddr>() {
        vec![SocketAddr::new(ip, t.port)]
    } else {
        let public = public_query(host, CLOUDFLARE_V4, timeout).map(|(ips, _)| ips);
        match system_resolve(host, t.port, Duration::from_secs(5)) {
            Ok((a, _)) => {
                if let Ok(p) = &public {
                    let system: Vec<IpAddr> = a.iter().map(SocketAddr::ip).collect();
                    let v4: Vec<&IpAddr> = system.iter().filter(|i| i.is_ipv4()).collect();
                    if !p.is_empty() && !v4.is_empty() && !v4.iter().any(|i| p.contains(i)) {
                        details.push(
                            "the system resolver answers differently from public DNS (company DNS, a VPN, DNS filtering or the hosts file)"
                                .to_owned(),
                        );
                    }
                }
                a
            }
            Err(e) => {
                let s = match public {
                    Ok(p) if !p.is_empty() => with_advice(
                        step(
                            Layer::Target,
                            Status::Fail,
                            format!("{host}: the system resolver does not resolve it ({e}); public DNS does"),
                        ),
                        "The network's DNS does not know this name: a company or VPN name needs the VPN up; otherwise check the hosts file and DNS settings.",
                    ),
                    _ => with_advice(
                        step(Layer::Target, Status::Fail, format!("{host}: no such name ({e})")),
                        "Check the spelling; for a company name, connect the VPN.",
                    ),
                };
                return s;
            }
        }
    };
    let wait = timeout.max(Duration::from_secs(3));
    let mut errors = Vec::new();
    for a in addrs.iter().take(4) {
        match connect(*a, wait) {
            Ok(t) => {
                let mut s = step(
                    Layer::Target,
                    Status::Ok,
                    format!("{host}: connected to {a} in {}", ms(t)),
                );
                s.details = details;
                let starttls = hoplens_tls::StartTls::for_port(a.port());
                if hoplens_tls::TLS_PORTS.contains(&a.port()) || starttls.is_some() {
                    let opts = hoplens_tls::Options {
                        timeout: wait,
                        starttls,
                        ..hoplens_tls::Options::default()
                    };
                    match hoplens_tls::check_addr(*a, host, &opts, trust) {
                        Ok(r) => merge(&mut s, tls_target_finding(host, &r)),
                        Err(e) => s.details.push(format!("TLS: {e}")),
                    }
                }
                return s;
            }
            Err(e) => errors.push((a, e)),
        }
    }
    let refused = errors
        .iter()
        .all(|(_, e)| e.kind() == io::ErrorKind::ConnectionRefused);
    let mut s = if refused {
        with_advice(
            step(
                Layer::Target,
                Status::Fail,
                format!("{host} refuses connections on port {}", t.port),
            ),
            "The host is up but nothing listens on that port: the service is down, or it uses another port.",
        )
    } else {
        with_advice(
            step(Layer::Target, Status::Fail, format!("{host} does not answer on port {}", t.port)),
            "A firewall drops the connection or the host is down: try from another network, or ask its administrator.",
        )
    };
    details.extend(errors.iter().map(|(a, e)| format!("{a}: {e}")));
    s.details = details;
    s
}

/// Corrects a step with what later layers showed: when nothing answered
/// beyond the gateway but DNS queries to public servers did, the way out
/// exists and only TCP is stopped — a firewall or a required proxy, not a
/// dead line.
fn refine(steps: &mut [Step], facts: &Facts) {
    if !facts.public_dns_answers {
        return;
    }
    if let Some(s) = steps
        .iter_mut()
        .find(|s| s.layer == Layer::Internet && s.status == Status::Fail)
    {
        s.summary =
            "DNS reaches public servers but TCP 443 does not: a firewall, or the network requires a proxy"
                .to_owned();
        s.advice = Some(
            "Ask the network's administrator for the proxy settings (or a PAC file), or check the firewall."
                .to_owned(),
        );
    }
}

/// Public IPv4 and IPv6 addresses and the IPv4's AS, for the ticket.
fn public_addresses(timeout: Duration) -> (Option<IpAddr>, Option<IpAddr>, Option<String>) {
    let (v4, v6) = std::thread::scope(|s| {
        let v4 = s.spawn(|| lookup::public_ip(lookup::Family::V4, timeout).ok());
        let v6 = s.spawn(|| lookup::public_ip(lookup::Family::V6, timeout).ok());
        (v4.join().ok().flatten(), v6.join().ok().flatten())
    });
    let cfg = DnsConfig {
        timeout,
        ..DnsConfig::default()
    };
    let asn = v4
        .and_then(|ip| lookup::asn_for_ip(ip, &cfg).ok().flatten())
        .map(|a| match a.as_name {
            Some(name) if !name.is_empty() => format!("AS{} {name}", a.asn),
            _ => format!("AS{}", a.asn),
        });
    (v4, v6, asn)
}

/// The first layer that fails, and what to do; or that nothing fails.
pub fn verdict(steps: &[Step], target: Option<&Target>) -> Verdict {
    if let Some(s) = steps.iter().find(|s| s.status == Status::Fail) {
        let advice = s
            .advice
            .as_deref()
            .map(|a| format!(" {a}"))
            .unwrap_or_default();
        return Verdict {
            layer: Some(s.layer),
            status: Status::Fail,
            text: format!("{}: {}.{advice}", s.layer.title(), s.summary),
        };
    }
    let warns: Vec<String> = steps
        .iter()
        .filter(|s| s.status == Status::Warn)
        .map(|s| format!("{} ({})", s.layer.title(), s.summary))
        .collect();
    let reach = match target {
        Some(t) => format!("the internet and {}", t.host),
        None => "the internet".to_owned(),
    };
    if warns.is_empty() {
        Verdict {
            layer: None,
            status: Status::Ok,
            text: format!("No problem found: this device reaches {reach}."),
        }
    } else {
        Verdict {
            layer: steps
                .iter()
                .find(|s| s.status == Status::Warn)
                .map(|s| s.layer),
            status: Status::Warn,
            text: format!(
                "This device reaches {reach}, with warnings: {}.",
                warns.join("; ")
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tls_report(verdict: TlsVerdict, root: &str) -> hoplens_tls::Report {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        hoplens_tls::Report {
            host: "www.google.com".into(),
            sni: "www.google.com".into(),
            addr: SocketAddr::from(([142, 250, 74, 4], 443)),
            timings: hoplens_tls::Timings::default(),
            version: Some("TLS 1.3".into()),
            cipher: None,
            key_exchange: None,
            alpn: None,
            chain: vec![hoplens_tls::CertInfo {
                subject: "www.google.com".into(),
                issuer: root.into(),
                names: vec!["www.google.com".into()],
                not_before: now - 86_400,
                not_after: now + 60 * 86_400,
                key: "EC 256-bit".into(),
                self_signed: false,
                sha256: String::new(),
                scts: Vec::new(),
            }],
            public: None,
            system: None,
            http: None,
            starttls: None,
            ocsp: None,
            verdict,
        }
    }

    #[test]
    fn https_to_a_public_site() {
        let ok = https_finding("www.google.com", Ok(tls_report(TlsVerdict::Ok, "WR2")));
        assert_eq!(ok.status, Status::Ok);
        assert_eq!(
            ok.line,
            "HTTPS to www.google.com: TLS 1.3, a public certificate from WR2"
        );
        let corp = https_finding(
            "www.google.com",
            Ok(tls_report(
                TlsVerdict::SystemOnly {
                    issuer: "Example Corp Inspection CA".into(),
                },
                "Example Corp Inspection CA",
            )),
        );
        assert_eq!(corp.status, Status::Warn);
        assert!(
            corp.line.starts_with("HTTPS is intercepted: "),
            "{}",
            corp.line
        );
        let av = https_finding(
            "www.google.com",
            Ok(tls_report(
                TlsVerdict::Intercepted {
                    by: "Kaspersky".into(),
                },
                "Kaspersky Root",
            )),
        );
        assert!(
            av.line.starts_with("HTTPS is intercepted by Kaspersky"),
            "{}",
            av.line
        );
        // With this device's trust store read: a certificate it does not
        // trust fails; without it (a phone), it may be a CA the phone has.
        let mut untrusted = tls_report(
            TlsVerdict::Untrusted {
                issuer: "Portal".into(),
            },
            "Portal",
        );
        let phone = https_finding("www.google.com", Ok(untrusted.clone()));
        assert_eq!(phone.status, Status::Warn);
        assert!(phone.line.contains("cannot be read here"), "{}", phone.line);
        untrusted.system = Some(hoplens_tls::Trusted::No(
            hoplens_tls::Problem::UnknownIssuer,
        ));
        let portal = https_finding("www.google.com", Ok(untrusted));
        assert_eq!(portal.status, Status::Fail);
        let cut = https_finding(
            "www.google.com",
            Ok(tls_report(TlsVerdict::HandshakeFailed("reset".into()), "?")),
        );
        assert_eq!(cut.status, Status::Warn);
        assert_eq!(cut.line, "TLS to www.google.com breaks off: reset");
    }

    #[test]
    fn a_worse_finding_leads_the_step() {
        let mut st = step(Layer::Web, Status::Ok, "no captive portal");
        merge(
            &mut st,
            Finding {
                status: Status::Ok,
                line: "HTTPS fine".into(),
                advice: None,
            },
        );
        assert_eq!(
            (st.status, st.summary.as_str()),
            (Status::Ok, "no captive portal")
        );
        assert_eq!(st.details, ["HTTPS fine"]);
        merge(
            &mut st,
            Finding {
                status: Status::Warn,
                line: "HTTPS is intercepted".into(),
                advice: Some("Check."),
            },
        );
        assert_eq!(st.status, Status::Warn);
        assert_eq!(st.summary, "HTTPS is intercepted; no captive portal");
        assert_eq!(st.advice.as_deref(), Some("Check."));
    }

    #[test]
    fn a_hosts_certificate() {
        let ok = tls_target_finding("mail.example.com", &tls_report(TlsVerdict::Ok, "R11"));
        assert_eq!(ok.status, Status::Ok);
        assert!(
            ok.line
                .starts_with("TLS 1.3, certificate from R11, valid until "),
            "{}",
            ok.line
        );
        let soon = tls_target_finding(
            "mail.example.com",
            &tls_report(TlsVerdict::ExpiresSoon { days: 3 }, "R11"),
        );
        assert_eq!(soon.status, Status::Warn);
        let expired =
            tls_target_finding("mail.example.com", &tls_report(TlsVerdict::Expired, "R11"));
        assert_eq!(expired.status, Status::Fail);
        let corp = tls_target_finding(
            "intranet.corp",
            &tls_report(
                TlsVerdict::SystemOnly {
                    issuer: "Corp CA".into(),
                },
                "Corp CA",
            ),
        );
        assert_eq!(
            corp.status,
            Status::Ok,
            "a company CA is normal for an internal host"
        );
    }

    #[test]
    fn a_hosts_starttls() {
        let mut r = tls_report(TlsVerdict::Ok, "WR2");
        r.starttls = Some(hoplens_tls::StartTlsInfo {
            protocol: hoplens_tls::StartTls::Smtp,
            banner: Some("mx.example.com ESMTP".into()),
        });
        let ok = tls_target_finding("mx.example.com", &r);
        assert_eq!(ok.status, Status::Ok);
        assert!(
            ok.line
                .starts_with("TLS 1.3 via STARTTLS, certificate from WR2"),
            "{}",
            ok.line
        );
        r.chain.clear();
        r.verdict =
            TlsVerdict::StartTlsRefused("the server does not offer STARTTLS (502 5.5.1)".into());
        let plain = tls_target_finding("mx.example.com", &r);
        assert_eq!(plain.status, Status::Warn);
        assert_eq!(
            plain.line,
            "mx.example.com: SMTP without TLS: the server does not offer STARTTLS (502 5.5.1)"
        );
        r.verdict = TlsVerdict::StartTlsStripped("XXXXXXXA".into());
        let masked = tls_target_finding("mx.example.com", &r);
        assert_eq!(masked.status, Status::Warn);
        assert!(masked.advice.is_some_and(|a| a.contains("allow-tls")));
        r.verdict = TlsVerdict::StartTlsFailed("no SMTP greeting: timed out".into());
        assert_eq!(
            tls_target_finding("mx.example.com", &r).status,
            Status::Fail
        );
    }

    fn s(layer: Layer, status: Status) -> Step {
        let mut st = step(layer, status, format!("{} was {}", layer.id(), status.id()));
        if status == Status::Fail {
            st.advice = Some("Do this.".into());
        }
        st
    }

    #[test]
    fn the_lowest_failing_layer_is_the_verdict() {
        let steps = [
            s(Layer::Interfaces, Status::Ok),
            s(Layer::Gateway, Status::Warn),
            s(Layer::Internet, Status::Fail),
            s(Layer::Dns, Status::Fail),
        ];
        let v = verdict(&steps, None);
        assert_eq!((v.layer, v.status), (Some(Layer::Internet), Status::Fail));
        assert_eq!(v.text, "Internet: internet was fail. Do this.");
    }

    #[test]
    fn warnings_and_a_clean_run() {
        let warn = verdict(
            &[
                s(Layer::Interfaces, Status::Ok),
                s(Layer::Ipv6, Status::Warn),
            ],
            None,
        );
        assert_eq!((warn.layer, warn.status), (Some(Layer::Ipv6), Status::Warn));
        assert_eq!(
            warn.text,
            "This device reaches the internet, with warnings: IPv6 (ipv6 was warn)."
        );
        let target = Target {
            host: "example.com".into(),
            port: 443,
        };
        let ok = verdict(
            &[s(Layer::Ipv6, Status::Info), s(Layer::Mtu, Status::Skip)],
            Some(&target),
        );
        assert_eq!(
            ok.text,
            "No problem found: this device reaches the internet and example.com."
        );
    }

    #[test]
    fn vpn_interfaces_need_more_than_a_link_local_address() {
        use hoplens_netinfo::IfAddr;
        let iface = |name: &str, ip: &str| Interface {
            name: name.into(),
            up: true,
            running: true,
            loopback: false,
            addrs: vec![IfAddr {
                ip: ip.parse().unwrap(),
                prefix_len: 64,
            }],
        };
        assert!(!is_vpn(&iface("utun0", "fe80::1")));
        assert!(is_vpn(&iface("utun4", "10.8.0.2")));
        assert!(is_vpn(&iface("wg0", "10.0.0.2")));
        assert!(!is_vpn(&iface("en0", "192.168.1.5")));
        assert!(is_vpn(&iface("OpenVPN Wintun", "10.8.0.6")));
        assert!(is_vpn(&iface("Tailscale", "100.101.102.103")));
        assert!(!is_vpn(&iface("Ethernet 2", "192.168.1.5")));
    }

    #[test]
    fn interfaces_are_described_without_link_local_noise() {
        use hoplens_netinfo::IfAddr;
        let iface = |name: &str, addrs: &[(&str, u8)]| Interface {
            name: name.into(),
            up: true,
            running: true,
            loopback: false,
            addrs: addrs
                .iter()
                .map(|(ip, len)| IfAddr {
                    ip: ip.parse().unwrap(),
                    prefix_len: *len,
                })
                .collect(),
        };
        let en0 = iface(
            "en0",
            &[
                ("fe80::450:d44c:8bf6:5e15", 64),
                ("192.168.212.153", 24),
                ("2a11:6c7:1104:8900::1", 64),
                ("2a11:6c7:1104:8900:5c3c:4781:9cb4:a736", 64),
                ("2a11:6c7:1104:8900:a:b:c:d", 64),
                ("fdaf:974d:25f:0:811:4b6d:f7c3:f029", 64),
            ],
        );
        assert_eq!(
            describe_interface(&en0).unwrap(),
            "en0 192.168.212.153/24, 2a11:6c7:1104:8900::/64 (3 addresses), fdaf:974d:25f:0:811:4b6d:f7c3:f029/64"
        );
        assert_eq!(
            describe_interface(&iface("awdl0", &[("fe80::58ae:d4ff:fe85:ad97", 64)])),
            None
        );
        assert_eq!(
            describe_interface(&iface("en5", &[("169.254.10.20", 16)])).as_deref(),
            Some("en5 169.254.10.20/16"),
            "a self-assigned IPv4 address says DHCP did not answer"
        );
    }

    #[test]
    fn usable_addresses() {
        for ok in [
            "192.168.1.5",
            "100.64.0.9",
            "37.99.66.90",
            "198.18.0.1",
            "192.0.2.10",
            "2a11:6c7::5",
            "fd00::5",
        ] {
            assert!(usable(ok.parse().unwrap()), "{ok}");
        }
        for no in [
            "127.0.0.1",
            "169.254.3.4",
            "fe80::1",
            "0.0.0.0",
            "224.0.0.1",
            "::1",
        ] {
            assert!(!usable(no.parse().unwrap()), "{no}");
        }
    }

    #[test]
    fn clock_skew_text() {
        assert_eq!(skew_text(-42.0, false), "42 s");
        assert_eq!(skew_text(3.0, false), "3 s");
        assert_eq!(skew_text(420.0, false), "7 min");
        assert_eq!(skew_text(-5400.0, false), "1.5 h");
        assert_eq!(skew_text(0.351, true), "0.35 s");
        assert_eq!(skew_text(-3.42, true), "3.4 s");
        assert_eq!(skew_text(42.4, true), "42 s");
        assert_eq!(skew_text(421.7, true), "7 min");
        assert_eq!(signed_seconds(0.123), "+0.12 s");
        assert_eq!(signed_seconds(-0.04), "-0.04 s");
        assert_eq!(signed_seconds(-0.004), "0 s");
    }

    fn ntp(skew_s: f64) -> Clock {
        Clock {
            skew_s,
            source: ClockSource::Ntp("time.cloudflare.com".into()),
        }
    }

    fn date(skew_s: f64) -> Clock {
        Clock {
            skew_s,
            source: ClockSource::HttpDate(PORTAL_CHECK_HOST.into()),
        }
    }

    #[test]
    fn the_clock_names_its_source() {
        let line = |c: Clock| clock_finding(&c).line;
        assert_eq!(
            line(ntp(0.123)),
            "clock in sync (+0.12 s, NTP time.cloudflare.com)"
        );
        assert_eq!(
            line(ntp(-0.9)),
            "clock in sync (-0.90 s, NTP time.cloudflare.com)"
        );
        assert_eq!(
            line(ntp(3.42)),
            "clock off by 3.4 s (slow, NTP time.cloudflare.com)"
        );
        assert_eq!(
            line(ntp(-42.0)),
            "clock off by 42 s (fast, NTP time.cloudflare.com)"
        );
        // The Date header counts whole seconds.
        assert_eq!(line(date(-1.0)), "clock in sync (HTTP Date)");
        assert_eq!(line(date(2.0)), "clock off by 2 s (slow, HTTP Date)");
        assert_eq!(clock_finding(&ntp(299.9)).status, Status::Ok);
        let f = clock_finding(&ntp(-420.5));
        assert_eq!(f.status, Status::Warn);
        assert_eq!(
            f.line,
            "this device's clock is off by 7 min (fast, NTP time.cloudflare.com)"
        );
        assert_eq!(f.advice, Some(CLOCK_ADVICE));
        assert_eq!(clock_finding(&date(300.0)).status, Status::Warn);
    }

    #[test]
    fn the_clock_in_the_web_step() {
        let portal_ok = || {
            step(
                Layer::Web,
                Status::Ok,
                "no captive portal (HTTP 204 in 95 ms)",
            )
        };
        let mut s = portal_ok();
        add_clock(&mut s, &ntp(0.12));
        assert_eq!(s.status, Status::Ok);
        assert_eq!(
            s.summary,
            "no captive portal (HTTP 204 in 95 ms); clock in sync (+0.12 s, NTP time.cloudflare.com)"
        );

        // Off by minutes: the clock leads, with its advice.
        let mut s = portal_ok();
        add_clock(&mut s, &date(-600.0));
        assert_eq!(s.status, Status::Warn);
        assert_eq!(
            s.summary,
            "this device's clock is off by 10 min (fast, HTTP Date); no captive portal (HTTP 204 in 95 ms)"
        );
        assert_eq!(s.advice.as_deref(), Some(CLOCK_ADVICE));

        // Port 80 closed: NTP still tells the time; two warnings, both
        // pieces of advice.
        let port80 = || {
            with_advice(
                step(
                    Layer::Web,
                    Status::Warn,
                    "plain HTTP (port 80) does not get through: timed out",
                ),
                "Port 80 is blocked.",
            )
        };
        let mut s = port80();
        add_clock(&mut s, &ntp(0.01));
        assert_eq!(s.status, Status::Warn);
        assert!(
            s.summary
                .ends_with("; clock in sync (+0.01 s, NTP time.cloudflare.com)"),
            "{}",
            s.summary
        );
        assert_eq!(s.advice.as_deref(), Some("Port 80 is blocked."));
        let mut s = port80();
        add_clock(&mut s, &ntp(3600.0));
        assert!(
            s.summary
                .starts_with("this device's clock is off by 1.0 h (slow"),
            "{}",
            s.summary
        );
        assert_eq!(
            s.advice,
            Some(format!("{CLOCK_ADVICE} Port 80 is blocked."))
        );

        assert_eq!(
            ntp_failure(&[
                ("time.cloudflare.com".into(), io::Error::new(io::ErrorKind::TimedOut, "no answer")),
                ("time.google.com".into(), io::Error::new(io::ErrorKind::TimedOut, "no answer")),
            ]),
            "NTP (UDP 123) does not answer: time.cloudflare.com: no answer, time.google.com: no answer"
        );
        assert_eq!(ntp_failure(&[]), "NTP (UDP 123) does not answer in time");

        // A captive portal stays the summary.
        let mut s = step(
            Layer::Web,
            Status::Fail,
            "a captive portal or a proxy answers instead of the web (HTTP 302)",
        );
        add_clock(&mut s, &ntp(-900.0));
        assert_eq!(s.status, Status::Fail);
        assert!(s.summary.starts_with("a captive portal"));
        assert_eq!(
            s.details,
            ["this device's clock is off by 15 min (fast, NTP time.cloudflare.com)"]
        );
    }
}
