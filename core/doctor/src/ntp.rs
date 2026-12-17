//! A minimal SNTP client (RFC 4330): one mode 3 request over UDP 123, for
//! the doctor's clock check. An unprivileged UDP socket, so it works in a
//! phone app's sandbox as well as in the command; milliseconds where the
//! HTTP `Date` header counts whole seconds, and it gets through where port
//! 80 is closed.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Public servers, asked in this order: anycast, so a nearby one answers
/// from most networks.
pub const SERVERS: [&str; 2] = ["time.cloudflare.com", "time.google.com"];
pub const PORT: u16 = 123;

const PACKET_LEN: usize = 48;
/// Seconds from the NTP epoch (1900) to the Unix one (1970).
const NTP_TO_UNIX_S: u64 = 2_208_988_800;
/// LI 0 (no warning), version 4, mode 3 (client).
const REQUEST_FLAGS: u8 = 4 << 3 | 3;
const MODE_SERVER: u8 = 4;
/// Leap indicator 3: the server's own clock is not synchronized.
const LI_UNSYNCHRONIZED: u8 = 3;

/// An NTP timestamp: seconds since 1900 in the high 32 bits, the fraction
/// in the low ones. It wraps every 136 years (the next era starts in 2036);
/// the differences the offset is made of stay right across that.
pub type Timestamp = u64;

/// This device's time as an NTP timestamp.
pub fn timestamp(t: SystemTime) -> Timestamp {
    let (secs, nanos) = match t.duration_since(UNIX_EPOCH) {
        Ok(d) => (NTP_TO_UNIX_S.wrapping_add(d.as_secs()), d.subsec_nanos()),
        // Before 1970: a clock that was never set.
        Err(e) => {
            let d = e.duration();
            let mut secs = NTP_TO_UNIX_S.wrapping_sub(d.as_secs());
            let mut nanos = d.subsec_nanos();
            if nanos > 0 {
                secs = secs.wrapping_sub(1);
                nanos = 1_000_000_000 - nanos;
            }
            (secs, nanos)
        }
    };
    let frac = (u64::from(nanos) << 32) / 1_000_000_000;
    ((secs & 0xffff_ffff) << 32) | frac
}

/// What one server said.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    /// The server's clock minus this device's, in seconds: positive when
    /// this device's clock is slow.
    pub offset: f64,
    /// The round trip without the server's own time, in seconds.
    pub delay: f64,
    pub stratum: u8,
}

/// A client request: version 4, mode 3, every field zero but the transmit
/// timestamp, which the server echoes back as the originate timestamp.
pub fn request(transmit: Timestamp) -> [u8; PACKET_LEN] {
    let mut p = [0u8; PACKET_LEN];
    p[0] = REQUEST_FLAGS;
    p[40..48].copy_from_slice(&transmit.to_be_bytes());
    p
}

/// The server's half of a reply that passed the checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reply {
    pub stratum: u8,
    /// When the request arrived, by the server's clock (T2 in RFC 4330).
    pub receive: Timestamp,
    /// When the reply left, by the server's clock (T3).
    pub transmit: Timestamp,
}

/// Why a datagram is not a usable answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rejected {
    /// Shorter than an NTP header.
    Short(usize),
    /// Not mode 4 (server): an echo, a broadcast, something else on 123.
    Mode(u8),
    /// Stratum 0, a kiss-o'-death: the server asks to stop (`RATE`,
    /// `DENY`, `RSTR`…) and gives no time.
    Kiss(String),
    /// The server's own clock is not synchronized (leap indicator 3 or
    /// stratum 16 and up).
    Unsynchronized,
    /// A receive or transmit timestamp of zero: no time in it.
    NoTime,
    /// The originate timestamp is not the one this request carried: a late
    /// answer to something else, or a forged one.
    NotOurs,
}

