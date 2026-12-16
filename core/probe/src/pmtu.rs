//! Path MTU discovery without raw sockets: Echo Requests of growing size with
//! the Don't Fragment bit set, sent from the same ICMP datagram socket as
//! ping.
//!
//! - Linux / Android: `IP_MTU_DISCOVER = IP_PMTUDISC_PROBE` (DF set, the
//!   kernel's cached path MTU ignored, so larger sizes can be retried);
//!   "Fragmentation Needed" / "Packet Too Big" arrive on the error queue with
//!   the next-hop MTU in `ee_info`.
//! - iOS / macOS: `IP_DONTFRAG`; the ICMP error is delivered to the socket,
//!   the MTU is in its header. Over IPv6 apps may not set `IPV6_DONTFRAG` on
//!   ICMPv6 sockets (EPERM), so the system would fragment a size above the
//!   path MTU it has cached (from earlier "Packet Too Big" reports) at the
//!   source, and that size would seem to pass: such sizes are not sent, the
//!   cached value counts as reported instead.
//!
//! - Windows: the IP Helper API with Don't Fragment ([`crate::windows`]);
//!   sizes above the path MTU Windows has cached are not sent, the cache
//!   counts as reported instead (as on Darwin over IPv6).
//!
//! A router that drops large packets without reporting it (filtered ICMP) is
//! a PMTU "black hole": the size limit is still found, by timeouts, and
//! flagged as such.
//!
//! Jumbo frames: toward a target on the local network, when the device's own
//! link takes more than `max` (an Ethernet adapter set to 9000), sizes up to
//! that link MTU are tried too. A switch without jumbo frames drops larger
//! frames silently, so that shows as a black hole at the jumbo sizes. See
//! docs/probing.md.

use std::io;
use std::net::IpAddr;
#[cfg(not(windows))]
use std::net::{SocketAddr, UdpSocket};
use std::ops::ControlFlow;
use std::time::Duration;
#[cfg(not(windows))]
use std::time::Instant;

use crate::{
    checksum, echo_id, strip_ipv4_header, strip_ipv6_header, ICMP6_ECHO_REQUEST,
    ICMP_DEST_UNREACHABLE, ICMP_ECHO_REQUEST, IPV6_HEADER_LEN, PAYLOAD,
};
#[cfg(not(windows))]
use crate::{open, ICMP6_ECHO_REPLY, ICMP_ECHO_REPLY};

const ICMP_FRAG_NEEDED: u8 = 4;
const ICMP6_PACKET_TOO_BIG: u8 = 2;
const IPV4_HEADER_LEN: usize = 20;
const ICMP_HEADER_LEN: usize = 8;

/// Common link MTUs, largest first: jumbo frames (9216, the largest many
/// switches take; 9000; 4470 and 4352 of older links), then RFC 1191
/// plateaus plus today's tunnels (PPPoE 1492, WireGuard 1420, IPv6 minimum
/// 1280).
const PLATEAUS: [u16; 18] = [
    9216, 9000, 4470, 4352, 1500, 1492, 1480, 1472, 1460, 1440, 1420, 1400, 1380, 1340, 1300, 1280,
    1006, 576,
];

/// The largest jumbo size tried, whatever the link says (an InfiniBand or
/// loopback MTU of 65 520 is no Ethernet frame to test).
pub const JUMBO_MAX: u16 = 9216;

/// Sizes above this are jumbo frames.
const ETHERNET_MTU: u16 = 1500;

/// Path MTU discovery settings.
#[derive(Debug, Clone)]
pub struct PmtuOptions {
    /// Largest packet size tried, in bytes (IP header included).
    pub max: u16,
    /// Wait for each probe.
    pub timeout: Duration,
    /// Attempts per size before a silent size counts as too big.
    pub tries: u8,
    /// Upper bound on probes sent in total.
    pub max_probes: u8,
    /// Toward a target on the local network, try sizes up to the device's
    /// own link MTU when it is above `max` (at most [`JUMBO_MAX`]).
    pub jumbo: bool,
}

impl Default for PmtuOptions {
    fn default() -> Self {
        Self {
            max: 1500,
            timeout: Duration::from_secs(1),
            tries: 2,
            max_probes: 24,
            jumbo: true,
        }
    }
}

/// What happened to one probe size.
#[derive(Debug, Clone, PartialEq)]
pub enum PmtuOutcome {
    /// The target answered: the size fits the whole path.
    Reply { rtt: Duration },
    /// A router reported "Fragmentation Needed" / "Packet Too Big".
    TooBig { from: IpAddr, mtu: Option<u16> },
    /// The device itself refused the size (larger than its own link).
    LocalTooBig,
    /// No answer within the timeout, on every try.
    Timeout,
    /// Another ICMP error (e.g. unreachable) — the search stops.
    Unreachable { from: IpAddr, code: u8 },
    /// A router on the way answered: the probe's TTL ran out there (only
    /// TTL-limited probes, see [`locate_black_hole`]), so this size got at
    /// least that far.
    TimeExceeded { from: IpAddr, rtt: Duration },
    /// Not sent: the system already knows a smaller path MTU (from an
    /// earlier report) and would fragment this size (iOS / macOS, IPv6).
    Known { mtu: u16 },
}

