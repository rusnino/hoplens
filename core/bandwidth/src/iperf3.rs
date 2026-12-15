//! A client for the iperf3 protocol (ESnet iperf 3.x), so the app can test
//! against the many public iperf3 servers. Written from the protocol as
//! iperf3 speaks it on the wire; no iperf3 code is used.
//!
//! One test: a control connection that starts with a 37-byte cookie and
//! then carries one-byte states and length-prefixed JSON; data connections
//! that each start with the same cookie; a timer on the client; and an
//! exchange of per-stream results at the end. A public server runs one test
//! at a time and answers a second client with ACCESS_DENIED, so the client
//! moves on to the other ports of the server's range.

use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Context};
use serde_json::{json, Value};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};
use tokio::sync::watch;
use tokio::task::JoinSet;

use crate::tcpinfo::{self, TcpInfo};
use crate::{Direction, Progress, Protocol, Summary};

// Control states, one signed byte each.
const TEST_START: i8 = 1;
const TEST_RUNNING: i8 = 2;
const TEST_END: i8 = 4;
const PARAM_EXCHANGE: i8 = 9;
const CREATE_STREAMS: i8 = 10;
const SERVER_TERMINATE: i8 = 11;
const EXCHANGE_RESULTS: i8 = 13;
const DISPLAY_RESULTS: i8 = 14;
const IPERF_DONE: i8 = 16;
const ACCESS_DENIED: i8 = -1;
const SERVER_ERROR: i8 = -2;

/// 36 characters and a NUL.
const COOKIE_LEN: usize = 37;
/// iperf3's default TCP block.
const TCP_BLOCK: usize = 128 * 1024;
/// UDP payload: small enough for every tunnel and the IPv6 minimum MTU
/// (1200 + 48 header bytes < 1280), so no datagram is fragmented.
const UDP_BLOCK: usize = 1200;
/// iperf3's UDP rate when none is set, per stream.
const UDP_DEFAULT_BPS: u64 = 1_000_000;
/// The first datagram of a UDP stream and the server's answer. iperf3
/// writes them as native integers (little-endian on today's servers);
/// servers before 3.10 answer with the legacy reply.
const UDP_CONNECT_MSG: u32 = 0x3637_3839;
const UDP_CONNECT_REPLY: u32 = 0x3938_3736;
const LEGACY_UDP_CONNECT_REPLY: u32 = 987_654_321;
/// How long the server may take to move from one state to the next.
const STATE_TIMEOUT: Duration = Duration::from_secs(10);
/// At most this many ports of a range are tried.
const MAX_PORT_TRIES: usize = 12;

#[derive(Debug, Clone)]
pub(crate) struct Options {
    pub host: String,
    /// Ports to try in order; a busy one moves on to the next.
    pub ports: Vec<u16>,
    pub protocol: Protocol,
    pub direction: Direction,
    pub streams: u8,
    pub duration: Duration,
    pub bitrate_bps: Option<u64>,
    pub connect_timeout: Duration,
}

/// One data connection and what it moved.
struct Stream {
    id: u64,
    /// The client sends on it (otherwise the server does).
    sends: bool,
    bytes: Arc<AtomicU64>,
    udp: Arc<Mutex<UdpCount>>,
}

/// UDP bookkeeping: datagrams sent, or what arrived (iperf3's way: lost =
/// gaps in the sequence, jitter as in RFC 3550).
#[derive(Debug, Default, Clone)]
struct UdpCount {
    /// Sent, or the highest sequence number received.
    packets: u64,
    lost: u64,
    /// Seconds.
    jitter: f64,
    last_transit: Option<f64>,
}

impl UdpCount {
    fn arrived(&mut self, seq: u64, transit: f64) {
        if seq > self.packets {
            self.lost += seq - 1 - self.packets;
            self.packets = seq;
        } else {
            // Late: it was counted as lost.
            self.lost = self.lost.saturating_sub(1);
        }
        if let Some(prev) = self.last_transit {
            self.jitter += ((transit - prev).abs() - self.jitter) / 16.0;
        }
        self.last_transit = Some(transit);
    }