impl std::fmt::Display for Rejected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Rejected::Short(n) => write!(f, "a {n}-byte reply, shorter than NTP's 48"),
            Rejected::Mode(m) => write!(f, "not a server's reply (mode {m})"),
            Rejected::Kiss(code) => write!(f, "the server refuses (kiss-o'-death {code})"),
            Rejected::Unsynchronized => write!(f, "the server's clock is not synchronized"),
            Rejected::NoTime => write!(f, "a reply without a time"),
            Rejected::NotOurs => write!(f, "a reply to another request"),
        }
    }
}

impl From<Rejected> for io::Error {
    fn from(r: Rejected) -> Self {
        io::Error::new(io::ErrorKind::InvalidData, r.to_string())
    }
}

/// Checks a reply to the request whose transmit timestamp was `sent`
/// (RFC 4330 §5: mode, stratum, timestamps; the kiss code read as ASCII).
pub fn parse_reply(buf: &[u8], sent: Timestamp) -> Result<Reply, Rejected> {
    if buf.len() < PACKET_LEN {
        return Err(Rejected::Short(buf.len()));
    }
    let ts = |at: usize| u64::from_be_bytes(buf[at..at + 8].try_into().expect("8 bytes"));
    let (leap, mode, stratum) = (buf[0] >> 6, buf[0] & 7, buf[1]);
    if mode != MODE_SERVER {
        return Err(Rejected::Mode(mode));
    }
    if stratum == 0 {
        let code: String = buf[12..16]
            .iter()
            .filter(|b| b.is_ascii_graphic())
            .map(|&b| char::from(b))
            .collect();
        return Err(Rejected::Kiss(if code.is_empty() {
            "?".into()
        } else {
            code
        }));
    }
    if leap == LI_UNSYNCHRONIZED || stratum >= 16 {
        return Err(Rejected::Unsynchronized);
    }
    let (originate, receive, transmit) = (ts(24), ts(32), ts(40));
    if transmit == 0 || receive == 0 {
        return Err(Rejected::NoTime);
    }
    if originate != sent {
        return Err(Rejected::NotOurs);
    }
    Ok(Reply {
        stratum,
        receive,
        transmit,
    })
}

/// Offset ((t1 − t0) + (t2 − t3)) / 2 and delay (t3 − t0) − (t2 − t1), in
/// seconds: t0 the request sent and t3 the reply received by this device's
/// clock, t1 and t2 the server's receive and transmit timestamps. Each
/// difference is taken in wrapping 64-bit fixed point, so an era boundary
/// between the two clocks does not matter.
pub fn offset_delay(t0: Timestamp, t1: Timestamp, t2: Timestamp, t3: Timestamp) -> (f64, f64) {
    let diff = |a: Timestamp, b: Timestamp| a.wrapping_sub(b) as i64 as f64 / 4_294_967_296.0;
    let offset = (diff(t1, t0) + diff(t2, t3)) / 2.0;
    let delay = diff(t3, t0) - diff(t2, t1);
    (offset, delay)
}

/// One request to one address, waiting at most `timeout` for its answer.
pub fn query_addr(addr: SocketAddr, timeout: Duration) -> io::Result<Sample> {
    let started = Instant::now();
    let local: IpAddr = match addr {
        SocketAddr::V4(_) => Ipv4Addr::UNSPECIFIED.into(),
        SocketAddr::V6(_) => Ipv6Addr::UNSPECIFIED.into(),
    };
    let socket = UdpSocket::bind((local, 0))?;
    // Connected: the system hands over only this server's datagrams, and a
    // closed port shows as "connection refused" at once.
    socket.connect(addr)?;
    let t0 = timestamp(SystemTime::now());
    socket.send(&request(t0))?;
    let mut buf = [0u8; 512];
    loop {
        let left = timeout.saturating_sub(started.elapsed());
        if left.is_zero() {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "no answer"));
        }
        socket.set_read_timeout(Some(left))?;
        let n = match socket.recv(&mut buf) {
            Ok(n) => n,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "no answer"));
            }
            Err(e) => return Err(e),
        };
        let t3 = timestamp(SystemTime::now());
        match parse_reply(&buf[..n], t0) {
            Ok(r) => {
                let (offset, delay) = offset_delay(t0, r.receive, r.transmit, t3);
                return Ok(Sample {
                    offset,
                    delay,
                    stratum: r.stratum,
                });
            }
            // Not the answer to this request: wait for it.
            Err(Rejected::NotOurs) => continue,
            Err(r) => return Err(r.into()),
        }
    }
}