#[derive(Debug, Clone, PartialEq)]
pub struct PmtuProbe {
    /// Packet size in bytes, IP header included.
    pub size: u16,
    pub outcome: PmtuOutcome,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PmtuResult {
    /// Largest packet size (bytes, IP header included) that reached the
    /// target. `None` when the target does not answer pings at all.
    pub mtu: Option<u16>,
    /// `mtu` is exact: one byte more is known not to pass (or `mtu` is the
    /// largest size tried).
    pub exact: bool,
    /// Router that reported a smaller MTU, and the MTU it reported.
    pub reported_by: Option<IpAddr>,
    pub reported_mtu: Option<u16>,
    /// Larger packets vanished without any ICMP error: a PMTU black hole.
    pub black_hole: bool,
    /// The device's own link refused larger sizes.
    pub local_limit: bool,
    /// Jumbo frames were tried: the device's link MTU toward the target,
    /// when above `max` (capped at [`JUMBO_MAX`]); the search went up to it.
    pub link_mtu: Option<u16>,
    /// Every probe, in the order sent.
    pub probes: Vec<PmtuProbe>,
}

impl PmtuResult {
    /// The largest size the search could try.
    pub fn largest_tried(&self, opts: &PmtuOptions) -> u16 {
        self.link_mtu.unwrap_or(opts.max)
    }
}

/// Largest TCP payload per segment (MSS) for a path MTU: minus the IP and
/// TCP headers (20 + 20 bytes over IPv4, 40 + 20 over IPv6).
pub fn tcp_mss(mtu: u16, v6: bool) -> u16 {
    mtu.saturating_sub(if v6 { 60 } else { 40 })
}

/// Find the largest packet that reaches `target` without fragmentation.
pub fn path_mtu(target: IpAddr, opts: &PmtuOptions) -> io::Result<PmtuResult> {
    path_mtu_with(target, opts, |_| ControlFlow::Continue(()))
}

/// [`path_mtu`], calling `on_probe` after every probe (live progress);
/// `Break` stops the search early with what is known so far.
pub fn path_mtu_with(
    target: IpAddr,
    opts: &PmtuOptions,
    mut on_probe: impl FnMut(&PmtuProbe) -> ControlFlow<()>,
) -> io::Result<PmtuResult> {
    let v6 = target.is_ipv6();
    let prober = Prober::open(target, None)?;
    let header = if v6 { IPV6_HEADER_LEN } else { IPV4_HEADER_LEN } + ICMP_HEADER_LEN;
    let smallest = (header + PAYLOAD.len()) as u16;
    let link_mtu = if opts.jumbo && crate::is_local_network(target) {
        link_mtu(target)
            .map(|m| m.min(JUMBO_MAX))
            .filter(|&m| m > opts.max)
    } else {
        None
    };

    let mut search = Search::new(link_mtu.unwrap_or(opts.max).max(smallest));
    let mut result = PmtuResult {
        link_mtu,
        ..PmtuResult::default()
    };
    // Jumbo sizes on the LAN wait for a reply as long as ten round trips of
    // the first one (at least 300 ms), not the full timeout: a switch drops
    // them silently, and the search may try a dozen.
    let mut jumbo_wait = opts.timeout;
    // Darwin delivers every ICMP message to every ICMP socket: a random
    // start keeps two searches (one stopped, one new) apart.
    let mut seq: u16 = crate::random_u16();
    let mut size = Some(smallest);
    while let Some(s) = size {
        if result.probes.len() >= usize::from(opts.max_probes) {
            break;
        }
        let mut outcome = PmtuOutcome::Timeout;
        if let Some(not_sent) = prober.not_sent(s) {
            outcome = not_sent;
        } else {
            let wait = if s > ETHERNET_MTU {
                jumbo_wait
            } else {
                opts.timeout
            };
            for _ in 0..opts.tries.max(1) {
                seq = seq.wrapping_add(1);
                outcome = prober.probe(s, seq, wait)?;
                if outcome != PmtuOutcome::Timeout {
                    break;
                }
            }
        }
        if let (Some(_), PmtuOutcome::Reply { rtt }) = (link_mtu, &outcome) {
            if s == smallest {
                jumbo_wait = (*rtt * 10).clamp(Duration::from_millis(300), opts.timeout);
            }
        }
        let done = PmtuProbe {
            size: s,
            outcome: outcome.clone(),
        };
        let stop = on_probe(&done).is_break();
        result.probes.push(done);
        match outcome {
            PmtuOutcome::Reply { .. } => search.fits(s),
            PmtuOutcome::TooBig { from, mtu } => {
                result.reported_by.get_or_insert(from);
                if let Some(m) = mtu {
                    result.reported_mtu = Some(result.reported_mtu.map_or(m, |r| r.min(m)));
                }
                search.too_big(s, mtu);
            }
            PmtuOutcome::LocalTooBig => {
                result.local_limit = true;
                search.too_big(s, None);
            }
            PmtuOutcome::Known { mtu } => {
                result.reported_mtu = Some(result.reported_mtu.map_or(mtu, |r| r.min(mtu)));
                search.too_big(s, Some(mtu));
            }
            PmtuOutcome::Timeout if s == smallest => return Ok(result),
            PmtuOutcome::Timeout => search.silent(s),
            PmtuOutcome::Unreachable { .. } | PmtuOutcome::TimeExceeded { .. } => {
                return Ok(result)
            }
        }
        if stop {
            break;
        }
        size = search.next();
    }
    result.mtu = search.good;
    result.exact = search.exact();
    result.black_hole = search.black_hole && search.good.is_some();
    Ok(result)
}

/// Sends the probes of one search (or of one hop of [`locate_black_hole`]):
/// an ICMP socket with Don't Fragment, or on Windows the IP Helper API.
struct Prober {
    #[cfg(not(windows))]
    sock: UdpSocket,
    /// Set where Don't Fragment cannot be (Darwin, IPv6).
    #[cfg(not(windows))]
    known: Option<KnownPmtu>,
    target: IpAddr,
    #[cfg(windows)]
    ttl: Option<u8>,
}

impl Prober {
    #[cfg(not(windows))]
    fn open(target: IpAddr, ttl: Option<u8>) -> io::Result<Self> {
        let v6 = target.is_ipv6();
        let sock = open(v6, ttl.map(u32::from))?;
        let known = (!set_dont_fragment(&sock, v6)?).then(|| KnownPmtu::new(target));
        Ok(Self {
            sock,
            known,
            target,
        })
    }

