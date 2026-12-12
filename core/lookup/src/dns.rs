//! Minimal blocking DNS stub resolver on top of `hickory-proto`.

use std::collections::hash_map::RandomState;
use std::fmt;
use std::hash::{BuildHasher, Hasher};
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, UdpSocket};
use std::time::{Duration, Instant};

use hickory_proto::op::{Message, Query};
use hickory_proto::rr::{Name, RecordType as HType};

use crate::{LookupError, Result};

/// Which servers to ask and how long to wait for each.
#[derive(Debug, Clone)]
pub struct DnsConfig {
    /// Tried in order until one answers.
    pub servers: Vec<SocketAddr>,
    pub timeout: Duration,
}

impl Default for DnsConfig {
    /// Cloudflare, then Google public DNS; over IPv4 first, then IPv6, so
    /// lookups also work on IPv6-only networks (an unreachable family fails
    /// fast with "network unreachable" and the next server is tried).
    fn default() -> Self {
        Self {
            servers: vec![
                SocketAddr::from((Ipv4Addr::new(1, 1, 1, 1), 53)),
                SocketAddr::from((Ipv4Addr::new(8, 8, 8, 8), 53)),
                SocketAddr::from((
                    Ipv6Addr::new(0x2606, 0x4700, 0x4700, 0, 0, 0, 0, 0x1111),
                    53,
                )),
                SocketAddr::from((
                    Ipv6Addr::new(0x2001, 0x4860, 0x4860, 0, 0, 0, 0, 0x8888),
                    53,
                )),
            ],
            timeout: Duration::from_millis(1500),
        }
    }
}

/// Record types the app can ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordType {
    A,
    Aaaa,
    Cname,
    Mx,
    Ns,
    Txt,
    Ptr,
    Soa,
    Caa,
    Srv,
}

impl RecordType {
    pub const ALL: [RecordType; 10] = [
        RecordType::A,
        RecordType::Aaaa,
        RecordType::Cname,
        RecordType::Mx,
        RecordType::Ns,
        RecordType::Txt,
        RecordType::Ptr,
        RecordType::Soa,
        RecordType::Caa,
        RecordType::Srv,
    ];

    fn to_hickory(self) -> HType {
        match self {
            RecordType::A => HType::A,
            RecordType::Aaaa => HType::AAAA,
            RecordType::Cname => HType::CNAME,
            RecordType::Mx => HType::MX,
            RecordType::Ns => HType::NS,
            RecordType::Txt => HType::TXT,
            RecordType::Ptr => HType::PTR,
            RecordType::Soa => HType::SOA,
            RecordType::Caa => HType::CAA,
            RecordType::Srv => HType::SRV,
        }
    }
}

impl fmt::Display for RecordType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.to_hickory(), f)
    }
}

/// One answer record, already rendered for display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// Owner name without the trailing dot.
    pub name: String,
    /// Record type as text ("A", "MX", … — may differ from the query, e.g. CNAME).
    pub rtype: String,
    pub ttl: u32,
    /// Presentation format, e.g. "10 mail.example.com" for MX.
    pub data: String,
}

#[derive(Debug, Clone)]
pub struct DnsAnswer {
    /// Server that produced this answer.
    pub server: SocketAddr,
    /// Response code: "No Error", "Non-Existent Domain", …
    pub rcode: String,
    pub records: Vec<Record>,
    pub elapsed: Duration,
    /// The answer came over TCP because the UDP reply was truncated.
    pub via_tcp: bool,
}

/// Ask the configured servers in order; return the first answer received.
pub fn query(name: &str, rtype: RecordType, cfg: &DnsConfig) -> Result<DnsAnswer> {
    let name = parse_name(name)?;
    let mut last = None;
    for &server in &cfg.servers {
        match query_server(&name, rtype.to_hickory(), server, cfg.timeout) {
            Ok(a) => return Ok(a),
            Err(e) => last = Some(e),
        }
    }
    Err(last.unwrap_or_else(|| LookupError::InvalidName("no DNS servers configured".into())))
}

/// Reverse DNS: the first PTR name for `ip`, if any.
pub fn ptr(ip: IpAddr, cfg: &DnsConfig) -> Result<Option<String>> {
    let answer = query(&reverse_name(ip), RecordType::Ptr, cfg)?;
    Ok(answer
        .records
        .into_iter()
        .find(|r| r.rtype == "PTR")
        .map(|r| r.data))
}

/// `1.2.3.4` → `4.3.2.1.in-addr.arpa`; IPv6 → nibble format under `ip6.arpa`.
pub fn reverse_name(ip: IpAddr) -> String {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            format!("{}.{}.{}.{}.in-addr.arpa", o[3], o[2], o[1], o[0])
        }
        IpAddr::V6(v6) => {
            let mut s = String::with_capacity(72);
            for b in v6.octets().iter().rev() {
                s.push_str(&format!("{:x}.{:x}.", b & 0x0f, b >> 4));
            }
            s.push_str("ip6.arpa");
            s
        }
    }
}

fn parse_name(name: &str) -> Result<Name> {
    let trimmed = name.trim().trim_end_matches('.');
    if trimmed.is_empty() {
        return Err(LookupError::InvalidName(name.into()));
    }
    // from_utf8 handles internationalized names (punycode).
    Name::from_utf8(format!("{trimmed}."))
        .map_err(|e| LookupError::InvalidName(format!("{name}: {e}")))
}

