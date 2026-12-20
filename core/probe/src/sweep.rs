//! ICMP sweep: Echo Requests to many addresses from one socket (LAN scan).
//!
//! One unconnected ping socket sends to every address, paced, while a reader
//! thread collects the replies; a reply counts when both its sequence number
//! and its source match a probe. A second round goes only to the addresses
//! that stayed silent.
//!
//! The socket has no `IP_RECVERR` (Linux): the "host unreachable" errors the
//! kernel raises for every address nobody answers ARP for are then dropped
//! instead of queueing up in the socket's buffer next to the replies.
//!
//! Windows has no ping socket: one IP Helper API call per address, many at
//! a time ([`crate::windows`]).

use std::io;
use std::net::IpAddr;
use std::ops::ControlFlow;
use std::time::Duration;

#[cfg(not(windows))]
use self::sockets::*;

#[derive(Debug, Clone)]
pub struct SweepOptions {
    /// Rounds; each one re-sends only to the addresses still silent.
    pub rounds: u8,
    /// Gap between two sends.
    pub interval: Duration,
    /// How long to wait for replies after a round's last send.
    pub timeout: Duration,
}

impl Default for SweepOptions {
    fn default() -> Self {
        Self {
            rounds: 2,
            interval: Duration::from_millis(2),
            timeout: Duration::from_secs(1),
        }
    }
}

/// Ping every address of `targets` (all of one family). `on_reply` gets the
/// index and round-trip time of each first reply; `Break` stops the sweep.
/// Returns the round-trip time per target, `None` for the silent ones.
///
/// Fails with the send error when most addresses cannot be sent to at all —
/// e.g. iOS without the Local Network permission refuses them all, which
/// would otherwise look like an empty network.
pub fn sweep(
    targets: &[IpAddr],
    opts: &SweepOptions,
    mut on_reply: impl FnMut(usize, Duration) -> ControlFlow<()>,
) -> io::Result<Vec<Option<Duration>>> {
    let n = targets.len();
    let Some(first) = targets.first() else {
        return Ok(vec![None; n]);
    };
    let v6 = first.is_ipv6();
    if targets.iter().any(|t| t.is_ipv6() != v6) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a sweep takes addresses of one family",
        ));
    }
    let rounds = usize::from(opts.rounds.max(1));
    if n * rounds > usize::from(u16::MAX) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "too many addresses for one sweep",
        ));
    }

    #[cfg(windows)]
    return crate::windows::sweep(targets, opts, &mut on_reply);
    #[cfg(not(windows))]
    {
        let mut rtts: Vec<Option<Duration>> = vec![None; n];
        let sock = open_sweep_socket(v6)?;
        let reader = sock.try_clone()?;
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel::<(u16, IpAddr, Instant)>();
        let stop_reader = Arc::clone(&stop);
        let handle = thread::spawn(move || read_replies(&reader, v6, &stop_reader, &tx));
        let result = run(&sock, targets, opts, rounds, &rx, &mut rtts, &mut on_reply);
        stop.store(true, Ordering::Relaxed);
        let _ = handle.join();
        result.map(|()| rtts)
    }
}

/// One Echo Request to the link's all-nodes group (`ff02::1`) on the
/// interface `interface`, `opts.rounds` times `opts.interval` apart, then
/// `opts.timeout` for the answers: every IPv6 neighbour that answers ping,
/// with its fastest round trip, by address. Sent from `source` (one of the
/// interface's own addresses) when given: a neighbour answers from an
/// address of the same scope, so a global or unique-local source gets their
/// global or unique-local addresses, the default (link-local) source their
/// link-local ones. The device's own answer is left out.
///
/// An ordinary ICMPv6 ping socket, no root (Linux: `ping_group_range`,
/// as for [`sweep`]). iOS refuses multicast without Apple's multicast
/// entitlement ("No route to host"); Windows has no ping socket for it
/// (`Unsupported`).
pub fn all_nodes_v6(
    interface: &str,
    source: Option<std::net::Ipv6Addr>,
    opts: &SweepOptions,
) -> io::Result<Vec<(std::net::Ipv6Addr, Duration)>> {
    #[cfg(windows)]
    {
        let _ = (interface, source, opts);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "an all-nodes ping needs a ping socket, which Windows does not have",
        ))
    }
    #[cfg(not(windows))]
    all_nodes::run(interface, source, opts)
}

#[cfg(not(windows))]
mod all_nodes {
    use std::collections::BTreeMap;
    use std::ffi::CString;
    use std::net::{Ipv6Addr, SocketAddrV6};

    use super::*;