    #[cfg(windows)]
    fn open(target: IpAddr, ttl: Option<u8>) -> io::Result<Self> {
        Ok(Self { target, ttl })
    }

    /// Probes carry Don't Fragment, or sizes the system would fragment are
    /// never sent (Windows).
    fn dont_fragment(&self) -> bool {
        #[cfg(not(windows))]
        return self.known.is_none();
        #[cfg(windows)]
        true
    }

    /// The outcome of a size that is not sent: the system already knows a
    /// smaller path MTU (or, on Windows, its own link is smaller).
    fn not_sent(&self, size: u16) -> Option<PmtuOutcome> {
        #[cfg(not(windows))]
        return self
            .known
            .as_ref()
            .and_then(KnownPmtu::get)
            .filter(|&m| size > m)
            .map(|mtu| PmtuOutcome::Known { mtu });
        #[cfg(windows)]
        crate::windows::refused(self.target, size)
    }

    fn probe(&self, size: u16, seq: u16, timeout: Duration) -> io::Result<PmtuOutcome> {
        #[cfg(not(windows))]
        return probe(
            &self.sock,
            self.target,
            self.target.is_ipv6(),
            size,
            seq,
            timeout,
        );
        #[cfg(windows)]
        {
            let _ = seq;
            crate::windows::pmtu_probe(self.target, self.ttl.map(u32::from), size, timeout)
        }
    }
}

/// One hop of [`locate_black_hole`]: what a small and a large probe with
/// this TTL met.
#[derive(Debug, Clone, PartialEq)]
pub struct HopSizes {
    pub ttl: u8,
    pub small: PmtuOutcome,
    pub large: PmtuOutcome,
}

impl HopSizes {
    /// The router at this hop, from its answer to the small probe (the
    /// target answers with an Echo Reply instead: `None`).
    pub fn responder(&self) -> Option<IpAddr> {
        match &self.small {
            PmtuOutcome::TimeExceeded { from, .. } => Some(*from),
            _ => None,
        }
    }
}

/// Where large packets vanish on a path with a PMTU black hole.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BlackHoleTrace {
    /// Sizes probed: one that passes and one that vanished.
    pub small: u16,
    pub large: u16,
    /// TTL 1 up to the hop where the small probe reached the target.
    pub hops: Vec<HopSizes>,
    /// The last hop a large probe reached (its router answered), if any.
    pub reached: Option<(u8, IpAddr)>,
    /// The first hop after that where the small probe was answered and the
    /// large one was not: large packets vanish between `reached` and here.
    pub lost_at: Option<u8>,
}