fn random_id() -> u16 {
    let mut h = RandomState::new().build_hasher();
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default(),
    );
    h.finish() as u16
}

/// Build a recursive query message.
pub(crate) fn build_query(id: u16, name: &Name, rtype: HType) -> Vec<u8> {
    let mut msg = Message::query();
    msg.metadata.id = id;
    msg.metadata.recursion_desired = true;
    msg.add_query(Query::query(name.clone(), rtype));
    msg.to_vec()
        .expect("encoding a single-question query cannot fail")
}

fn query_server(
    name: &Name,
    rtype: HType,
    server: SocketAddr,
    timeout: Duration,
) -> Result<DnsAnswer> {
    let started = Instant::now();
    let id = random_id();
    let packet = build_query(id, name, rtype);
    let srv = server.to_string();
    let io_err = |source| LookupError::Io {
        server: srv.clone(),
        source,
    };

    let bind: SocketAddr = if server.is_ipv4() {
        (Ipv4Addr::UNSPECIFIED, 0).into()
    } else {
        (std::net::Ipv6Addr::UNSPECIFIED, 0).into()
    };
    let sock = UdpSocket::bind(bind).map_err(io_err)?;
    sock.connect(server).map_err(io_err)?;
    sock.send(&packet).map_err(io_err)?;

    let mut buf = [0u8; 4096];
    let reply = loop {
        let left = timeout.saturating_sub(started.elapsed());
        if left.is_zero() {
            return Err(LookupError::Timeout { server: srv });
        }
        sock.set_read_timeout(Some(left)).map_err(io_err)?;
        let n = match sock.recv(&mut buf) {
            Ok(n) => n,
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                return Err(LookupError::Timeout { server: srv })
            }
            Err(e) => return Err(io_err(e)),
        };
        match Message::from_vec(&buf[..n]) {
            // Ignore stray or spoofed datagrams with another ID.
            Ok(m) if m.metadata.id == id => break m,
            _ => continue,
        }
    };

    let (reply, via_tcp) = if reply.metadata.truncation {
        let left = timeout
            .saturating_sub(started.elapsed())
            .max(Duration::from_millis(500));
        (
            query_tcp(&packet, id, server, left).map_err(|e| match e {
                e if e.kind() == io::ErrorKind::InvalidData => LookupError::Malformed {
                    server: srv.clone(),
                    detail: e.to_string(),
                },
                e => io_err(e),
            })?,
            true,
        )
    } else {
        (reply, false)
    };

    Ok(DnsAnswer {
        server,
        rcode: reply.metadata.response_code.to_string(),
        records: reply
            .answers
            .iter()
            .map(|r| Record {
                name: r.name.to_string().trim_end_matches('.').to_string(),
                rtype: r.record_type().to_string(),
                ttl: r.ttl,
                data: r.data.to_string().trim_end_matches('.').to_string(),
            })
            .collect(),
        elapsed: started.elapsed(),
        via_tcp,
    })
}

fn query_tcp(packet: &[u8], id: u16, server: SocketAddr, timeout: Duration) -> io::Result<Message> {
    let mut s = TcpStream::connect_timeout(&server, timeout)?;
    s.set_read_timeout(Some(timeout))?;
    s.set_write_timeout(Some(timeout))?;
    let len =
        u16::try_from(packet.len()).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    let mut framed = Vec::with_capacity(packet.len() + 2);
    framed.extend_from_slice(&len.to_be_bytes());
    framed.extend_from_slice(packet);
    s.write_all(&framed)?;

    let mut len = [0u8; 2];
    s.read_exact(&mut len)?;
    let mut body = vec![0u8; u16::from_be_bytes(len).into()];
    s.read_exact(&mut body)?;
    let m = Message::from_vec(&body)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    if m.metadata.id != id {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "DNS ID mismatch over TCP",
        ));
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reverse_names() {
        assert_eq!(
            reverse_name("1.2.3.4".parse().unwrap()),
            "4.3.2.1.in-addr.arpa"
        );
        assert_eq!(
            reverse_name("2001:db8::1".parse().unwrap()),
            "1.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.8.b.d.0.1.0.0.2.ip6.arpa"
        );
    }

    #[test]
    fn names_are_normalised() {
        assert_eq!(
            parse_name(" example.com ").unwrap().to_string(),
            "example.com."
        );
        assert_eq!(
            parse_name("example.com.").unwrap().to_string(),
            "example.com."
        );
        assert!(parse_name("").is_err());
        // IDN → punycode
        assert_eq!(
            parse_name("пример.рф").unwrap().to_ascii(),
            "xn--e1afmkfd.xn--p1ai."
        );
    }

    #[test]
    fn query_roundtrips_through_the_codec() {
        let name = parse_name("example.com").unwrap();
        let bytes = build_query(0xbeef, &name, HType::MX);
        let m = Message::from_vec(&bytes).unwrap();
        assert_eq!(m.metadata.id, 0xbeef);
        assert!(m.metadata.recursion_desired);
        assert_eq!(m.queries[0].query_type(), HType::MX);
    }

    #[test]
    fn record_type_names() {
        assert_eq!(RecordType::Aaaa.to_string(), "AAAA");
        assert_eq!(RecordType::Mx.to_string(), "MX");
    }
}
