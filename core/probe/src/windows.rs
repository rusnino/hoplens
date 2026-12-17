//! Windows: Echo Requests through the IP Helper API (`IcmpSendEcho2`,
//! `Icmp6SendEcho2`). Windows has no ICMP datagram ("ping") sockets, and raw
//! sockets need an administrator; this API needs neither. Windows chooses
//! the ICMP identifier and sequence number itself, and the call blocks until
//! a reply, an ICMP error or the timeout. Ping, traceroute (one call per
//! probe, in parallel), path MTU and the LAN sweep all go through [`echo`];
//! see docs/probing.md#windows.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::ops::ControlFlow;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{GetLastError, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetBestInterfaceEx, GetIpInterfaceEntry, GetIpPathTable, Icmp6CreateFile,
    Icmp6SendEcho2, IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho2, InitializeIpInterfaceEntry,
    ICMPV6_ECHO_REPLY_LH, ICMP_ECHO_REPLY, IP_OPTION_INFORMATION, MIB_IPINTERFACE_ROW,
    MIB_IPPATH_TABLE,
};
use windows_sys::Win32::Networking::WinSock::{
    AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN6, SOCKADDR_INET,
};

use crate::pmtu::PmtuOutcome;
use crate::sweep::SweepOptions;
use crate::{Outcome, PAYLOAD};

// Reply status codes (ipexport.h); the IPv6 names share most numbers.
const IP_SUCCESS: u32 = 0;
const IP_DEST_NET_UNREACHABLE: u32 = 11002; // IPv6: no route
const IP_DEST_HOST_UNREACHABLE: u32 = 11003; // IPv6: address unreachable
const IP_DEST_PROT_UNREACHABLE: u32 = 11004; // IPv6: administratively prohibited
const IP_DEST_PORT_UNREACHABLE: u32 = 11005;
const IP_PACKET_TOO_BIG: u32 = 11009;
const IP_REQ_TIMED_OUT: u32 = 11010;
const IP_TTL_EXPIRED_TRANSIT: u32 = 11013; // IPv6: hop limit exceeded
const IP_TTL_EXPIRED_REASSEM: u32 = 11014;
const IP_DEST_UNREACHABLE: u32 = 11040; // IPv6, other codes
const IP_TIME_EXCEEDED: u32 = 11041; // IPv6

/// Don't Fragment (`IP_FLAG_DF`).
const IP_FLAG_DF: u8 = 0x2;

/// An ICMP handle, closed on drop.
struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: a handle from IcmpCreateFile / Icmp6CreateFile, closed once.
        unsafe {
            IcmpCloseHandle(self.0);
        }
    }
}

fn open(v6: bool) -> io::Result<Handle> {
    // SAFETY: no arguments; the result is checked.
    let h = unsafe {
        if v6 {
            Icmp6CreateFile()
        } else {
            IcmpCreateFile()
        }
    };
    if h == INVALID_HANDLE_VALUE || h.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(Handle(h))
}

/// What one call returned, before it becomes an [`Outcome`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Echo {
    /// The API's status (`IP_SUCCESS`, `IP_TTL_EXPIRED_TRANSIT`, …).
    pub status: u32,
    /// Who answered; `None` when nothing did and the status is the call's
    /// own error: a timeout, or a size the system refused to send (Don't
    /// Fragment above its path MTU, `IP_PACKET_TOO_BIG`).
    pub from: Option<IpAddr>,
    pub rtt: Duration,
}

/// One Echo Request with `data` as its payload; `ttl` (hop limit) when
/// given, Don't Fragment on request (IPv4).
pub(crate) fn echo(
    target: IpAddr,
    ttl: Option<u32>,
    timeout: Duration,
    data: &[u8],
    dont_fragment: bool,
) -> io::Result<Outcome> {
    let e = send(target, ttl, timeout, data, dont_fragment)?;
    match e.from {
        Some(from) => outcome(e.status, from, e.rtt, target.is_ipv6())
            .ok_or_else(|| io::Error::from_raw_os_error(e.status as i32)),
        // Nothing answered: a timeout, or the system's own refusal (no
        // route, a size it will not send) — never an answer from the target.
        None if e.status == IP_REQ_TIMED_OUT => Ok(Outcome::Timeout),
        None => Err(local_error(e.status)),
    }
}