/// After a black hole: find where large packets vanish. Every TTL up to
/// `max_hops` gets a `small` and a `large` Echo Request with Don't
/// Fragment, all TTLs in parallel. A router answers a probe whose TTL ran
/// out at it — Time Exceeded — only if the probe got there; so the large
/// probe's last answer and the small probe's first answer without a large
/// one bracket the link that drops them. Hops whose routers never answer
/// (filtered ICMP) widen the bracket. `None` when this system cannot set
/// Don't Fragment (iOS over IPv6).
pub fn locate_black_hole(
    target: IpAddr,
    small: u16,
    large: u16,
    max_hops: u8,
    opts: &PmtuOptions,
) -> io::Result<Option<BlackHoleTrace>> {
    let first = crate::random_u16();
    let hops: Vec<Option<HopSizes>> = std::thread::scope(|s| {
        let handles: Vec<_> = (1..=max_hops.max(1))
            .map(|ttl| {
                s.spawn(move || -> io::Result<Option<HopSizes>> {
                    let prober = Prober::open(target, Some(ttl))?;
                    if !prober.dont_fragment() {
                        return Ok(None);
                    }
                    // Distinct sequence numbers per hop and size: Darwin
                    // delivers every ICMP message to every ICMP socket.
                    let mut seq = first.wrapping_add(u16::from(ttl) * 8);
                    let mut send = |size| -> io::Result<PmtuOutcome> {
                        if let Some(not_sent) = prober.not_sent(size) {
                            return Ok(not_sent);
                        }
                        let mut outcome = PmtuOutcome::Timeout;
                        for _ in 0..opts.tries.max(1) {
                            seq = seq.wrapping_add(1);
                            outcome = prober.probe(size, seq, opts.timeout)?;
                            if outcome != PmtuOutcome::Timeout {
                                break;
                            }
                        }
                        Ok(outcome)
                    };
                    let small = send(small)?;
                    let large = send(large)?;
                    Ok(Some(HopSizes { ttl, small, large }))
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("probe thread panicked"))
            .collect::<io::Result<Vec<_>>>()
    })?;
    let Some(hops) = hops.into_iter().collect::<Option<Vec<_>>>() else {
        return Ok(None);
    };
    Ok(Some(bracket(small, large, hops)))
}

/// Cut the hops at the target and find where large probes stop.
pub(crate) fn bracket(small: u16, large: u16, mut hops: Vec<HopSizes>) -> BlackHoleTrace {
    let answered = |o: &PmtuOutcome| {
        matches!(
            o,
            PmtuOutcome::TimeExceeded { .. } | PmtuOutcome::Reply { .. }
        )
    };
    if let Some(end) = hops
        .iter()
        .position(|h| matches!(h.small, PmtuOutcome::Reply { .. }))
    {
        hops.truncate(end + 1);
    }
    let mut trace = BlackHoleTrace {
        small,
        large,
        ..BlackHoleTrace::default()
    };
    for h in &hops {
        match &h.large {
            PmtuOutcome::TimeExceeded { from, .. } => {
                trace.reached = Some((h.ttl, *from));
                trace.lost_at = None;
            }
            PmtuOutcome::Reply { .. } => {
                trace.lost_at = None;
            }
            // Reported, not silent: that is no black hole.
            PmtuOutcome::TooBig { .. } | PmtuOutcome::Known { .. } => {}
            _ if answered(&h.small) && trace.lost_at.is_none() => {
                trace.lost_at = Some(h.ttl);
            }
            _ => {}
        }
    }
    trace.hops = hops;
    trace
}

/// The size search, without sockets: plateaus first, a reported MTU as soon
/// as one arrives, then bisection down to the byte.
#[derive(Debug)]
pub(crate) struct Search {
    max: u16,
    /// Largest size known to pass.
    pub(crate) good: Option<u16>,
    /// Smallest size known not to pass.
    bad: Option<u16>,
    hint: Option<u16>,
    /// The current `bad` comes from silence, not from an ICMP error.
    pub(crate) black_hole: bool,
    tried_max: bool,
    /// A common link MTU just passed: one byte more is tried next, which
    /// settles the usual case without bisecting.
    confirm: Option<u16>,
}

impl Search {
    pub(crate) fn new(max: u16) -> Self {
        Self {
            max,
            good: None,
            bad: None,
            hint: None,
            black_hole: false,
            tried_max: false,
            confirm: None,
        }
    }

    pub(crate) fn fits(&mut self, size: u16) {
        self.good = Some(self.good.map_or(size, |g| g.max(size)));
        if PLATEAUS.contains(&size) {
            self.confirm = size.checked_add(1);
        }
    }

    pub(crate) fn too_big(&mut self, size: u16, mtu: Option<u16>) {
        if self.bad.is_none_or(|b| size < b) {
            self.bad = Some(size);
            self.black_hole = false;
        }
        // A reported MTU is authoritative for that link: sizes above it fail.
        if let Some(m) = mtu.filter(|&m| m < size) {
            self.hint = Some(m);
            if self.bad.is_none_or(|b| m < b) {
                self.bad = Some(m + 1);
            }
        }
    }

    pub(crate) fn silent(&mut self, size: u16) {
        if self.bad.is_none_or(|b| size < b) {
            self.bad = Some(size);
            self.black_hole = true;
        }
    }

    pub(crate) fn exact(&self) -> bool {
        match (self.good, self.bad) {
            (Some(g), Some(b)) => g + 1 >= b,
            (Some(g), None) => g >= self.max,
            _ => false,
        }
    }

    /// Next size to try, or `None` when the answer is known.
    pub(crate) fn next(&mut self) -> Option<u16> {
        let good = self.good?;
        if self.exact() {
            return None;
        }
        if !self.tried_max {
            self.tried_max = true;
            return Some(self.max);
        }
        let bad = self.bad.unwrap_or(self.max + 1);
        let open = |s: u16| s > good && s < bad;
        if let Some(h) = self.hint.take().filter(|&h| open(h)) {
            return Some(h);
        }
        if let Some(c) = self.confirm.take().filter(|&c| open(c)) {
            return Some(c);
        }
        if let Some(&p) = PLATEAUS.iter().find(|&&p| open(p)) {
            return Some(p);
        }
        Some(good + (bad - good) / 2)
    }
}

/// The MTU of the device's own link toward `target`, read without sending
/// anything: what the route's interface takes (Linux may lower it to a path
/// MTU it has cached for the target). `None` where it cannot be read.
pub fn link_mtu(target: IpAddr) -> Option<u16> {
    #[cfg(windows)]
    return crate::windows::link_mtu(target);
    #[cfg(not(windows))]
    {
        let any = if target.is_ipv6() {
            SocketAddr::from((std::net::Ipv6Addr::UNSPECIFIED, 0))
        } else {
            SocketAddr::from((std::net::Ipv4Addr::UNSPECIFIED, 0))
        };
        let sock = UdpSocket::bind(any).ok()?;
        // Connecting a UDP socket picks the route; nothing is sent.
        sock.connect(SocketAddr::new(target, 9)).ok()?;
        route_mtu(&sock, target.is_ipv6())
    }
}

/// Linux / Android: `IP_MTU` / `IPV6_MTU` of a connected socket.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn route_mtu(sock: &UdpSocket, v6: bool) -> Option<u16> {
    use std::os::fd::AsRawFd;
    let (level, name) = if v6 {
        (libc::IPPROTO_IPV6, libc::IPV6_MTU)
    } else {
        (libc::IPPROTO_IP, libc::IP_MTU)
    };
    let mut mtu: libc::c_int = 0;
    let mut len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
    // SAFETY: valid fd; pointer and length describe `mtu`.
    let rc = unsafe {
        libc::getsockopt(
            sock.as_raw_fd(),
            level,
            name,
            (&mut mtu as *mut libc::c_int).cast(),
            &mut len,
        )
    };
    // A loopback's 65 536 does not fit; it is far above any jumbo size.
    (rc == 0 && mtu > 0).then(|| u16::try_from(mtu).unwrap_or(u16::MAX))
}

/// Apple: the interface holding the route's source address, from
/// `getifaddrs` (its link entry carries `if_data.ifi_mtu`). Darwin has no
/// `IP_MTU`.
#[cfg(target_vendor = "apple")]
fn route_mtu(sock: &UdpSocket, _v6: bool) -> Option<u16> {
    use std::ffi::CStr;
    let source = sock.local_addr().ok()?.ip();
    let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: getifaddrs fills `head` with a list freed below.
    if unsafe { libc::getifaddrs(&mut head) } != 0 {
        return None;
    }
    let mut name: Option<Vec<u8>> = None;
    let mut mtus: Vec<(Vec<u8>, u32)> = Vec::new();
    let mut cur = head;
    while !cur.is_null() {
        // SAFETY: `cur` walks the list getifaddrs returned; its fields
        // point into that list.
        let ifa = unsafe { &*cur };
        cur = ifa.ifa_next;
        if ifa.ifa_addr.is_null() || ifa.ifa_name.is_null() {
            continue;
        }
        // SAFETY: a NUL-terminated name from getifaddrs.
        let ifname = unsafe { CStr::from_ptr(ifa.ifa_name) }.to_bytes().to_vec();
        // SAFETY: `ifa_addr` is non-null; its family says its layout.
        match i32::from(unsafe { (*ifa.ifa_addr).sa_family }) {
            libc::AF_INET => {
                // SAFETY: an AF_INET address is a sockaddr_in.
                let sin = unsafe { &*ifa.ifa_addr.cast::<libc::sockaddr_in>() };
                let ip = std::net::Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr));
                if IpAddr::V4(ip) == source {
                    name = Some(ifname);
                }
            }
            libc::AF_INET6 => {
                // SAFETY: an AF_INET6 address is a sockaddr_in6.
                let sin6 = unsafe { &*ifa.ifa_addr.cast::<libc::sockaddr_in6>() };
                let ip = std::net::Ipv6Addr::from(sin6.sin6_addr.s6_addr);
                if IpAddr::V6(ip) == source {
                    name = Some(ifname);
                }
            }
            libc::AF_LINK if !ifa.ifa_data.is_null() => {
                // SAFETY: a link entry's data is the interface's if_data.
                let data = unsafe { &*ifa.ifa_data.cast::<libc::if_data>() };
                mtus.push((ifname, data.ifi_mtu));
            }
            _ => {}
        }
    }
    // SAFETY: frees exactly the list getifaddrs allocated.
    unsafe { libc::freeifaddrs(head) };
    let name = name?;
    mtus.into_iter()
        .find(|(n, _)| *n == name)
        .map(|(_, mtu)| u16::try_from(mtu).unwrap_or(u16::MAX))
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_vendor = "apple",
    windows
)))]
fn route_mtu(_sock: &UdpSocket, _v6: bool) -> Option<u16> {
    None
}