/// One request to a server by name and port, through the system resolver:
/// its IPv4 addresses first (as the HTTP check), then IPv6.
pub fn query(host: &str, port: u16, timeout: Duration) -> io::Result<Sample> {
    let started = Instant::now();
    let mut addrs: Vec<SocketAddr> = (host, port).to_socket_addrs()?.collect();
    addrs.sort_by_key(|a| a.is_ipv6());
    let mut last = io::Error::new(io::ErrorKind::NotFound, "no address");
    for addr in addrs {
        let left = timeout.saturating_sub(started.elapsed());
        if left.is_zero() {
            break;
        }
        match query_addr(addr, left) {
            Ok(s) => return Ok(s),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// The first of `servers` (name, port) that answers, with its answer; all
/// of them together wait at most `budget`, each at most an equal share of
/// what is left. The errors, by server, when none answers.
pub fn first_answer(
    servers: &[(&str, u16)],
    budget: Duration,
) -> Result<(String, Sample), Vec<(String, io::Error)>> {
    let started = Instant::now();
    let mut errors = Vec::new();
    for (i, &(host, port)) in servers.iter().enumerate() {
        let left = budget.saturating_sub(started.elapsed());
        if left.is_zero() {
            break;
        }
        let share = left / (servers.len() - i) as u32;
        match query(host, port, share) {
            Ok(s) => return Ok((host.to_owned(), s)),
            Err(e) => errors.push((host.to_owned(), e)),
        }
    }
    Err(errors)
}

/// This device's clock against the public servers ([`SERVERS`]).
pub fn offset(budget: Duration) -> Result<(String, Sample), Vec<(String, io::Error)>> {
    let servers: Vec<(&str, u16)> = SERVERS.iter().map(|&h| (h, PORT)).collect();
    first_answer(&servers, budget)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    const S: u64 = 1 << 32;

    /// Seconds as a timestamp difference (negative ones wrap).
    fn secs(x: f64) -> Timestamp {
        (x * S as f64) as i64 as Timestamp
    }

    /// A server's reply to `req`, now: its clock `ahead` seconds ahead of
    /// this machine's.
    fn reply(req: &[u8], ahead: f64) -> [u8; PACKET_LEN] {
        let sent = u64::from_be_bytes(req[40..48].try_into().unwrap());
        let mut p = [0u8; PACKET_LEN];
        p[0] = 4 << 3 | MODE_SERVER;
        p[1] = 2;
        p[12..16].copy_from_slice(&[10, 0, 0, 1]);
        let t1 = timestamp(SystemTime::now()).wrapping_add(secs(ahead));
        let t2 = timestamp(SystemTime::now()).wrapping_add(secs(ahead));
        p[24..32].copy_from_slice(&sent.to_be_bytes());
        p[32..40].copy_from_slice(&t1.to_be_bytes());
        p[40..48].copy_from_slice(&t2.to_be_bytes());
        p
    }

    #[test]
    fn timestamps() {
        assert_eq!(timestamp(UNIX_EPOCH), NTP_TO_UNIX_S << 32);
        // 2026-12-17 00:00:00.5 UTC.
        let t = UNIX_EPOCH + Duration::from_millis(1_797_465_600_500);
        assert_eq!(
            timestamp(t),
            ((1_797_465_600 + NTP_TO_UNIX_S) << 32) | (S / 2)
        );
        // Half a second before 1970.
        let before = UNIX_EPOCH - Duration::from_millis(500);
        assert_eq!(timestamp(before), ((NTP_TO_UNIX_S - 1) << 32) | (S / 2));
        // 2036-02-07 06:28:16 UTC starts era 1: the seconds wrap to zero.
        let era1 = UNIX_EPOCH + Duration::from_secs((1 << 32) - NTP_TO_UNIX_S);
        assert_eq!(timestamp(era1), 0);
    }

    #[test]
    fn the_request() {
        let p = request(0x0123_4567_89ab_cdef);
        assert_eq!(p.len(), 48);
        assert_eq!(p[0], 0x23, "LI 0, version 4, mode 3");
        assert!(p[1..40].iter().all(|&b| b == 0));
        assert_eq!(&p[40..], &0x0123_4567_89ab_cdef_u64.to_be_bytes());
    }

    #[test]
    fn replies_are_checked() {
        let sent = timestamp(SystemTime::now());
        let good = reply(&request(sent), 1.5);
        let r = parse_reply(&good, sent).unwrap();
        assert_eq!(r.stratum, 2);
        assert!(r.transmit >= r.receive);

        let with = |at: usize, v: &[u8]| {
            let mut p = good;
            p[at..at + v.len()].copy_from_slice(v);
            p
        };
        assert_eq!(parse_reply(&good[..47], sent), Err(Rejected::Short(47)));
        // Our own request coming back, and a broadcast.
        assert_eq!(parse_reply(&request(sent), sent), Err(Rejected::Mode(3)));
        assert_eq!(parse_reply(&with(0, &[0x25]), sent), Err(Rejected::Mode(5)));
        // Kiss-o'-death: stratum 0, the code where the reference id is.
        let mut kiss = with(1, &[0]);
        kiss[12..16].copy_from_slice(b"RATE");
        assert_eq!(parse_reply(&kiss, sent), Err(Rejected::Kiss("RATE".into())));
        assert_eq!(
            Rejected::Kiss("DENY".into()).to_string(),
            "the server refuses (kiss-o'-death DENY)"
        );
        assert_eq!(
            parse_reply(&with(0, &[0xe4]), sent),
            Err(Rejected::Unsynchronized)
        );
        assert_eq!(
            parse_reply(&with(1, &[16]), sent),
            Err(Rejected::Unsynchronized)
        );
        assert_eq!(parse_reply(&with(40, &[0; 8]), sent), Err(Rejected::NoTime));
        assert_eq!(parse_reply(&with(32, &[0; 8]), sent), Err(Rejected::NoTime));
        assert_eq!(parse_reply(&good, sent + 1), Err(Rejected::NotOurs));
        // NTPv3 servers answer too.
        assert!(parse_reply(&with(0, &[3 << 3 | 4]), sent).is_ok());
    }

    #[test]
    fn offset_and_delay() {
        // Sent at 100.0, the server got it at 105.1 and answered at 105.2
        // by its clock, back at 100.4: 0.3 s on the way, 4.95 s ahead.
        let (o, d) = offset_delay(secs(100.0), secs(105.1), secs(105.2), secs(100.4));
        assert!((o - 4.95).abs() < 1e-6, "{o}");
        assert!((d - 0.3).abs() < 1e-6, "{d}");
        // This device ahead of the server.
        let (o, d) = offset_delay(secs(200.0), secs(190.05), secs(190.06), secs(200.1));
        assert!((o + 9.995).abs() < 1e-6, "{o}");
        assert!((d - 0.09).abs() < 1e-6, "{d}");
        // The server already in era 1 (after 2036-02-07), this device not.
        let t0 = (u64::from(u32::MAX) << 32) | (S / 2); // 0.5 s before the wrap
        let t1 = secs(0.7);
        let t2 = secs(0.8);
        let t3 = t0.wrapping_add(secs(0.2));
        let (o, d) = offset_delay(t0, t1, t2, t3);
        assert!((o - 1.15).abs() < 1e-6, "{o}");
        assert!((d - 0.1).abs() < 1e-6, "{d}");
    }

    /// A fake server on loopback that answers one request with the
    /// datagrams `answer` makes of it.
    fn fake_server(answer: impl Fn(&[u8]) -> Vec<[u8; PACKET_LEN]> + Send + 'static) -> SocketAddr {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = socket.local_addr().unwrap();
        thread::spawn(move || {
            let mut buf = [0u8; 512];
            let Ok((n, from)) = socket.recv_from(&mut buf) else {
                return;
            };
            for out in answer(&buf[..n]) {
                let _ = socket.send_to(&out, from);
            }
        });
        addr
    }

    #[test]
    fn a_loopback_server() {
        let addr = fake_server(|req| {
            assert_eq!(req.len(), 48);
            assert_eq!(req[0] & 7, 3, "a client request");
            vec![reply(req, 2.5)]
        });
        let s = query_addr(addr, Duration::from_secs(2)).unwrap();
        assert!((s.offset - 2.5).abs() < 0.05, "{s:?}");
        assert!(s.delay >= 0.0 && s.delay < 0.05, "{s:?}");
        assert_eq!(s.stratum, 2);
    }

    #[test]
    fn a_reply_to_another_request_is_not_the_answer() {
        // First a reply that echoes another originate timestamp, then the
        // answer: the first is passed over.
        let addr = fake_server(|req| {
            let mut stray = reply(req, 60.0);
            stray[31] ^= 1;
            vec![stray, reply(req, 0.5)]
        });
        let s = query_addr(addr, Duration::from_secs(2)).unwrap();
        assert!((s.offset - 0.5).abs() < 0.05, "{s:?}");
        // Only the stray one: no answer.
        let addr = fake_server(|req| {
            let mut stray = reply(req, 60.0);
            stray[31] ^= 1;
            vec![stray]
        });
        let e = query_addr(addr, Duration::from_millis(300)).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::TimedOut, "{e}");
    }

    #[test]
    fn a_kiss_of_death_is_an_error() {
        let addr = fake_server(|req| {
            let mut p = reply(req, 0.0);
            p[1] = 0;
            p[12..16].copy_from_slice(b"RATE");
            vec![p]
        });
        let e = query_addr(addr, Duration::from_secs(2)).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidData);
        assert!(e.to_string().contains("RATE"), "{e}");
    }

    #[test]
    fn the_next_server_when_one_is_silent() {
        // Bound but never answering: UDP 123 dropped on the way.
        let silent = UdpSocket::bind("127.0.0.1:0").unwrap();
        let silent_port = silent.local_addr().unwrap().port();
        let good = fake_server(|req| vec![reply(req, -0.25)]);
        let started = Instant::now();
        let (server, s) = first_answer(
            &[("127.0.0.1", silent_port), ("localhost", good.port())],
            Duration::from_millis(800),
        )
        .unwrap();
        assert_eq!(server, "localhost");
        assert!((s.offset + 0.25).abs() < 0.05, "{s:?}");
        // The silent one had half the budget.
        assert!(started.elapsed() < Duration::from_millis(800));
        drop(silent);

        // Nobody answers: an error per server, within the budget.
        let silent = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = silent.local_addr().unwrap().port();
        let started = Instant::now();
        let errors = first_answer(
            &[("127.0.0.1", port), ("127.0.0.1", port)],
            Duration::from_millis(300),
        )
        .unwrap_err();
        assert_eq!(errors.len(), 2);
        assert!(started.elapsed() < Duration::from_millis(600));
    }

    /// The real servers. UDP 123 is often blocked (company networks, some
    /// sandboxes): run with HOPLENS_LIVE=1.
    #[test]
    fn live_public_servers() {
        if std::env::var("HOPLENS_LIVE").as_deref() != Ok("1") {
            eprintln!("skipping: set HOPLENS_LIVE=1 to query the real internet");
            return;
        }
        let (server, s) = offset(Duration::from_secs(3)).unwrap_or_else(|e| panic!("{e:?}"));
        eprintln!(
            "{server}: offset {:+.4} s, delay {:.4} s, stratum {}",
            s.offset, s.delay, s.stratum
        );
        assert!(SERVERS.contains(&server.as_str()));
        assert!((1..16).contains(&s.stratum), "{s:?}");
        assert!(s.delay >= 0.0 && s.delay < 3.0, "{s:?}");
        // A machine that runs tests has a set clock.
        assert!(s.offset.abs() < 60.0, "{s:?}");
    }
}