/// The status of a call that got no reply: its error, and a timeout if
/// the error says success.
fn silent(error: u32) -> u32 {
    if error == IP_SUCCESS {
        IP_REQ_TIMED_OUT
    } else {
        error
    }
}

/// A status Windows returned without sending or without an answer.
fn local_error(status: u32) -> io::Error {
    // The kinds the socket paths report for the same failures, so the
    // CLI's hints (errors.rs) read the same on every system.
    let (kind, what) = match status {
        IP_DEST_NET_UNREACHABLE => (io::ErrorKind::NetworkUnreachable, "no route to the network"),
        IP_DEST_HOST_UNREACHABLE => (
            io::ErrorKind::HostUnreachable,
            "the host is unreachable from this computer",
        ),
        IP_PACKET_TOO_BIG => (
            io::ErrorKind::InvalidInput,
            "the packet is larger than this computer's link",
        ),
        _ => return io::Error::from_raw_os_error(status as i32),
    };
    io::Error::new(kind, format!("{what} (IP status {status})"))
}

/// [`echo`] without the mapping: the status and the responder as they came.
pub(crate) fn send(
    target: IpAddr,
    ttl: Option<u32>,
    timeout: Duration,
    data: &[u8],
    dont_fragment: bool,
) -> io::Result<Echo> {
    let size = u16::try_from(data.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "payload too large"))?;
    let opts = IP_OPTION_INFORMATION {
        Ttl: ttl.map_or(128, |t| t.clamp(1, 255) as u8),
        Tos: 0,
        Flags: if dont_fragment { IP_FLAG_DF } else { 0 },
        OptionsSize: 0,
        OptionsData: ptr::null_mut(),
    };
    // The reply struct, the echoed data, 8 bytes for an ICMP error and room
    // for the error's quoted packet; u64 cells keep the struct aligned.
    let len = std::mem::size_of::<ICMP_ECHO_REPLY>() + data.len() + 8 + 576;
    let mut buf = vec![0u64; len.div_ceil(8)];
    let buf_bytes = (buf.len() * 8) as u32;
    let ms = timeout.as_millis().clamp(1, u128::from(u32::MAX)) as u32;
    let started = Instant::now();
    // The call's error is read before the handle closes: closing it can
    // reset the thread's last error to 0 (IP_SUCCESS), which turned a
    // timeout into a reply from the target (v0.58.0).
    let last_error = |replies: u32| {
        if replies == 0 {
            // SAFETY: reads the calling thread's last error.
            unsafe { GetLastError() }
        } else {
            0
        }
    };
    let (replies, error) = match target {
        IpAddr::V4(v4) => {
            let h = open(false)?;
            // SAFETY: all pointers are valid for the call; the buffer is
            // `buf_bytes` long; no event or APC, so the call is synchronous.
            let replies = unsafe {
                IcmpSendEcho2(
                    h.0,
                    ptr::null_mut(),
                    None,
                    ptr::null(),
                    u32::from_ne_bytes(v4.octets()),
                    data.as_ptr().cast(),
                    size,
                    &opts,
                    buf.as_mut_ptr().cast(),
                    buf_bytes,
                    ms,
                )
            };
            (replies, last_error(replies))
        }
        IpAddr::V6(v6) => {
            let h = open(true)?;
            // SAFETY: zeroed sockaddrs are valid; only family and address set.
            let mut source: SOCKADDR_IN6 = unsafe { std::mem::zeroed() };
            source.sin6_family = AF_INET6;
            let mut dest: SOCKADDR_IN6 = unsafe { std::mem::zeroed() };
            dest.sin6_family = AF_INET6;
            dest.sin6_addr.u.Byte = v6.octets();
            // SAFETY: as for IPv4.
            let replies = unsafe {
                Icmp6SendEcho2(
                    h.0,
                    ptr::null_mut(),
                    None,
                    ptr::null(),
                    &source,
                    &dest,
                    data.as_ptr().cast(),
                    size,
                    &opts,
                    buf.as_mut_ptr().cast(),
                    buf_bytes,
                    ms,
                )
            };
            (replies, last_error(replies))
        }
    };
    let rtt = started.elapsed();
    if replies == 0 {
        // Seen on a Windows runner: a timeout is IP_REQ_TIMED_OUT here, and
        // a Don't Fragment size above the cached path MTU fails at once
        // with IP_PACKET_TOO_BIG, nothing sent. No reply is never a reply.
        return Ok(Echo {
            status: silent(error),
            from: None,
            rtt,
        });
    }
    let (status, from) = match target {
        IpAddr::V4(_) => {
            // SAFETY: the API wrote at least one ICMP_ECHO_REPLY at the start
            // of the aligned buffer.
            let r: ICMP_ECHO_REPLY = unsafe { ptr::read(buf.as_ptr().cast()) };
            (
                r.Status,
                IpAddr::V4(Ipv4Addr::from(r.Address.to_ne_bytes())),
            )
        }
        IpAddr::V6(_) => {
            // SAFETY: as above, an ICMPV6_ECHO_REPLY.
            let r: ICMPV6_ECHO_REPLY_LH = unsafe { ptr::read(buf.as_ptr().cast()) };
            let mut octets = [0u8; 16];
            // A copy: the struct is packed.
            let words = r.Address.sin6_addr;
            for (i, w) in words.iter().enumerate() {
                octets[2 * i..2 * i + 2].copy_from_slice(&w.to_ne_bytes());
            }
            (r.Status, IpAddr::V6(Ipv6Addr::from(octets)))
        }
    };
    Ok(Echo {
        status,
        from: Some(from),
        rtt,
    })
}

