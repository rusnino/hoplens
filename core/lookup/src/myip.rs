//! "What is my public IP?" over DNS — no HTTP service needed.
//!
//! - Google: `o-o.myaddr.l.google.com TXT`, asked directly at ns1.google.com,
//!   answers with the address the query came from.
//! - OpenDNS: `myip.opendns.com A/AAAA` at resolver1.opendns.com does the same.
//!
//! The query goes out over IPv4 or IPv6 depending on the server address, so
//! asking the IPv6 servers tells whether IPv6 works at all and which address
//! the internet sees.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use crate::dns::{query, DnsConfig, RecordType};
use crate::{LookupError, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    V4,
    V6,
}

/// How to ask one server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// TXT `o-o.myaddr.l.google.com`.
    GoogleTxt,
    /// A or AAAA `myip.opendns.com`.
    OpenDns,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Source {
    pub server: SocketAddr,
    pub method: Method,
}

/// Default sources for a family: Google first, OpenDNS as fallback.
pub fn default_sources(family: Family) -> [Source; 2] {
    match family {
        Family::V4 => [
            Source {
                server: (Ipv4Addr::new(216, 239, 32, 10), 53).into(), // ns1.google.com
                method: Method::GoogleTxt,
            },
            Source {
                server: (Ipv4Addr::new(208, 67, 222, 222), 53).into(), // resolver1.opendns.com
                method: Method::OpenDns,
            },
        ],
        Family::V6 => [
            Source {
                server: (
                    Ipv6Addr::new(0x2001, 0x4860, 0x4802, 0x32, 0, 0, 0, 0xa),
                    53,
                )
                    .into(),
                method: Method::GoogleTxt,
            },
            Source {
                server: (Ipv6Addr::new(0x2620, 0x119, 0x35, 0, 0, 0, 0, 0x35), 53).into(),
                method: Method::OpenDns,
            },
        ],
    }
}

/// The public address seen by the internet for `family`. An error (often
/// "network unreachable") for V6 usually means there is no IPv6 connectivity.
pub fn public_ip(family: Family, timeout: Duration) -> Result<IpAddr> {
    public_ip_from(&default_sources(family), family, timeout)
}

/// Like [`public_ip`] with explicit sources (used by tests).
pub fn public_ip_from(sources: &[Source], family: Family, timeout: Duration) -> Result<IpAddr> {
    let mut last = None;
    for s in sources {
        match ask(s, family, timeout) {
            Ok(ip) => return Ok(ip),
            Err(e) => last = Some(e),
        }
    }
    Err(last.unwrap_or_else(|| LookupError::InvalidName("no sources".into())))
}

fn ask(source: &Source, family: Family, timeout: Duration) -> Result<IpAddr> {
    let cfg = DnsConfig {
        servers: vec![source.server],
        timeout,
    };
    let (name, rtype) = match (source.method, family) {
        (Method::GoogleTxt, _) => ("o-o.myaddr.l.google.com", RecordType::Txt),
        (Method::OpenDns, Family::V4) => ("myip.opendns.com", RecordType::A),
        (Method::OpenDns, Family::V6) => ("myip.opendns.com", RecordType::Aaaa),
    };
    let answer = query(name, rtype, &cfg)?;
    answer
        .records
        .iter()
        .filter_map(|r| r.data.trim_matches('"').trim().parse::<IpAddr>().ok())
        .find(|ip| ip.is_ipv4() == (family == Family::V4))
        .ok_or_else(|| LookupError::Malformed {
            server: source.server.to_string(),
            detail: format!("no {family:?} address in the {rtype} answer"),
        })
}