    /// Datagrams that made it.
    fn received(&self) -> u64 {
        self.packets.saturating_sub(self.lost)
    }
}

enum Socket {
    Tcp(TcpStream),
    Udp(UdpSocket),
}

/// Run one test. `stop` ends it early (with the results so far).
pub(crate) async fn run(
    opts: &Options,
    mut stop: watch::Receiver<bool>,
    mut on_progress: impl FnMut(Progress),
) -> anyhow::Result<Summary> {
    let udp = match opts.protocol {
        Protocol::Tcp => false,
        Protocol::Udp => true,
        _ => bail!("iperf3 servers test over TCP or UDP, not QUIC"),
    };
    if opts.streams == 0 {
        bail!("at least one stream is needed");
    }
    let cookie = make_cookie();
    let (ctrl, addr, rtt) = connect_control(opts, &cookie).await?;
    let (mut rd, mut wr) = ctrl.into_split();

    write_json(&mut wr, &params(opts)).await?;
    expect_state(&mut rd, CREATE_STREAMS, "set up the test").await?;

    // Bidirectional: the client's sending streams first, then the
    // receiving ones, as iperf3 creates them.
    let n = usize::from(opts.streams);
    let sends: Vec<bool> = match opts.direction {
        Direction::Upload => vec![true; n],
        Direction::Download => vec![false; n],
        Direction::Bidir => [vec![true; n], vec![false; n]].concat(),
    };
    let mut sockets = Vec::with_capacity(sends.len());
    let mut streams = Vec::with_capacity(sends.len());
    // The phone's own TCP view of each data connection (Linux / Android):
    // a duplicate of the socket, so it stays readable while a task owns the
    // stream.
    let mut tcp: Vec<(bool, std::os::fd::OwnedFd)> = Vec::new();
    for (i, &s) in sends.iter().enumerate() {
        let sock = if udp {
            Socket::Udp(udp_connect(addr).await?)
        } else {
            let mut sock = tokio::time::timeout(opts.connect_timeout, TcpStream::connect(addr))
                .await
                .map_err(|_| anyhow!("the data connection to {addr} timed out"))?
                .with_context(|| format!("cannot open a data connection to {addr}"))?;
            sock.write_all(&cookie).await?;
            if let Ok(fd) = std::os::fd::AsFd::as_fd(&sock).try_clone_to_owned() {
                tcp.push((s, fd));
            }
            Socket::Tcp(sock)
        };
        sockets.push(sock);
        streams.push(Stream {
            id: stream_id(i),
            sends: s,
            bytes: Arc::new(AtomicU64::new(0)),
            udp: Arc::new(Mutex::new(UdpCount::default())),
        });
    }

    // TEST_START, then TEST_RUNNING: data may flow.
    loop {
        match read_state(&mut rd).await? {
            TEST_START => continue,
            TEST_RUNNING => break,
            s => return Err(unexpected(s, "start the test", &mut rd).await),
        }
    }

    let (end_tx, end_rx) = watch::channel(false);
    let mut tasks = JoinSet::new();
    let payload: Arc<Vec<u8>> = Arc::new(random_bytes(TCP_BLOCK));
    let rate = udp_rate(opts);
    for (sock, s) in sockets.into_iter().zip(&streams) {
        let bytes = Arc::clone(&s.bytes);
        let count = Arc::clone(&s.udp);
        let mut end = end_rx.clone();
        match (sock, s.sends) {
            (Socket::Tcp(sock), true) => {
                let payload = Arc::clone(&payload);
                tasks.spawn(async move { send_loop(sock, &payload, &bytes, &mut end).await });
            }
            (Socket::Tcp(sock), false) => {
                tasks.spawn(async move { recv_loop(sock, &bytes, &mut end).await });
            }
            (Socket::Udp(sock), true) => {
                tasks.spawn(
                    async move { udp_send_loop(sock, rate, &bytes, &count, &mut end).await },
                );
            }
            (Socket::Udp(sock), false) => {
                tasks.spawn(async move { udp_recv_loop(sock, &bytes, &count, &mut end).await });
            }
        }
    }

    // The test runs on the client's clock.
    let started = Instant::now();
    let deadline = tokio::time::Instant::now() + opts.duration;
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.tick().await;
    let mut last = (0u64, 0u64);
    let mut last_at = Instant::now();
    let mut ours = OurTcp::default();
    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => break,
            _ = stop.changed() => break,
            state = rd.read_i8() => {
                let _ = end_tx.send(true);
                return Err(match state {
                    Ok(s) => unexpected(s, "run the test", &mut rd).await,
                    Err(e) => anyhow!(e).context("the server closed the test"),
                });
            }
            _ = tick.tick() => {
                let now = (total(&streams, true), total(&streams, false));
                let secs = last_at.elapsed().as_secs_f64().max(0.001);
                let up = mbps(now.0 - last.0, secs);
                let down = mbps(now.1 - last.1, secs);
                let bidir = opts.direction == Direction::Bidir;
                ours.sample(&tcp);
                on_progress(Progress {
                    elapsed: started.elapsed(),
                    mbps: up + down,
                    send_mbps: bidir.then_some(up),
                    recv_mbps: bidir.then_some(down),
                    total_bytes: now.0 + now.1,
                    rtt_ms: Some(ms(ours.last_rtt.unwrap_or(rtt))),
                    retransmits: ours.retrans,
                });
                last = now;
                last_at = Instant::now();
            }
        }
    }
    let elapsed = started.elapsed();

    // Senders stop; receivers keep draining until the server is done.
    let _ = end_tx.send(true);
    ours.sample(&tcp);
    write_state(&mut wr, TEST_END).await?;
    let server = exchange_results(&mut rd, &mut wr, &streams, elapsed, &ours).await;
    tasks.abort_all();
    while tasks.join_next().await.is_some() {}

    Ok(summarise(
        opts.direction,
        udp,
        &streams,
        server.ok().as_ref(),
        elapsed,
        ours.mean_rtt().unwrap_or(rtt),
        ours.retrans,
    ))
}

