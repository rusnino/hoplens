//! TCP connect scan: a plain `connect()` per port, so no raw sockets.
//!
//! An accepted connection means open, a reset (connection refused) closed,
//! silence filtered. Concurrency and the rate of new connections are capped,
//! which keeps a scan gentle on the target and within an app's file
//! descriptors.

use std::future::Future;
use std::io;
use std::net::{IpAddr, SocketAddr};
use std::ops::ControlFlow;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::io::AsyncReadExt;
use tokio::net::TcpStream;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

#[derive(Debug, Clone)]
pub struct ScanOptions {
    /// How long a connection attempt may take before the port counts as
    /// filtered.
    pub timeout: Duration,
    /// Connection attempts in flight at once.
    pub concurrency: usize,
    /// Least time between two new attempts (rate limit).
    pub interval: Duration,
    /// Read what an open port says first (SSH, FTP, SMTP…), for this long.
    pub banner: Option<Duration>,
}

impl ScanOptions {
    /// Defaults for a target: shorter timeouts on the local network.
    pub fn for_target(ip: IpAddr) -> Self {
        let local = matches!(
            hoplens_netinfo::Scope::of(ip),
            hoplens_netinfo::Scope::Private
                | hoplens_netinfo::Scope::LinkLocal
                | hoplens_netinfo::Scope::Loopback
        );
        Self {
            timeout: Duration::from_millis(if local { 500 } else { 1000 }),
            concurrency: 64,
            // At most 250 new connections a second.
            interval: Duration::from_millis(4),
            banner: Some(Duration::from_millis(600)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortState {
    /// The connection was accepted.
    Open {
        rtt: Duration,
        /// First line the service sent, printable part only.
        banner: Option<String>,
    },
    /// The host answered with a reset: it is up, nothing listens.
    Closed { rtt: Duration },
    /// No answer in time: a firewall drops the probes, or the host is down.
    Filtered,
    /// No route, the host is down (ARP failed), or the attempt was refused
    /// locally (permissions).
    Unreachable,
}

impl PortState {
    /// The host answered, so it is up.
    pub fn alive(&self) -> bool {
        matches!(self, PortState::Open { .. } | PortState::Closed { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortResult {
    pub port: u16,
    pub state: PortState,
}

/// Scan `ports` of `ip`; `on_result` sees every port as it finishes (in
/// completion order) and may stop the scan with `Break`. Returns the results
/// so far, in port order.
pub fn scan_ports(
    ip: IpAddr,
    ports: &[u16],
    opts: &ScanOptions,
    on_result: impl FnMut(&PortResult) -> ControlFlow<()>,
) -> io::Result<Vec<PortResult>> {
    crate::raise_fd_limit();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let targets: Vec<(IpAddr, u16)> = ports.iter().map(|&p| (ip, p)).collect();
    let mut on_result = on_result;
    let mut results = rt.block_on(scan_all_with(&targets, opts, |_, r| on_result(r)));
    results.sort_by_key(|(_, r)| r.port);
    Ok(results.into_iter().map(|(_, r)| r).collect())
}

/// Scan (address, port) pairs within the limits of `opts`, for one host and
/// for the LAN scan's many hosts alike.
pub(crate) async fn scan_all_with(
    targets: &[(IpAddr, u16)],
    opts: &ScanOptions,
    mut on_result: impl FnMut(IpAddr, &PortResult) -> ControlFlow<()>,
) -> Vec<(IpAddr, PortResult)> {
    let limit = Arc::new(Semaphore::new(opts.concurrency.max(1)));
    let mut running: JoinSet<(IpAddr, PortResult)> = JoinSet::new();
    let mut out = Vec::with_capacity(targets.len());
    let mut due = tokio::time::Instant::now();

    // Hand one finished attempt to the caller; `true` = stop.
    let mut finish = |done: (IpAddr, PortResult), out: &mut Vec<(IpAddr, PortResult)>| {
        let stop = on_result(done.0, &done.1).is_break();
        out.push(done);
        stop
    };

    for &(ip, port) in targets {
        tokio::time::sleep_until(due).await;
        due += opts.interval;
        // Wait for a free slot, reporting attempts as they finish.
        let permit = loop {
            if let Ok(p) = Arc::clone(&limit).try_acquire_owned() {
                break p;
            }
            if let Some(Ok(done)) = running.join_next().await {
                if finish(done, &mut out) {
                    running.abort_all();
                    return out;
                }
            }
        };
        let opts = opts.clone();
        running.spawn(async move {
            let state = probe(SocketAddr::new(ip, port), &opts).await;
            drop(permit);
            (ip, PortResult { port, state })
        });
        while let Some(joined) = running.try_join_next() {
            if let Ok(done) = joined {
                if finish(done, &mut out) {
                    running.abort_all();
                    return out;
                }
            }
        }
    }
    while let Some(joined) = running.join_next().await {
        if let Ok(done) = joined {
            if finish(done, &mut out) {
                running.abort_all();
                return out;
            }
        }
    }
    out
}

async fn probe(addr: SocketAddr, opts: &ScanOptions) -> PortState {
    let started = Instant::now();
    match timeout(opts.timeout, connect(addr)).await {
        None => PortState::Filtered,
        Some(Ok(mut stream)) => {
            let rtt = started.elapsed();
            let banner = match opts.banner {
                Some(wait) => read_banner(&mut stream, wait).await,
                None => None,
            };
            PortState::Open { rtt, banner }
        }
        Some(Err(e)) => classify(&e, started.elapsed()),
    }
}

#[cfg(not(windows))]
async fn connect(addr: SocketAddr) -> io::Result<TcpStream> {
    TcpStream::connect(addr).await
}

/// Windows answers a reset to its SYN by sending the SYN again, twice, so a
/// closed port takes about two seconds to refuse — longer than the scan
/// waits, and it would show as filtered. Without SYN retransmissions the
/// reset ends the attempt at once (Windows 10 1709 and later; libuv does the
/// same for loopback). Within the scan's timeout a lost SYN would not have
/// been sent again anyway.
#[cfg(windows)]
async fn connect(addr: SocketAddr) -> io::Result<TcpStream> {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{
        WSAIoctl, SIO_TCP_INITIAL_RTO, TCP_INITIAL_RTO_NO_SYN_RETRANSMISSIONS,
        TCP_INITIAL_RTO_PARAMETERS,
    };
    let socket = if addr.is_ipv4() {
        tokio::net::TcpSocket::new_v4()?
    } else {
        tokio::net::TcpSocket::new_v6()?
    };
    let params = TCP_INITIAL_RTO_PARAMETERS {
        Rtt: TCP_INITIAL_RTO_NO_SYN_RETRANSMISSIONS,
        MaxSynRetransmissions: TCP_INITIAL_RTO_NO_SYN_RETRANSMISSIONS as u8,
    };
    let mut returned = 0u32;
    // SAFETY: a valid socket; the input buffer is `params` with its size, no
    // output, no overlapped I/O. Failure (older Windows) only keeps the
    // retries.
    unsafe {
        WSAIoctl(
            socket.as_raw_socket() as usize,
            SIO_TCP_INITIAL_RTO,
            std::ptr::from_ref(&params).cast(),
            std::mem::size_of_val(&params) as u32,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
            None,
        );
    }
    socket.connect(addr).await
}

async fn timeout<T>(d: Duration, f: impl Future<Output = T>) -> Option<T> {
    tokio::time::timeout(d, f).await.ok()
}

fn classify(e: &io::Error, rtt: Duration) -> PortState {
    match e.kind() {
        io::ErrorKind::ConnectionRefused | io::ErrorKind::ConnectionReset => {
            PortState::Closed { rtt }
        }
        io::ErrorKind::TimedOut => PortState::Filtered,
        _ => PortState::Unreachable,
    }
}

async fn read_banner(stream: &mut TcpStream, wait: Duration) -> Option<String> {
    let mut buf = [0u8; 256];
    match timeout(wait, stream.read(&mut buf)).await {
        Some(Ok(n)) if n > 0 => clean_banner(&buf[..n]),
        _ => None,
    }
}

/// The first readable run of what a service sent (at least 3 characters,
/// ended by a control character such as the line break; binary around it is
/// skipped), at most 120 characters.
pub fn clean_banner(bytes: &[u8]) -> Option<String> {
    let printable = |b: &u8| *b == b' ' || *b == b'\t' || b.is_ascii_graphic();
    bytes
        .split(|b| !printable(b))
        .map(|run| run.iter().map(|&b| char::from(b)).collect::<String>())
        .map(|run| run.trim().to_owned())
        .find(|run| run.len() >= 3)
        .map(|run| run.chars().take(120).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::{Ipv4Addr, TcpListener};

    #[test]
    fn banners_keep_the_readable_first_line() {
        assert_eq!(
            clean_banner(b"SSH-2.0-OpenSSH_9.6p1 Debian-3\r\n").as_deref(),
            Some("SSH-2.0-OpenSSH_9.6p1 Debian-3")
        );
        assert_eq!(
            clean_banner(b"220 mail.example.com ESMTP Postfix\r\n250").as_deref(),
            Some("220 mail.example.com ESMTP Postfix")
        );
        // MySQL greeting: binary header, then the version string.
        assert_eq!(
            clean_banner(b"\x4a\x00\x00\x00\x0a8.0.36\x00\x08\x00").as_deref(),
            Some("8.0.36")
        );
        // Telnet option negotiation only.
        assert_eq!(clean_banner(b"\xff\xfd\x18\xff\xfd\x20\xff\xfd\x23"), None);
        assert_eq!(clean_banner(b""), None);
    }

    #[test]
    fn loopback_scan_finds_open_and_closed_ports() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let open = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut s in listener.incoming().flatten() {
                let _ = s.write_all(b"SSH-2.0-HopLensTest\r\n");
            }
        });
        // A port that was free a moment ago is very likely still closed.
        let closed = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let mut seen = 0;
        let results = scan_ports(ip, &[closed, open], &ScanOptions::for_target(ip), |_| {
            seen += 1;
            ControlFlow::Continue(())
        })
        .unwrap();
        assert_eq!(seen, 2);
        let by_port = |p| results.iter().find(|r| r.port == p).unwrap().state.clone();
        match by_port(open) {
            PortState::Open { banner, .. } => {
                assert_eq!(banner.as_deref(), Some("SSH-2.0-HopLensTest"));
            }
            s => panic!("open port: {s:?}"),
        }
        assert!(matches!(by_port(closed), PortState::Closed { .. }));
    }

    #[test]
    fn a_scan_can_be_stopped() {
        let ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let ports: Vec<u16> = (40100..40400).collect();
        let mut seen = 0;
        let results = scan_ports(ip, &ports, &ScanOptions::for_target(ip), |_| {
            seen += 1;
            if seen == 10 {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        })
        .unwrap();
        assert_eq!(results.len(), 10);
    }
}