/// A reply status as an [`Outcome`]; `None` for one that is no answer at
/// all (a local failure). Unreachable codes are the ICMP ones of the family.
fn outcome(status: u32, from: IpAddr, rtt: Duration, v6: bool) -> Option<Outcome> {
    let unreachable = |code: u8| Some(Outcome::Unreachable { from, code, rtt });
    match status {
        IP_SUCCESS => Some(Outcome::EchoReply { from, rtt }),
        IP_TTL_EXPIRED_TRANSIT | IP_TTL_EXPIRED_REASSEM | IP_TIME_EXCEEDED => {
            Some(Outcome::TimeExceeded { from, rtt })
        }
        IP_REQ_TIMED_OUT => Some(Outcome::Timeout),
        IP_DEST_NET_UNREACHABLE => unreachable(0),
        IP_DEST_HOST_UNREACHABLE => unreachable(if v6 { 3 } else { 1 }),
        IP_DEST_PROT_UNREACHABLE => unreachable(if v6 { 1 } else { 2 }),
        IP_DEST_PORT_UNREACHABLE => unreachable(if v6 { 4 } else { 3 }),
        // IPv4 "fragmentation needed"; IPv6 reports Packet Too Big apart.
        IP_PACKET_TOO_BIG => unreachable(4),
        IP_DEST_UNREACHABLE => unreachable(0),
        _ => None,
    }
}

/// One probe of [`crate::path_mtu`]: `size` bytes on the wire (IP header
/// included), Don't Fragment (IPv4), `ttl` when limited.
///
/// Windows sends nothing above the path MTU it has cached for the target:
/// IPv4 fails the call at once, IPv6 would fragment the probe at the source
/// (the API has no Don't Fragment for it) and it would seem to pass. So a
/// size above the cache is not sent ([`refused`]), and a probe that comes
/// back silent while the cache dropped below its size met a router's report
/// the API did not hand back.
pub(crate) fn pmtu_probe(
    target: IpAddr,
    ttl: Option<u32>,
    size: u16,
    timeout: Duration,
) -> io::Result<PmtuOutcome> {
    if let Some(o) = refused(target, size) {
        return Ok(o);
    }
    let header = if target.is_ipv6() { 48 } else { 28 };
    let data = vec![0u8; usize::from(size).saturating_sub(header).max(PAYLOAD.len())];
    let e = send(target, ttl, timeout, &data, true)?;
    let lowered = || path_mtu(target).filter(|&m| m < size);
    Ok(match (e.status, e.from) {
        (IP_SUCCESS, _) => PmtuOutcome::Reply { rtt: e.rtt },
        (IP_PACKET_TOO_BIG, Some(from)) => PmtuOutcome::TooBig {
            from,
            mtu: lowered(),
        },
        (IP_PACKET_TOO_BIG, None) => refused(target, size).unwrap_or(PmtuOutcome::LocalTooBig),
        (IP_REQ_TIMED_OUT, _) => {
            lowered().map_or(PmtuOutcome::Timeout, |mtu| PmtuOutcome::Known { mtu })
        }
        (IP_TTL_EXPIRED_TRANSIT | IP_TTL_EXPIRED_REASSEM | IP_TIME_EXCEEDED, Some(from)) => {
            PmtuOutcome::TimeExceeded { from, rtt: e.rtt }
        }
        (status, Some(from)) => match outcome(status, from, e.rtt, target.is_ipv6()) {
            Some(Outcome::Unreachable { from, code, .. }) => {
                PmtuOutcome::Unreachable { from, code }
            }
            Some(Outcome::TimeExceeded { from, rtt }) => PmtuOutcome::TimeExceeded { from, rtt },
            Some(Outcome::EchoReply { rtt, .. }) => PmtuOutcome::Reply { rtt },
            Some(Outcome::Timeout) => PmtuOutcome::Timeout,
            None => return Err(io::Error::from_raw_os_error(status as i32)),
        },
        (status, None) => return Err(local_error(status)),
    })
}