/// What the phone's TCP stack saw over the test (`TCP_INFO`; nothing where
/// it cannot be read).
#[derive(Debug, Default)]
struct OurTcp {
    /// Smoothed RTT, one sample per second (mean over the connections).
    rtts: Vec<Duration>,
    last_rtt: Option<Duration>,
    /// Segments the phone retransmitted on its sending connections, per
    /// connection in their order, and in total.
    per_stream: Vec<u64>,
    retrans: Option<u64>,
}

impl OurTcp {
    fn sample(&mut self, tcp: &[(bool, std::os::fd::OwnedFd)]) {
        use std::os::fd::AsFd;
        let infos: Vec<(bool, TcpInfo)> = tcp
            .iter()
            .filter_map(|(sends, fd)| tcpinfo::read(fd.as_fd()).map(|i| (*sends, i)))
            .collect();
        let rtts: Vec<Duration> = infos
            .iter()
            .map(|(_, i)| i.rtt)
            .filter(|r| !r.is_zero())
            .collect();
        if !rtts.is_empty() {
            let mean = rtts.iter().sum::<Duration>() / rtts.len() as u32;
            self.rtts.push(mean);
            self.last_rtt = Some(mean);
        }
        let sending: Vec<u64> = infos
            .iter()
            .filter(|(sends, _)| *sends)
            .map(|(_, i)| u64::from(i.total_retrans))
            .collect();
        if !sending.is_empty() {
            self.retrans = Some(sending.iter().sum());
            self.per_stream = sending;
        }
    }

    fn mean_rtt(&self) -> Option<Duration> {
        (!self.rtts.is_empty()).then(|| self.rtts.iter().sum::<Duration>() / self.rtts.len() as u32)
    }
}