    const ALL_NODES: Ipv6Addr = Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 1);

    pub(super) fn run(
        interface: &str,
        source: Option<Ipv6Addr>,
        opts: &SweepOptions,
    ) -> io::Result<Vec<(Ipv6Addr, Duration)>> {
        let name = CString::new(interface)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "bad interface name"))?;
        // SAFETY: a valid NUL-terminated string.
        let index = unsafe { libc::if_nametoindex(name.as_ptr()) };
        if index == 0 {
            return Err(io::Error::last_os_error());
        }
        let socket = Socket::new(Domain::IPV6, Type::DGRAM, Some(Protocol::ICMPV6))?;
        let _ = socket.set_recv_buffer_size(256 * 1024);
        socket.set_read_timeout(Some(Duration::from_millis(20)))?;
        socket.set_multicast_if_v6(index)?;
        socket.set_multicast_hops_v6(1)?;
        // Our own Echo Request back to us would make us our own neighbour.
        let _ = socket.set_multicast_loop_v6(false);
        if let Some(src) = source {
            let scope = if src.is_unicast_link_local() {
                index
            } else {
                0
            };
            socket.bind(&SocketAddrV6::new(src, 0, 0, scope).into())?;
        }
        let sock: UdpSocket = socket.into();
        let to = SocketAddr::V6(SocketAddrV6::new(ALL_NODES, 0, 0, index));
        let rounds = opts.rounds.max(1);
        let base = crate::random_u16();
        let mut sent: Vec<Instant> = Vec::with_capacity(usize::from(rounds));
        let mut found: BTreeMap<Ipv6Addr, Duration> = BTreeMap::new();
        let mut buf = [0u8; 1500];
        let mut read_until = |until: Instant, sent: &[Instant], found: &mut BTreeMap<_, _>| {
            while Instant::now() < until {
                let (len, from) = match sock.recv_from(&mut buf) {
                    Ok(r) => r,
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::WouldBlock
                                | io::ErrorKind::TimedOut
                                | io::ErrorKind::Interrupted
                        ) || crate::is_pending_icmp_error(&e) =>
                    {
                        continue
                    }
                    Err(_) => return,
                };
                let at = Instant::now();
                let SocketAddr::V6(from) = from else { continue };
                let Some(icmp) = strip_ipv6_header(&buf[..len]) else {
                    continue;
                };
                if icmp.len() < 8 || icmp[0] != ICMP6_ECHO_REPLY {
                    continue;
                }
                let k = usize::from(u16::from_be_bytes([icmp[6], icmp[7]]).wrapping_sub(base));
                let Some(t) = sent.get(k) else { continue };
                let rtt = at.saturating_duration_since(*t);
                found
                    .entry(*from.ip())
                    .and_modify(|d: &mut Duration| *d = (*d).min(rtt))
                    .or_insert(rtt);
            }
        };
        for round in 0..rounds {
            let packet = build_echo_request_v6(echo_id(), base.wrapping_add(u16::from(round)));
            let mut retries = 0;
            loop {
                match sock.send_to(&packet, to) {
                    Ok(_) => break,
                    Err(e) if crate::is_pending_icmp_error(&e) && retries < 4 => retries += 1,
                    Err(e) => return Err(e),
                }
            }
            sent.push(Instant::now());
            if round + 1 < rounds {
                read_until(Instant::now() + opts.interval, &sent, &mut found);
            }
        }
        read_until(Instant::now() + opts.timeout, &sent, &mut found);
        if let Some(src) = source {
            found.remove(&src);
        }
        Ok(found.into_iter().collect())
    }
}

/// The ping socket's imports, for everything below `sweep`.
#[cfg(not(windows))]
mod sockets {
    pub(super) use std::net::{SocketAddr, UdpSocket};
    pub(super) use std::sync::atomic::{AtomicBool, Ordering};
    pub(super) use std::sync::{mpsc, Arc};
    pub(super) use std::thread;
    pub(super) use std::time::Instant;

    pub(super) use socket2::{Domain, Protocol, Socket, Type};

    pub(super) use crate::{
        build_echo_request, build_echo_request_v6, echo_id, strip_ipv4_header, strip_ipv6_header,
        ICMP6_ECHO_REPLY, ICMP_ECHO_REPLY,
    };
}

