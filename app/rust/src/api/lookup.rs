//! DNS / ASN / WHOIS API for Dart — adapters over `hoplens-lookup`.

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use anyhow::{anyhow, Context};
use hoplens_lookup::{self as lookup, DnsConfig, RecordType};

pub struct DnsRecord {
    pub name: String,
    pub rtype: String,
    pub ttl: u32,
    pub data: String,
}

pub struct DnsResult {
    /// Name actually asked (e.g. the in-addr.arpa form for a PTR of an IP).
    pub query_name: String,
    pub server: String,
    /// "No Error", "Non-Existent Domain", …
    pub rcode: String,
    pub records: Vec<DnsRecord>,
    pub elapsed_ms: f64,
    pub via_tcp: bool,
}

/// Record types offered in the UI, in display order.
#[flutter_rust_bridge::frb(sync)]
pub fn dns_record_types() -> Vec<String> {
    RecordType::ALL.iter().map(ToString::to_string).collect()
}

/// Query `name` for `rtype` ("A", "MX", …). `server` is "1.1.1.1",
/// "9.9.9.9:53", a comma-separated list tried in order ("192.168.1.1,
/// 192.168.1.2") or `None` for the defaults (1.1.1.1, then 8.8.8.8).
/// For PTR, an IP address is turned into its reverse name automatically.
pub fn dns_query(name: String, rtype: String, server: Option<String>) -> anyhow::Result<DnsResult> {
    let rt = RecordType::ALL
        .into_iter()
        .find(|t| t.to_string().eq_ignore_ascii_case(rtype.trim()))
        .ok_or_else(|| anyhow!("unsupported record type: {rtype}"))?;
    let query_name = match (rt, name.trim().parse::<IpAddr>()) {
        (RecordType::Ptr, Ok(ip)) => lookup::reverse_name(ip),
        _ => name.trim().to_string(),
    };
    let cfg = config(server)?;
    let a = lookup::query(&query_name, rt, &cfg)?;
    Ok(DnsResult {
        query_name,
        server: a.server.to_string(),
        rcode: a.rcode,
        records: a
            .records
            .into_iter()
            .map(|r| DnsRecord {
                name: r.name,
                rtype: r.rtype,
                ttl: r.ttl,
                data: r.data,
            })
            .collect(),
        elapsed_ms: a.elapsed.as_secs_f64() * 1000.0,
        via_tcp: a.via_tcp,
    })
}

fn config(server: Option<String>) -> anyhow::Result<DnsConfig> {
    let mut cfg = DnsConfig::default();
    let servers = server
        .iter()
        .flat_map(|s| s.split(','))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.parse::<SocketAddr>()
                .or_else(|_| s.parse::<IpAddr>().map(|ip| SocketAddr::new(ip, 53)))
                .with_context(|| format!("DNS server must be an IP address: {s}"))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    if !servers.is_empty() {
        cfg.servers = servers;
    }
    Ok(cfg)
}

pub struct AsnResult {
    pub asn: u32,
    pub origins: Vec<u32>,
    pub prefix: String,
    pub country: String,
    pub registry: String,
    pub as_name: Option<String>,
}

impl From<lookup::AsnInfo> for AsnResult {
    fn from(i: lookup::AsnInfo) -> Self {
        Self {
            asn: i.asn,
            origins: i.origins,
            prefix: i.prefix,
            country: i.country,
            registry: i.registry,
            as_name: i.as_name,
        }
    }
}

/// Origin AS of a public IP; `None` for private or unannounced addresses.
pub fn asn_lookup(ip: String) -> anyhow::Result<Option<AsnResult>> {
    let ip: IpAddr = ip
        .trim()
        .parse()
        .with_context(|| format!("not an IP address: {ip}"))?;
    Ok(lookup::asn_for_ip(ip, &DnsConfig::default())?.map(Into::into))
}

pub struct WhoisPart {
    pub server: String,
    pub text: String,
}

/// WHOIS for a domain, IP or "AS13335", following referrals from IANA.
pub fn whois_lookup(query: String) -> anyhow::Result<Vec<WhoisPart>> {
    Ok(lookup::whois(&query, Duration::from_secs(8))?
        .into_iter()
        .map(|r| WhoisPart {
            server: r.server,
            text: r.text,
        })
        .collect())
}

/// Best-effort context for a traceroute hop: reverse DNS and origin AS,
/// looked up in parallel. Failures just leave the field empty.
pub struct HopInfo {
    pub hostname: Option<String>,
    pub asn: Option<AsnResult>,
}

pub fn hop_info(ip: String) -> HopInfo {
    let Ok(ip) = ip.trim().parse::<IpAddr>() else {
        return HopInfo {
            hostname: None,
            asn: None,
        };
    };
    let cfg = DnsConfig {
        timeout: Duration::from_millis(1200),
        ..DnsConfig::default()
    };
    std::thread::scope(|s| {
        let host = s.spawn(|| {
            // Private addresses have no public reverse DNS: ask the network's
            // own resolver (the router's DHCP names, mDNS on Apple) first.
            if lookup::is_public(ip) {
                lookup::ptr(ip, &cfg).ok().flatten()
            } else {
                system_name_within(ip, Duration::from_millis(1500))
            }
        });
        let asn = s.spawn(|| lookup::asn_for_ip(ip, &cfg).ok().flatten());
        HopInfo {
            hostname: host.join().ok().flatten(),
            asn: asn.join().ok().flatten().map(Into::into),
        }
    })
}

/// [`lookup::system_name`] with a deadline; a slow lookup finishes on its own.
pub(crate) fn system_name_within(ip: IpAddr, wait: Duration) -> Option<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(lookup::system_name(ip));
    });
    rx.recv_timeout(wait).ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_lists() {
        crate::errors::test_init(); // it makes errors (crate::errors)
        let addrs = |s: &str| {
            config(Some(s.into()))
                .unwrap()
                .servers
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
        };
        assert_eq!(addrs("9.9.9.9"), ["9.9.9.9:53"]);
        assert_eq!(
            addrs(" 192.168.1.1, 2001:db8::53 ,[2001:db8::1]:5353"),
            ["192.168.1.1:53", "[2001:db8::53]:53", "[2001:db8::1]:5353"]
        );
        assert_eq!(
            config(Some(" , ".into())).unwrap().servers,
            DnsConfig::default().servers
        );
        assert_eq!(config(None).unwrap().servers, DnsConfig::default().servers);
        assert!(config(Some("1.1.1.1,dns.example".into())).is_err());
    }
}