/// After TEST_END: our results for theirs, then DISPLAY_RESULTS and done.
async fn exchange_results<R, W>(
    rd: &mut R,
    wr: &mut W,
    streams: &[Stream],
    elapsed: Duration,
    tcp: &OurTcp,
) -> anyhow::Result<Value>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    expect_state(rd, EXCHANGE_RESULTS, "end the test").await?;
    let sends = streams.iter().any(|s| s.sends);
    // Our sending streams' retransmits, in order, when TCP_INFO gave them.
    let mut retrans = tcp.per_stream.iter();
    let ours = json!({
        "cpu_util_total": 0.0,
        "cpu_util_user": 0.0,
        "cpu_util_system": 0.0,
        // 1: counted (TCP_INFO), 0: a sender that cannot count, -1: not a
        // sender at all.
        "sender_has_retransmits": match (sends, tcp.retrans) {
            (false, _) => -1,
            (true, Some(_)) => 1,
            (true, None) => 0,
        },
        "streams": streams.iter().map(|s| {
            let u = s.udp.lock().map(|u| u.clone()).unwrap_or_default();
            let r = if s.sends { retrans.next().copied().unwrap_or(0) } else { 0 };
            json!({
                "id": s.id,
                "bytes": s.bytes.load(Ordering::Relaxed),
                "retransmits": r,
                "jitter": u.jitter,
                "errors": u.lost,
                "omitted_errors": 0,
                "packets": u.packets,
                "omitted_packets": 0,
                "start_time": 0.0,
                "end_time": elapsed.as_secs_f64(),
            })
        }).collect::<Vec<_>>(),
    });
    write_json(wr, &ours).await?;
    let theirs = tokio::time::timeout(STATE_TIMEOUT, read_json(rd))
        .await
        .map_err(|_| anyhow!("the server sent no results"))??;
    expect_state(rd, DISPLAY_RESULTS, "show the results").await?;
    write_state(wr, IPERF_DONE).await?;
    Ok(theirs)
}

/// One stream as the server reported it.
struct Theirs {
    bytes: u64,
    retransmits: Option<u64>,
    /// UDP: sent, or the highest sequence received; gaps; seconds.
    packets: u64,
    errors: u64,
    jitter: f64,
}

fn summarise(
    direction: Direction,
    udp: bool,
    streams: &[Stream],
    server: Option<&Value>,
    elapsed: Duration,
    rtt: Duration,
    our_retrans: Option<u64>,
) -> Summary {
    let mut theirs: HashMap<u64, Theirs> = HashMap::new();
    let mut server_retransmits = false;
    if let Some(v) = server {
        server_retransmits = v["sender_has_retransmits"].as_i64() == Some(1);
        for s in v["streams"].as_array().into_iter().flatten() {
            if let (Some(id), Some(bytes)) = (s["id"].as_u64(), s["bytes"].as_u64()) {
                theirs.insert(
                    id,
                    Theirs {
                        bytes,
                        retransmits: s["retransmits"].as_u64(),
                        packets: s["packets"].as_u64().unwrap_or(0),
                        errors: s["errors"].as_u64().unwrap_or(0),
                        jitter: s["jitter"].as_f64().unwrap_or(0.0),
                    },
                );
            }
        }
    }
    let (loss, jitter) = if udp {
        udp_quality(streams, &theirs)
    } else {
        (None, None)
    };
    // What arrived: the server's count for our sending streams (ours if it
    // sent none), our own count for the streams the server sent on.
    let mut sent = 0u64;
    let mut received = 0u64;
    let mut retransmits = 0u64;
    for s in streams {
        let ours = s.bytes.load(Ordering::Relaxed);
        if s.sends {
            sent += theirs.get(&s.id).map_or(ours, |t| t.bytes);
        } else {
            received += ours;
            if let Some(r) = theirs.get(&s.id).and_then(|t| t.retransmits) {
                retransmits += r;
            }
        }
    }
    let secs = elapsed.as_secs_f64().max(0.001);
    let (send_mbps, recv_mbps) = match direction {
        Direction::Bidir => (Some(mbps(sent, secs)), Some(mbps(received, secs))),
        _ => (None, None),
    };
    let receives = streams.iter().any(|s| !s.sends);
    let sends = streams.iter().any(|s| s.sends);
    // Retransmits of whoever sent: the server for the streams toward the
    // phone (if it counts them), the phone's own TCP for the others.
    let theirs_count = (receives && server_retransmits).then_some(retransmits);
    let ours_count = our_retrans.filter(|_| sends);
    let retransmits = match (theirs_count, ours_count) {
        (None, None) => None,
        (a, b) => Some(a.unwrap_or(0) + b.unwrap_or(0)),
    };
    Summary {
        duration: elapsed,
        bytes: sent + received,
        mbps: mbps(sent + received, secs),
        send_mbps,
        recv_mbps,
        retransmits: retransmits.filter(|_| !udp),
        rtt_ms: Some(ms(rtt)),
        udp_loss_pct: loss,
        udp_jitter_ms: jitter,
    }
}