#[cfg(not(windows))]
/// The path MTU the system has cached for a destination, read through a
/// connected UDP socket (`IPV6_PATHMTU`, RFC 3542); connecting sends nothing.
struct KnownPmtu(Option<UdpSocket>);

#[cfg(not(windows))]
impl KnownPmtu {
    fn new(target: IpAddr) -> Self {
        let any = if target.is_ipv6() {
            SocketAddr::from((std::net::Ipv6Addr::UNSPECIFIED, 0))
        } else {
            SocketAddr::from((std::net::Ipv4Addr::UNSPECIFIED, 0))
        };
        let sock = UdpSocket::bind(any)
            .and_then(|s| s.connect(SocketAddr::new(target, 9)).map(|()| s))
            .ok();
        Self(sock)
    }

    #[cfg(target_vendor = "apple")]
    fn get(&self) -> Option<u16> {
        use std::os::fd::AsRawFd;
        // <netinet6/in6.h> (RFC 3542 numbering, which the kernel uses).
        const IPV6_PATHMTU: libc::c_int = 44;
        /// `struct ip6_mtuinfo`.
        #[repr(C)]
        struct MtuInfo {
            addr: libc::sockaddr_in6,
            mtu: u32,
        }
        let sock = self.0.as_ref()?;
        // SAFETY: plain C data; all zeroes is a valid value.
        let mut info: MtuInfo = unsafe { std::mem::zeroed() };
        let mut len = std::mem::size_of::<MtuInfo>() as libc::socklen_t;
        // SAFETY: valid fd; pointer and length describe `info`.
        let rc = unsafe {
            libc::getsockopt(
                sock.as_raw_fd(),
                libc::IPPROTO_IPV6,
                IPV6_PATHMTU,
                (&mut info as *mut MtuInfo).cast(),
                &mut len,
            )
        };
        (rc == 0 && info.mtu > 0).then(|| u16::try_from(info.mtu).unwrap_or(u16::MAX))
    }

    /// Elsewhere Don't Fragment is always set, so nothing is cached here.
    #[cfg(not(target_vendor = "apple"))]
    fn get(&self) -> Option<u16> {
        let _ = &self.0;
        None
    }
}

#[cfg(not(windows))]
/// Set Don't Fragment. `Ok(false)`: the platform does not let apps set it
/// for this family (iOS / macOS, ICMPv6) — the search then avoids sizes the
/// system would fragment, see [`KnownPmtu`].
fn set_dont_fragment(sock: &UdpSocket, v6: bool) -> io::Result<bool> {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    let (level, name, value) = if v6 {
        (
            libc::IPPROTO_IPV6,
            libc::IPV6_MTU_DISCOVER,
            libc::IPV6_PMTUDISC_PROBE,
        )
    } else {
        (
            libc::IPPROTO_IP,
            libc::IP_MTU_DISCOVER,
            libc::IP_PMTUDISC_PROBE,
        )
    };
    #[cfg(target_vendor = "apple")]
    let (level, name, value) = if v6 {
        (libc::IPPROTO_IPV6, libc::IPV6_DONTFRAG, 1)
    } else {
        (libc::IPPROTO_IP, libc::IP_DONTFRAG, 1)
    };
    #[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
    #[allow(clippy::needless_return)]
    {
        let _ = (sock, v6);
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "path MTU discovery is not supported on this platform",
        ));
    }
    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    {
        use std::os::fd::AsRawFd;
        let value: libc::c_int = value;
        // SAFETY: valid fd; pointer and length describe a live c_int.
        let rc = unsafe {
            libc::setsockopt(
                sock.as_raw_fd(),
                level,
                name,
                (&value as *const libc::c_int).cast(),
                std::mem::size_of::<libc::c_int>() as libc::socklen_t,
            )
        };
        if rc == 0 {
            return Ok(true);
        }
        let e = io::Error::last_os_error();
        if cfg!(target_vendor = "apple") && v6 && e.raw_os_error() == Some(libc::EPERM) {
            return Ok(false);
        }
        Err(e)
    }
}