/// What Windows does with a size above the path MTU it has cached for
/// `target`: `Known` when a router reported that MTU (it is below the
/// link's), `LocalTooBig` when it is the device's own link. `None`: the size
/// may be sent.
pub(crate) fn refused(target: IpAddr, size: u16) -> Option<PmtuOutcome> {
    refusal(size, path_mtu(target), link_mtu(target))
}

fn refusal(size: u16, path: Option<u16>, link: Option<u16>) -> Option<PmtuOutcome> {
    let path = path.filter(|&p| size > p)?;
    Some(match link {
        Some(l) if path < l => PmtuOutcome::Known { mtu: path },
        _ => PmtuOutcome::LocalTooBig,
    })
}

/// The path MTU Windows has cached for `target` (`GetIpPathTable`): the
/// link's MTU at first, lowered by a router's "Fragmentation Needed" /
/// "Packet Too Big". `None` before anything was sent there.
pub(crate) fn path_mtu(target: IpAddr) -> Option<u16> {
    let mut table: *mut MIB_IPPATH_TABLE = ptr::null_mut();
    // SAFETY: the API allocates the table; it is freed below.
    if unsafe { GetIpPathTable(AF_UNSPEC, &mut table) } != 0 || table.is_null() {
        return None;
    }
    // SAFETY: `table` holds `NumEntries` rows, valid until FreeMibTable.
    let rows = unsafe {
        std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize)
    };
    let mtu = rows
        .iter()
        .filter(|r| inet(&r.Destination) == Some(target))
        .map(|r| r.PathMtu)
        .min();
    // SAFETY: frees the table GetIpPathTable allocated, once.
    unsafe { FreeMibTable(table.cast()) };
    mtu.map(|m| u16::try_from(m).unwrap_or(u16::MAX))
}

/// The MTU of the interface Windows would use toward `target` (loopback's
/// 4 294 967 295 becomes 65 535), read without sending anything.
pub(crate) fn link_mtu(target: IpAddr) -> Option<u16> {
    let addr = socket2::SockAddr::from(SocketAddr::new(target, 0));
    let mut index = 0u32;
    // SAFETY: a valid sockaddr of its family; `index` receives the result.
    if unsafe { GetBestInterfaceEx(addr.as_ptr().cast(), &mut index) } != 0 {
        return None;
    }
    // SAFETY: zeroed is a valid start; Initialize sets the defaults.
    let mut row: MIB_IPINTERFACE_ROW = unsafe { std::mem::zeroed() };
    // SAFETY: `row` is a live MIB_IPINTERFACE_ROW.
    unsafe { InitializeIpInterfaceEntry(&mut row) };
    row.Family = if target.is_ipv6() { AF_INET6 } else { AF_INET };
    row.InterfaceIndex = index;
    // SAFETY: family and index set; the API fills the rest.
    if unsafe { GetIpInterfaceEntry(&mut row) } != 0 {
        return None;
    }
    Some(u16::try_from(row.NlMtu).unwrap_or(u16::MAX))
}

fn inet(a: &SOCKADDR_INET) -> Option<IpAddr> {
    // SAFETY: the family says which member is valid.
    unsafe {
        match a.si_family {
            AF_INET => Some(IpAddr::V4(Ipv4Addr::from(
                a.Ipv4.sin_addr.S_un.S_addr.to_ne_bytes(),
            ))),
            AF_INET6 => Some(IpAddr::V6(Ipv6Addr::from(a.Ipv6.sin6_addr.u.Byte))),
            _ => None,
        }
    }
}

/// Calls at a time in [`sweep`]: each one blocks a thread until its reply
/// or the timeout.
const SWEEP_WORKERS: usize = 64;