/// Loss and jitter of the direction toward the phone when there is one
/// (that is what the phone sees), else of the upload as the server saw it.
/// Loss compares what was sent with what arrived, so datagrams lost at the
/// very end count too.
fn udp_quality(streams: &[Stream], theirs: &HashMap<u64, Theirs>) -> (Option<f64>, Option<f64>) {
    let receives = streams.iter().any(|s| !s.sends);
    let (mut sent, mut arrived, mut jitter, mut n) = (0u64, 0u64, 0.0, 0u32);
    for s in streams.iter().filter(|s| s.sends != receives) {
        let ours = s.udp.lock().map(|u| u.clone()).unwrap_or_default();
        let t = theirs.get(&s.id);
        if receives {
            // The server sent; we counted what came.
            sent += t.map_or(ours.packets, |t| t.packets.max(ours.packets));
            arrived += ours.received();
            jitter += ours.jitter;
        } else {
            let Some(t) = t else { continue };
            sent += ours.packets;
            arrived += t.packets.saturating_sub(t.errors);
            jitter += t.jitter;
        }
        n += 1;
    }
    if n == 0 || sent == 0 {
        return (None, None);
    }
    let lost = sent.saturating_sub(arrived);
    (
        Some(lost as f64 * 100.0 / sent as f64),
        Some(jitter / f64::from(n) * 1000.0),
    )
}

/// Per-stream UDP rate: the test's rate split over its streams.
fn udp_rate(opts: &Options) -> u64 {
    let total = opts
        .bitrate_bps
        .unwrap_or(UDP_DEFAULT_BPS * u64::from(opts.streams));
    (total / u64::from(opts.streams.max(1))).max(8 * UDP_BLOCK as u64)
}

/// Open a UDP stream: a connected socket that has said hello and heard
/// the server's answer (the server learns our address from it).
async fn udp_connect(addr: SocketAddr) -> anyhow::Result<UdpSocket> {
    let any: SocketAddr = if addr.is_ipv6() {
        (Ipv6Addr::UNSPECIFIED, 0).into()
    } else {
        (Ipv4Addr::UNSPECIFIED, 0).into()
    };
    let sock = UdpSocket::bind(any).await?;
    sock.connect(addr).await?;
    let hello = UDP_CONNECT_MSG.to_le_bytes();
    let mut buf = [0u8; 64];
    for _ in 0..3 {
        sock.send(&hello).await?;
        match tokio::time::timeout(Duration::from_secs(1), sock.recv(&mut buf)).await {
            Ok(Ok(n)) if n >= 4 => {
                let w = [buf[0], buf[1], buf[2], buf[3]];
                let replies = [u32::from_le_bytes(w), u32::from_be_bytes(w)];
                if replies
                    .iter()
                    .any(|&r| r == UDP_CONNECT_REPLY || r == LEGACY_UDP_CONNECT_REPLY)
                {
                    return Ok(sock);
                }
            }
            Ok(Ok(_)) | Err(_) => {}
            Ok(Err(e)) => {
                return Err(
                    anyhow!(e).context(format!("UDP port {} of the server is closed", addr.port()))
                )
            }
        }
    }
    bail!(
        "the server did not answer over UDP on port {} (blocked by a firewall?)",
        addr.port()
    )
}

/// Seconds since the epoch (iperf3 stamps datagrams with wall-clock time).
fn wall_clock() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