/// Echo Request of `size` bytes on the wire (IP header included).
pub fn build_sized_echo_request(v6: bool, seq: u16, size: u16) -> Vec<u8> {
    let header = if v6 { IPV6_HEADER_LEN } else { IPV4_HEADER_LEN };
    let len = usize::from(size)
        .saturating_sub(header)
        .max(ICMP_HEADER_LEN + PAYLOAD.len());
    let mut p = vec![0u8; len];
    p[0] = if v6 {
        ICMP6_ECHO_REQUEST
    } else {
        ICMP_ECHO_REQUEST
    };
    // Never identifier 0: some NATs drop it, and Darwin sends it as written.
    p[4..6].copy_from_slice(&echo_id().to_be_bytes());
    p[6..8].copy_from_slice(&seq.to_be_bytes());
    p[8..8 + PAYLOAD.len()].copy_from_slice(PAYLOAD);
    if !v6 {
        // ICMPv6 sockets fill the checksum themselves (pseudo-header).
        let c = checksum(&p);
        p[2..4].copy_from_slice(&c.to_be_bytes());
    }
    p
}

/// "Fragmentation Needed" (ICMPv4 3/4) or "Packet Too Big" (ICMPv6 2) for
/// our probe `seq`, with the next-hop MTU when the router sent one.
pub fn parse_too_big(buf: &[u8], v6: bool, seq: u16) -> Option<Option<u16>> {
    if v6 {
        let icmp = strip_ipv6_header(buf)?;
        if icmp.len() < ICMP_HEADER_LEN + IPV6_HEADER_LEN + ICMP_HEADER_LEN
            || icmp[0] != ICMP6_PACKET_TOO_BIG
        {
            return None;
        }
        let probe = &icmp[ICMP_HEADER_LEN + IPV6_HEADER_LEN..];
        let ours =
            probe[0] == ICMP6_ECHO_REQUEST && u16::from_be_bytes([probe[6], probe[7]]) == seq;
        let mtu = u32::from_be_bytes([icmp[4], icmp[5], icmp[6], icmp[7]]);
        ours.then(|| u16::try_from(mtu).ok().filter(|&m| m > 0))
    } else {
        let icmp = strip_ipv4_header(buf)?;
        if icmp.len() < ICMP_HEADER_LEN
            || icmp[0] != ICMP_DEST_UNREACHABLE
            || icmp[1] != ICMP_FRAG_NEEDED
        {
            return None;
        }
        let inner = strip_ipv4_header(&icmp[ICMP_HEADER_LEN..])?;
        let ours = inner.len() >= ICMP_HEADER_LEN
            && inner[0] == ICMP_ECHO_REQUEST
            && u16::from_be_bytes([inner[6], inner[7]]) == seq;
        let mtu = u16::from_be_bytes([icmp[6], icmp[7]]);
        ours.then_some((mtu > 0).then_some(mtu))
    }
}

#[cfg(not(windows))]
fn probe(
    sock: &UdpSocket,
    target: IpAddr,
    v6: bool,
    size: u16,
    seq: u16,
    timeout: Duration,
) -> io::Result<PmtuOutcome> {
    let packet = build_sized_echo_request(v6, seq, size);
    let to = SocketAddr::new(target, 0);
    let started = Instant::now();
    let mut sent = sock.send_to(&packet, to);
    // A late error of an earlier probe fails one send; a second failure is
    // the device's own limit.
    if sent.as_ref().is_err_and(crate::is_pending_icmp_error) {
        sent = sock.send_to(&packet, to);
    }
    match sent {
        Ok(_) => {}
        Err(e) if is_too_big(&e) => return Ok(PmtuOutcome::LocalTooBig),
        Err(e) => return Err(e),
    }
    wait(sock, v6, seq, started, timeout)
}