/// [`crate::sweep`] on Windows: one call per address, at most
/// [`SWEEP_WORKERS`] at a time, started `interval` apart; rounds re-send to
/// the addresses still silent.
pub(crate) fn sweep(
    targets: &[IpAddr],
    opts: &SweepOptions,
    on_reply: &mut impl FnMut(usize, Duration) -> ControlFlow<()>,
) -> io::Result<Vec<Option<Duration>>> {
    let mut rtts: Vec<Option<Duration>> = vec![None; targets.len()];
    for _ in 0..opts.rounds.max(1) {
        let pending: Vec<usize> = (0..targets.len()).filter(|&i| rtts[i].is_none()).collect();
        if pending.is_empty() {
            break;
        }
        let next = AtomicUsize::new(0);
        let stop = AtomicBool::new(false);
        let started = Instant::now();
        let (tx, rx) = mpsc::channel::<(usize, io::Result<Outcome>)>();
        let mut failed: Option<io::Error> = None;
        let mut failures = 0usize;
        std::thread::scope(|s| {
            for _ in 0..SWEEP_WORKERS.min(pending.len()) {
                let tx = tx.clone();
                let (next, stop, pending) = (&next, &stop, &pending);
                s.spawn(move || loop {
                    let k = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&i) = pending.get(k) else { break };
                    let due = started + opts.interval * u32::try_from(k).unwrap_or(u32::MAX);
                    std::thread::sleep(due.saturating_duration_since(Instant::now()));
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let r = echo(targets[i], None, opts.timeout, PAYLOAD, false);
                    if tx.send((i, r)).is_err() {
                        break;
                    }
                });
            }
            drop(tx);
            for (i, r) in rx {
                // After a Break the calls still running are drained, unseen.
                if stop.load(Ordering::Relaxed) {
                    continue;
                }
                match r {
                    Ok(Outcome::EchoReply { rtt, .. }) if rtts[i].is_none() => {
                        rtts[i] = Some(rtt);
                        if on_reply(i, rtt).is_break() {
                            stop.store(true, Ordering::Relaxed);
                        }
                    }
                    Ok(_) => {}
                    Err(e) => {
                        failures += 1;
                        failed = Some(e);
                    }
                }
            }
        });
        if stop.load(Ordering::Relaxed) {
            break;
        }
        // Most addresses could not be sent to at all: an error, not an
        // empty network.
        if let Some(e) = failed.filter(|_| failures * 2 > pending.len()) {
            return Err(e);
        }
    }
    Ok(rtts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses() {
        let from: IpAddr = "192.0.2.1".parse().unwrap();
        let rtt = Duration::from_millis(3);
        assert_eq!(
            outcome(0, from, rtt, false),
            Some(Outcome::EchoReply { from, rtt })
        );
        assert_eq!(
            outcome(11013, from, rtt, false),
            Some(Outcome::TimeExceeded { from, rtt })
        );
        assert_eq!(
            outcome(11005, from, rtt, false),
            Some(Outcome::Unreachable { from, code: 3, rtt })
        );
        assert_eq!(
            outcome(11005, from, rtt, true),
            Some(Outcome::Unreachable { from, code: 4, rtt })
        );
        assert_eq!(outcome(11010, from, rtt, false), Some(Outcome::Timeout));
        assert_eq!(outcome(11050, from, rtt, false), None);
    }

    #[test]
    fn no_reply_is_never_a_reply() {
        assert_eq!(silent(0), IP_REQ_TIMED_OUT);
        assert_eq!(silent(IP_REQ_TIMED_OUT), IP_REQ_TIMED_OUT);
        assert_eq!(silent(IP_PACKET_TOO_BIG), IP_PACKET_TOO_BIG);
        assert_eq!(
            local_error(IP_DEST_NET_UNREACHABLE).kind(),
            io::ErrorKind::NetworkUnreachable
        );
    }

    /// v0.58.0 read the call's error after closing its handle, which could
    /// reset it to success: a silent hop then "answered" for the target.
    /// Toward a documentation address nothing answers, at any TTL.
    #[test]
    fn a_silent_path_has_no_replies() {
        let far: IpAddr = "192.0.2.1".parse().unwrap();
        let flow = crate::PathFlow::open(far, crate::random_flow()).unwrap();
        let ttls: Vec<u8> = (1..=30).collect();
        let Ok(out) = flow.probe(&ttls, 1, Duration::from_millis(500)) else {
            eprintln!("skipping: no route toward 192.0.2.1 here");
            return;
        };
        assert!(
            out.iter().all(|o| !matches!(o, Outcome::EchoReply { .. })),
            "{out:?}"
        );
    }

    #[test]
    fn sizes_above_the_cached_path_mtu_are_not_sent() {
        // A router reported 1420 on a 1500 link: Windows knows it.
        assert_eq!(
            refusal(1500, Some(1420), Some(1500)),
            Some(PmtuOutcome::Known { mtu: 1420 })
        );
        // The device's own link.
        assert_eq!(
            refusal(1501, Some(1500), Some(1500)),
            Some(PmtuOutcome::LocalTooBig)
        );
        assert_eq!(refusal(1420, Some(1420), Some(1500)), None);
        // Nothing sent there yet: no cache entry.
        assert_eq!(refusal(9000, None, Some(1500)), None);
    }

    #[test]
    fn loopback_has_a_path_and_a_link_mtu() {
        let lo = IpAddr::V4(Ipv4Addr::LOCALHOST);
        echo(lo, None, Duration::from_secs(1), PAYLOAD, false).unwrap();
        assert!(
            link_mtu(lo).is_some_and(|m| m >= 1500),
            "{:?}",
            link_mtu(lo)
        );
        assert!(
            path_mtu(lo).is_some_and(|m| m >= 1500),
            "{:?}",
            path_mtu(lo)
        );
    }

    #[test]
    fn a_trace_round_over_loopback() {
        for lo in [
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V6(Ipv6Addr::LOCALHOST),
        ] {
            let flow = crate::PathFlow::open(lo, crate::random_flow()).unwrap();
            let out = flow.probe(&[1, 2, 3], 1, Duration::from_secs(1)).unwrap();
            assert_eq!(out.len(), 3);
            assert!(
                out.iter()
                    .all(|o| matches!(o, Outcome::EchoReply { from, .. } if *from == lo)),
                "{out:?}"
            );
            let hop = crate::probe_hop_flows(lo, 1, 1, &[7, 7, 8], Duration::from_secs(1)).unwrap();
            assert!(hop.is_final(), "{hop:?}");
        }
    }

    #[test]
    fn path_mtu_over_loopback() {
        let opts = crate::PmtuOptions {
            jumbo: false,
            ..crate::PmtuOptions::default()
        };
        for lo in [
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V6(Ipv6Addr::LOCALHOST),
        ] {
            let r = crate::path_mtu(lo, &opts).unwrap();
            assert_eq!(r.mtu, Some(1500), "{r:?}");
            assert!(r.exact && !r.black_hole && !r.local_limit, "{r:?}");
        }
    }

    #[test]
    fn sweep_over_loopback() {
        let targets: Vec<IpAddr> = (1..=20)
            .map(|i| IpAddr::V4(Ipv4Addr::new(127, 0, 0, i)))
            .collect();
        let mut seen = 0;
        let rtts = crate::sweep(&targets, &SweepOptions::default(), |_, _| {
            seen += 1;
            ControlFlow::Continue(())
        })
        .unwrap();
        assert!(rtts.iter().all(Option::is_some), "{rtts:?}");
        assert_eq!(seen, 20);
        // Break stops it: no reply is reported after it.
        let mut calls = 0;
        let rtts = crate::sweep(&targets, &SweepOptions::default(), |_, _| {
            calls += 1;
            ControlFlow::Break(())
        })
        .unwrap();
        assert_eq!(calls, 1);
        assert_eq!(rtts.iter().filter(|r| r.is_some()).count(), 1);
    }

    /// Off the loopback, toward a documentation address the default route
    /// takes (nothing answers): the cache holds the link's MTU once a probe
    /// went out, and Windows refuses one byte more with Don't Fragment.
    #[test]
    fn a_size_above_the_link_fails_locally() {
        let far: IpAddr = "192.0.2.1".parse().unwrap();
        let Some(link) = link_mtu(far).filter(|&m| m < 9000) else {
            eprintln!("skipping: no default route with a normal MTU here");
            return;
        };
        pmtu_probe(far, None, 100, Duration::from_millis(200)).unwrap();
        assert_eq!(path_mtu(far), Some(link));
        assert_eq!(
            pmtu_probe(far, None, link + 1, Duration::from_millis(200)).unwrap(),
            PmtuOutcome::LocalTooBig
        );
    }
}