async fn udp_send_loop(
    sock: UdpSocket,
    rate_bps: u64,
    bytes: &AtomicU64,
    count: &Mutex<UdpCount>,
    end: &mut watch::Receiver<bool>,
) {
    let mut packet = random_bytes(UDP_BLOCK);
    let started = Instant::now();
    let (mut sent_bits, mut seq) = (0u64, 0u32);
    loop {
        if *end.borrow() {
            return;
        }
        // Keep to the rate: send what is due, then wait a millisecond.
        let due = (started.elapsed().as_secs_f64() * rate_bps as f64) as u64;
        if sent_bits >= due {
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(1)) => {}
                _ = end.changed() => return,
            }
            continue;
        }
        seq = seq.wrapping_add(1);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        packet[0..4].copy_from_slice(&(now.as_secs() as u32).to_be_bytes());
        packet[4..8].copy_from_slice(&now.subsec_micros().to_be_bytes());
        packet[8..12].copy_from_slice(&seq.to_be_bytes());
        match sock.send(&packet).await {
            Ok(n) => {
                bytes.fetch_add(n as u64, Ordering::Relaxed);
                sent_bits += n as u64 * 8;
                if let Ok(mut c) = count.lock() {
                    c.packets = u64::from(seq);
                }
            }
            // A full send buffer or a stray ICMP error: carry on.
            Err(_) => tokio::task::yield_now().await,
        }
    }
}

async fn udp_recv_loop(
    sock: UdpSocket,
    bytes: &AtomicU64,
    count: &Mutex<UdpCount>,
    end: &mut watch::Receiver<bool>,
) {
    let mut buf = vec![0u8; 65536];
    let mut ended = false;
    loop {
        tokio::select! {
            r = sock.recv(&mut buf) => match r {
                Ok(n) if n >= 12 => {
                    bytes.fetch_add(n as u64, Ordering::Relaxed);
                    let word = |i: usize| u32::from_be_bytes([buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]);
                    let sent = f64::from(word(0)) + f64::from(word(4)) / 1e6;
                    if let Ok(mut c) = count.lock() {
                        c.arrived(u64::from(word(8)), wall_clock() - sent);
                    }
                }
                Ok(_) => {}
                Err(_) => return,
            },
            _ = end.changed(), if !ended => ended = true,
        }
    }
}

async fn send_loop(
    mut sock: TcpStream,
    payload: &[u8],
    bytes: &AtomicU64,
    end: &mut watch::Receiver<bool>,
) {
    loop {
        tokio::select! {
            r = sock.write(payload) => match r {
                Ok(n) if n > 0 => { bytes.fetch_add(n as u64, Ordering::Relaxed); }
                _ => return,
            },
            _ = end.changed() => return,
        }
    }
}

async fn recv_loop(mut sock: TcpStream, bytes: &AtomicU64, end: &mut watch::Receiver<bool>) {
    let mut buf = vec![0u8; TCP_BLOCK];
    // Keep reading after the end signal: data still in flight belongs to
    // the test, and the server's writes must not stall. The task is
    // aborted once the results are in.
    let mut ended = false;
    loop {
        tokio::select! {
            r = sock.read(&mut buf) => match r {
                Ok(n) if n > 0 => { bytes.fetch_add(n as u64, Ordering::Relaxed); }
                _ => return,
            },
            _ = end.changed(), if !ended => ended = true,
        }
    }
}