#[cfg(not(windows))]
fn is_too_big(e: &io::Error) -> bool {
    #[cfg(unix)]
    {
        e.raw_os_error() == Some(libc::EMSGSIZE)
    }
    #[cfg(not(unix))]
    {
        let _ = e;
        false
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn wait(
    sock: &UdpSocket,
    v6: bool,
    seq: u16,
    started: Instant,
    timeout: Duration,
) -> io::Result<PmtuOutcome> {
    use crate::errqueue;
    use std::os::fd::AsRawFd;
    let fd = sock.as_raw_fd();
    let mut buf = [0u8; 2048];
    let (too_big, unreachable, time_exceeded) = if v6 {
        (
            ICMP6_PACKET_TOO_BIG,
            crate::ICMP6_DEST_UNREACHABLE,
            crate::ICMP6_TIME_EXCEEDED,
        )
    } else {
        (
            ICMP_DEST_UNREACHABLE,
            ICMP_DEST_UNREACHABLE,
            crate::ICMP_TIME_EXCEEDED,
        )
    };
    loop {
        let elapsed = started.elapsed();
        if elapsed >= timeout {
            return Ok(PmtuOutcome::Timeout);
        }
        let ready = errqueue::wait(fd, timeout - elapsed)?;
        if ready.error {
            while let Some(err) = errqueue::recv(fd)? {
                if err.seq != Some(seq) {
                    continue;
                }
                let Some(from) = err.offender else { continue };
                let frag_needed = !v6 && err.icmp_code == ICMP_FRAG_NEEDED;
                if err.icmp_type == too_big && (v6 || frag_needed) {
                    let mtu = u16::try_from(err.info).ok().filter(|&m| m > 0);
                    return Ok(PmtuOutcome::TooBig { from, mtu });
                }
                if err.icmp_type == time_exceeded {
                    return Ok(PmtuOutcome::TimeExceeded {
                        from,
                        rtt: started.elapsed(),
                    });
                }
                if err.icmp_type == unreachable {
                    return Ok(PmtuOutcome::Unreachable {
                        from,
                        code: err.icmp_code,
                    });
                }
            }
        }
        if ready.readable {
            match sock.recv_from(&mut buf) {
                Ok((n, _)) => {
                    if is_echo_reply(&buf[..n], v6, seq) {
                        return Ok(PmtuOutcome::Reply {
                            rtt: started.elapsed(),
                        });
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                // The pending ICMP error is also reported as a socket error.
                Err(e) if is_too_big(&e) || crate::is_icmp_errno(&e) => {}
                Err(e) => return Err(e),
            }
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "android", windows)))]
fn wait(
    sock: &UdpSocket,
    v6: bool,
    seq: u16,
    started: Instant,
    timeout: Duration,
) -> io::Result<PmtuOutcome> {
    let mut buf = [0u8; 2048];
    loop {
        let elapsed = started.elapsed();
        if elapsed >= timeout {
            return Ok(PmtuOutcome::Timeout);
        }
        sock.set_read_timeout(Some(timeout - elapsed))?;
        let (n, from) = match sock.recv_from(&mut buf) {
            Ok(v) => v,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                return Ok(PmtuOutcome::Timeout)
            }
            Err(e) => return Err(e),
        };
        let data = &buf[..n];
        if is_echo_reply(data, v6, seq) {
            return Ok(PmtuOutcome::Reply {
                rtt: started.elapsed(),
            });
        }
        if let Some(mtu) = parse_too_big(data, v6, seq) {
            return Ok(PmtuOutcome::TooBig {
                from: from.ip(),
                mtu,
            });
        }
        let other = if v6 {
            crate::parse_reply_v6(data, seq)
        } else {
            crate::parse_reply(data, seq)
        };
        match other {
            Some(crate::ReplyKind::Unreachable(code)) => {
                return Ok(PmtuOutcome::Unreachable {
                    from: from.ip(),
                    code,
                })
            }
            Some(crate::ReplyKind::TimeExceeded) => {
                return Ok(PmtuOutcome::TimeExceeded {
                    from: from.ip(),
                    rtt: started.elapsed(),
                })
            }
            _ => {}
        }
    }
}

#[cfg(not(windows))]
fn is_echo_reply(buf: &[u8], v6: bool, seq: u16) -> bool {
    let icmp = if v6 {
        strip_ipv6_header(buf)
    } else {
        strip_ipv4_header(buf)
    };
    let reply = if v6 {
        ICMP6_ECHO_REPLY
    } else {
        ICMP_ECHO_REPLY
    };
    icmp.is_some_and(|i| i.len() >= 8 && i[0] == reply && u16::from_be_bytes([i[6], i[7]]) == seq)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Drive the search against a path whose MTU is `mtu`; `icmp` says whether
    /// routers report it. Returns (sizes tried, result).
    fn run(mtu: u16, icmp: bool) -> (Vec<u16>, Search) {
        run_up_to(1500, mtu, icmp)
    }

    /// [`run`] with the largest size `max` (a jumbo link MTU).
    fn run_up_to(max: u16, mtu: u16, icmp: bool) -> (Vec<u16>, Search) {
        let mut s = Search::new(max);
        let mut tried = vec![44];
        s.fits(44);
        while let Some(size) = s.next() {
            tried.push(size);
            if size <= mtu {
                s.fits(size);
            } else if icmp {
                s.too_big(size, Some(mtu));
            } else {
                s.silent(size);
            }
            assert!(tried.len() < 30, "search does not converge: {tried:?}");
        }
        (tried, s)
    }

    #[test]
    fn jumbo_frames_that_pass_take_one_probe() {
        let (tried, s) = run_up_to(9000, 9000, false);
        assert_eq!(tried, [44, 9000]);
        assert_eq!((s.good, s.exact()), (Some(9000), true));
    }

    #[test]
    fn a_switch_without_jumbo_frames_is_found_quickly() {
        // The link takes 9000; a switch drops anything above 1500 silently.
        let (tried, s) = run_up_to(9000, 1500, false);
        assert_eq!(&tried[..5], [44, 9000, 4470, 4352, 1500]);
        assert_eq!((s.good, s.exact(), s.black_hole), (Some(1500), true, true));
        // Within the probe budget (24), the jumbo range bisected to the byte.
        assert!(tried.len() <= 20, "{tried:?}");
        // A jumbo switch limited to 9000 behind a 9216 link.
        let (tried, s) = run_up_to(9216, 9000, false);
        assert_eq!(tried, [44, 9216, 9000, 9001]);
        assert_eq!((s.good, s.exact()), (Some(9000), true));
    }

    #[test]
    fn without_a_jumbo_link_the_plateaus_start_at_1500() {
        let (tried, _) = run(1400, false);
        assert!(tried.iter().all(|&t| t <= 1500), "{tried:?}");
    }

    fn hop(ttl: u8, small: Option<&str>, large: Option<&str>) -> HopSizes {
        let te = |a: &str| PmtuOutcome::TimeExceeded {
            from: a.parse().unwrap(),
            rtt: Duration::from_millis(1),
        };
        HopSizes {
            ttl,
            small: small.map_or(PmtuOutcome::Timeout, te),
            large: large.map_or(PmtuOutcome::Timeout, te),
        }
    }

    fn reply() -> PmtuOutcome {
        PmtuOutcome::Reply {
            rtt: Duration::from_millis(2),
        }
    }

    #[test]
    fn large_packets_vanish_after_the_last_router_they_reach() {
        let mut hops = vec![
            hop(1, Some("10.0.0.1"), Some("10.0.0.1")),
            hop(2, Some("10.0.0.2"), Some("10.0.0.2")),
            hop(3, Some("10.0.0.3"), None),
            hop(4, None, None),
        ];
        hops[3].small = reply(); // the target, small size only
        hops.push(hop(5, None, None)); // past the target: cut
        hops[4].small = reply();
        let t = bracket(1200, 1201, hops);
        assert_eq!(t.hops.len(), 4);
        assert_eq!(t.reached, Some((2, "10.0.0.2".parse().unwrap())));
        assert_eq!(t.lost_at, Some(3));
        assert_eq!(t.hops[1].responder(), Some("10.0.0.2".parse().unwrap()));
    }

    #[test]
    fn silent_routers_widen_the_bracket() {
        // Hop 2 never answers; large probes reach hop 1, then nothing:
        // the drop is between hop 1 and hop 3, where small ones get an answer.
        let t = bracket(
            1200,
            1201,
            vec![
                hop(1, Some("10.0.0.1"), Some("10.0.0.1")),
                hop(2, None, None),
                hop(3, Some("10.0.0.3"), None),
            ],
        );
        assert_eq!(t.reached.map(|r| r.0), Some(1));
        assert_eq!(t.lost_at, Some(3));
        // Large probes that reach every router: nothing to bracket.
        let t = bracket(1200, 1201, vec![hop(1, Some("10.0.0.1"), Some("10.0.0.1"))]);
        assert_eq!(t.lost_at, None);
    }

    #[test]
    fn full_mtu_takes_one_probe_after_the_check() {
        let (tried, s) = run(1500, true);
        assert_eq!(tried, vec![44, 1500]);
        assert_eq!(s.good, Some(1500));
        assert!(s.exact());
    }

    #[test]
    fn reported_mtu_is_tried_next() {
        let (tried, s) = run(1400, true);
        assert_eq!(tried, vec![44, 1500, 1400]);
        assert_eq!(s.good, Some(1400));
        assert!(s.exact() && !s.black_hole);
    }

    #[test]
    fn odd_mtu_is_found_to_the_byte() {
        let (_, s) = run(1433, true);
        assert_eq!(s.good, Some(1433));
        let (tried, s) = run(1433, false);
        assert_eq!(s.good, Some(1433));
        assert!(s.exact() && s.black_hole, "{tried:?}");
    }

    #[test]
    fn black_hole_uses_plateaus_first() {
        let (tried, s) = run(1492, false);
        // 1492 passes: one byte more settles it.
        assert_eq!(tried, vec![44, 1500, 1492, 1493]);
        assert_eq!(s.good, Some(1492));
        assert!(s.black_hole);
    }

    fn v4_header(proto: u8) -> Vec<u8> {
        let mut h = vec![0u8; 20];
        h[0] = 0x45;
        h[9] = proto;
        h
    }

    #[test]
    fn parses_fragmentation_needed() {
        let probe = build_sized_echo_request(false, 77, 1500);
        let mut icmp = vec![3, 4, 0, 0, 0, 0, 0x05, 0x78]; // next-hop MTU 1400
        icmp.extend(v4_header(1));
        icmp.extend_from_slice(&probe[..8]);
        let mut packet = v4_header(1);
        packet.extend(&icmp);
        assert_eq!(parse_too_big(&packet, false, 77), Some(Some(1400)));
        assert_eq!(
            parse_too_big(&icmp, false, 77),
            Some(Some(1400)),
            "Linux layout"
        );
        assert_eq!(parse_too_big(&packet, false, 78), None, "another probe");
    }

    #[test]
    fn parses_packet_too_big() {
        let probe = build_sized_echo_request(true, 9, 1500);
        let mut icmp = vec![2, 0, 0, 0, 0, 0, 0x05, 0x00]; // MTU 1280
        let mut inner = vec![0u8; 40];
        inner[0] = 0x60;
        inner[6] = 58;
        icmp.extend(inner);
        icmp.extend_from_slice(&probe[..8]);
        assert_eq!(parse_too_big(&icmp, true, 9), Some(Some(1280)));
        assert_eq!(parse_too_big(&icmp, true, 10), None);
    }

    #[test]
    fn sized_request_has_the_wire_size() {
        assert_eq!(build_sized_echo_request(false, 1, 1500).len(), 1480);
        assert_eq!(build_sized_echo_request(true, 1, 1500).len(), 1460);
        let small = build_sized_echo_request(false, 1, 10);
        assert_eq!(
            small.len(),
            8 + PAYLOAD.len(),
            "never below header + marker"
        );
        assert_eq!(checksum(&build_sized_echo_request(false, 5, 1400)), 0);
    }

    #[test]
    fn sized_request_never_has_identifier_zero() {
        for v6 in [false, true] {
            let p = build_sized_echo_request(v6, 1, 1400);
            assert_eq!(u16::from_be_bytes([p[4], p[5]]), crate::echo_id());
            assert_ne!(crate::echo_id(), 0);
        }
    }
}