/// Send and match; returns early when `on_reply` breaks.
#[cfg(not(windows))]
fn run(
    sock: &UdpSocket,
    targets: &[IpAddr],
    opts: &SweepOptions,
    rounds: usize,
    rx: &mpsc::Receiver<(u16, IpAddr, Instant)>,
    rtts: &mut [Option<Duration>],
    on_reply: &mut impl FnMut(usize, Duration) -> ControlFlow<()>,
) -> io::Result<()> {
    let n = targets.len();
    let v6 = targets[0].is_ipv6();
    let base = crate::random_u16();
    let mut sent: Vec<Option<Instant>> = vec![None; n * rounds];
    let (mut ok, mut failed) = (0usize, 0usize);
    let mut last_error = None;

    // Match one reply; `true` when the caller asked to stop.
    let mut take = |(seq, from, at): (u16, IpAddr, Instant),
                    sent: &[Option<Instant>],
                    rtts: &mut [Option<Duration>]|
     -> bool {
        let k = usize::from(seq.wrapping_sub(base));
        let (Some(Some(t)), Some(i)) = (sent.get(k), k.checked_rem(n)) else {
            return false;
        };
        if from != targets[i] || rtts[i].is_some() {
            return false;
        }
        let rtt = at.saturating_duration_since(*t);
        rtts[i] = Some(rtt);
        on_reply(i, rtt).is_break()
    };

    for round in 0..rounds {
        let pending: Vec<usize> = (0..n).filter(|&i| rtts[i].is_none()).collect();
        if pending.is_empty() {
            break;
        }
        let mut due = Instant::now();
        for &i in &pending {
            // Pace the sends, matching replies while waiting.
            loop {
                let now = Instant::now();
                if now >= due {
                    break;
                }
                if let Ok(r) = rx.recv_timeout(due - now) {
                    if take(r, &sent, rtts) {
                        return Ok(());
                    }
                }
            }
            if rtts[i].is_some() {
                continue;
            }
            let k = round * n + i;
            let seq = base.wrapping_add(k as u16);
            let packet = if v6 {
                build_echo_request_v6(echo_id(), seq)
            } else {
                build_echo_request(echo_id(), seq)
            };
            // One address that cannot be sent to (no route) is just silent.
            match send(sock, &packet, SocketAddr::new(targets[i], 0)) {
                Ok(()) => {
                    sent[k] = Some(Instant::now());
                    ok += 1;
                }
                Err(e) => {
                    failed += 1;
                    last_error = Some(e);
                }
            }
            due += opts.interval;
        }
        if round == 0 && failed > ok {
            if let Some(e) = last_error.take() {
                return Err(e);
            }
        }
        let deadline = Instant::now() + opts.timeout;
        while rtts.iter().any(Option::is_none) {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            if let Ok(r) = rx.recv_timeout(deadline - now) {
                if take(r, &sent, rtts) {
                    return Ok(());
                }
            }
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn send(sock: &UdpSocket, packet: &[u8], to: SocketAddr) -> io::Result<()> {
    let mut retries = 0;
    loop {
        match sock.send_to(packet, to) {
            Ok(_) => return Ok(()),
            Err(e) if crate::is_pending_icmp_error(&e) && retries < 4 => retries += 1,
            Err(e) => return Err(e),
        }
    }
}

#[cfg(not(windows))]
fn read_replies(
    sock: &UdpSocket,
    v6: bool,
    stop: &AtomicBool,
    tx: &mpsc::Sender<(u16, IpAddr, Instant)>,
) {
    let mut buf = [0u8; 1500];
    while !stop.load(Ordering::Relaxed) {
        match sock.recv_from(&mut buf) {
            Ok((len, from)) => {
                let at = Instant::now();
                let icmp = if v6 {
                    strip_ipv6_header(&buf[..len])
                } else {
                    strip_ipv4_header(&buf[..len])
                };
                let reply = if v6 {
                    ICMP6_ECHO_REPLY
                } else {
                    ICMP_ECHO_REPLY
                };
                if let Some(i) = icmp.filter(|i| i.len() >= 8 && i[0] == reply) {
                    let seq = u16::from_be_bytes([i[6], i[7]]);
                    if tx.send((seq, from.ip(), at)).is_err() {
                        return;
                    }
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) => {}
            // Linux may still report an ICMP error here; keep reading.
            Err(e) if crate::is_pending_icmp_error(&e) => {}
            Err(_) => return,
        }
    }
}

/// A ping socket without `IP_RECVERR`, blocking with a short read timeout
/// (so the reader notices `stop`) and a large receive buffer (Darwin's raw
/// default is a few KiB, too small for a burst of replies).
#[cfg(not(windows))]
fn open_sweep_socket(v6: bool) -> io::Result<UdpSocket> {
    let socket = if v6 {
        Socket::new(Domain::IPV6, Type::DGRAM, Some(Protocol::ICMPV6))?
    } else {
        Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::ICMPV4))?
    };
    let _ = socket.set_recv_buffer_size(256 * 1024);
    socket.set_read_timeout(Some(Duration::from_millis(20)))?;
    Ok(socket.into())
}