/// Connect the control channel, trying the ports in turn while the server
/// says it is busy. A port that times out ends the search (the host is not
/// answering); a refused one moves on.
async fn connect_control(
    opts: &Options,
    cookie: &[u8; COOKIE_LEN],
) -> anyhow::Result<(TcpStream, SocketAddr, Duration)> {
    let host = opts.host.as_str();
    let mut busy = 0;
    let mut refused = None;
    for &port in opts.ports.iter().take(MAX_PORT_TRIES) {
        let started = Instant::now();
        let mut sock = match tokio::time::timeout(
            opts.connect_timeout,
            TcpStream::connect((host, port)),
        )
        .await
        {
            Err(_) => bail!(
                "{host}:{port} did not answer within {} s",
                opts.connect_timeout.as_secs()
            ),
            Ok(Err(e)) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
                refused = Some(e);
                continue;
            }
            Ok(Err(e)) => {
                return Err(anyhow!(e).context(format!("cannot connect to {host}:{port}")))
            }
            Ok(Ok(s)) => s,
        };
        let rtt = started.elapsed();
        let addr = sock.peer_addr()?;
        sock.set_nodelay(true)?;
        sock.write_all(cookie).await?;
        match tokio::time::timeout(STATE_TIMEOUT, sock.read_i8()).await {
            Ok(Ok(PARAM_EXCHANGE)) => return Ok((sock, addr, rtt)),
            // Busy with another client (or it hung up on us): next port.
            Ok(Ok(ACCESS_DENIED)) | Ok(Err(_)) => busy += 1,
            Ok(Ok(SERVER_ERROR)) => return Err(server_error(&mut sock).await),
            Ok(Ok(s)) => bail!("{host}:{port} is not an iperf3 server (state {s})"),
            Err(_) => bail!("{host}:{port} accepted the connection but never answered"),
        }
    }
    if busy > 0 {
        bail!(
            "{host} is busy with other tests ({busy} {} tried); try again in a minute or pick another server",
            if busy == 1 { "port" } else { "ports" }
        );
    }
    match refused {
        Some(e) => Err(anyhow!(e).context(format!("cannot connect to {host}"))),
        None => bail!("no port to connect to"),
    }
}

fn params(opts: &Options) -> Value {
    let udp = opts.protocol == Protocol::Udp;
    let mut p = json!({
        "omit": 0,
        "time": opts.duration.as_secs().max(1),
        "num": 0,
        "blockcount": 0,
        "parallel": opts.streams,
        "len": if udp { UDP_BLOCK } else { TCP_BLOCK },
        "pacing_timer": 1000,
        "client_version": concat!("HopLens ", env!("CARGO_PKG_VERSION")),
    });
    if udp {
        p["udp"] = json!(true);
        p["bandwidth"] = json!(udp_rate(opts));
    } else {
        p["tcp"] = json!(true);
    }
    match opts.direction {
        Direction::Download => p["reverse"] = json!(true),
        Direction::Bidir => p["bidirectional"] = json!(true),
        Direction::Upload => {}
    }
    p
}

/// iperf3 numbers its streams 1, 3, 4, 5, … (both ends alike).
fn stream_id(index: usize) -> u64 {
    if index == 0 {
        1
    } else {
        index as u64 + 2
    }
}

fn total(streams: &[Stream], sends: bool) -> u64 {
    streams
        .iter()
        .filter(|s| s.sends == sends)
        .map(|s| s.bytes.load(Ordering::Relaxed))
        .sum()
}

fn mbps(bytes: u64, secs: f64) -> f64 {
    bytes as f64 * 8.0 / secs / 1e6
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

async fn read_state<R: AsyncRead + Unpin>(rd: &mut R) -> anyhow::Result<i8> {
    tokio::time::timeout(STATE_TIMEOUT, rd.read_i8())
        .await
        .map_err(|_| anyhow!("the server stopped answering"))?
        .context("the server closed the test")
}

async fn expect_state<R: AsyncRead + Unpin>(
    rd: &mut R,
    want: i8,
    what: &str,
) -> anyhow::Result<()> {
    match read_state(rd).await? {
        s if s == want => Ok(()),
        s => Err(unexpected(s, what, rd).await),
    }
}

/// The error for a state that was not the one expected.
async fn unexpected<R: AsyncRead + Unpin>(state: i8, what: &str, rd: &mut R) -> anyhow::Error {
    match state {
        ACCESS_DENIED => anyhow!("the server refused to {what}"),
        SERVER_ERROR => server_error(rd).await,
        SERVER_TERMINATE => anyhow!("the server ended the test"),
        s => anyhow!("the server did not {what} (state {s})"),
    }
}

/// SERVER_ERROR is followed by iperf3's error number and errno.
async fn server_error<R: AsyncRead + Unpin>(rd: &mut R) -> anyhow::Error {
    let code = tokio::time::timeout(Duration::from_secs(2), rd.read_i32())
        .await
        .ok()
        .and_then(Result::ok);
    match code {
        Some(c) => anyhow!("the server reported an error (iperf3 error {c})"),
        None => anyhow!("the server reported an error"),
    }
}

async fn write_state<W: AsyncWrite + Unpin>(wr: &mut W, state: i8) -> anyhow::Result<()> {
    wr.write_i8(state)
        .await
        .context("the server closed the test")
}

/// A JSON message: its length (4 bytes, big-endian), then the text.
async fn write_json<W: AsyncWrite + Unpin>(wr: &mut W, v: &Value) -> anyhow::Result<()> {
    let text = v.to_string();
    wr.write_u32(text.len() as u32).await?;
    wr.write_all(text.as_bytes()).await?;
    Ok(())
}

async fn read_json<R: AsyncRead + Unpin>(rd: &mut R) -> anyhow::Result<Value> {
    let len = rd.read_u32().await? as usize;
    if len > 1 << 20 {
        bail!("the server's results are too large ({len} bytes)");
    }
    let mut buf = vec![0u8; len];
    rd.read_exact(&mut buf).await?;
    serde_json::from_slice(&buf).context("the server's results are not valid JSON")
}

fn random_u64() -> u64 {
    // Every RandomState has fresh keys, so this hash differs per call.
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos()),
    );
    h.finish()
}

/// 36 random characters from iperf3's alphabet, then a NUL.
fn make_cookie() -> [u8; COOKIE_LEN] {
    const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let mut cookie = [0u8; COOKIE_LEN];
    let (mut bits, mut left) = (0u64, 0);
    for c in cookie.iter_mut().take(COOKIE_LEN - 1) {
        if left < 5 {
            (bits, left) = (random_u64(), 64);
        }
        *c = ALPHABET[(bits & 31) as usize];
        bits >>= 5;
        left -= 5;
    }
    cookie
}

/// Payload that does not compress (iperf3 sends random data too).
fn random_bytes(len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len + 8);
    while out.len() < len {
        out.extend_from_slice(&random_u64().to_le_bytes());
    }
    out.truncate(len);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookies_are_iperf3_shaped() {
        let c = make_cookie();
        assert_eq!(c[36], 0);
        assert!(c[..36]
            .iter()
            .all(|b| b.is_ascii_lowercase() || (b'2'..=b'7').contains(b)));
        assert_ne!(c, make_cookie());
    }

    #[test]
    fn udp_loss_and_jitter_like_iperf3() {
        let mut c = UdpCount::default();
        for (seq, transit) in [(1, 0.010), (2, 0.012), (4, 0.010), (3, 0.020), (5, 0.011)] {
            c.arrived(seq, transit);
        }
        // 3 came late: not lost after all.
        assert_eq!((c.packets, c.lost, c.received()), (5, 0, 5));
        assert!(c.jitter > 0.0 && c.jitter < 0.01, "{}", c.jitter);
        let mut gap = UdpCount::default();
        gap.arrived(1, 0.0);
        gap.arrived(5, 0.0);
        assert_eq!((gap.lost, gap.received()), (3, 2));
    }

    #[test]
    fn stream_ids_skip_two() {
        let ids: Vec<u64> = (0..4).map(stream_id).collect();
        assert_eq!(ids, vec![1, 3, 4, 5]);
    }

    #[test]
    fn parameters_follow_the_options() {
        let opts = Options {
            host: "h".into(),
            ports: vec![5201],
            protocol: Protocol::Tcp,
            direction: Direction::Download,
            streams: 4,
            duration: Duration::from_secs(10),
            bitrate_bps: None,
            connect_timeout: Duration::from_secs(5),
        };
        let p = params(&opts);
        assert_eq!(p["tcp"], json!(true));
        assert_eq!(p["reverse"], json!(true));
        assert_eq!(p["parallel"], json!(4));
        assert_eq!(p["time"], json!(10));
        assert!(p.get("bidirectional").is_none());
    }
}
