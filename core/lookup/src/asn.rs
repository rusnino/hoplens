//! Origin AS lookup via Team Cymru's DNS interface
//! (<https://www.team-cymru.com/ip-asn-mapping>):
//!
//! - `4.3.2.1.origin.asn.cymru.com TXT` → `"13335 | 1.1.1.0/24 | AU | apnic | 2011-08-11"`
//! - `AS13335.asn.cymru.com TXT` → `"13335 | US | arin | 2010-07-14 | CLOUDFLARENET, US"`
//!
//! DNS (not WHOIS/43) because it is fast, cacheable and rarely blocked.

use std::net::IpAddr;

use crate::dns::{query, DnsConfig, RecordType};
use crate::Result;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsnInfo {
    /// Origin AS. With multiple origins (MOAS) the first one is used.
    pub asn: u32,
    /// All origin ASes announcing the prefix.
    pub origins: Vec<u32>,
    pub prefix: String,
    pub country: String,
    pub registry: String,
    /// Holder name, e.g. "CLOUDFLARENET, US". `None` if the second lookup failed.
    pub as_name: Option<String>,
}

/// ASN of a public address; `Ok(None)` for private/reserved addresses or
/// addresses that are not announced.
pub fn asn_for_ip(ip: IpAddr, cfg: &DnsConfig) -> Result<Option<AsnInfo>> {
    if !is_public(ip) {
        return Ok(None);
    }
    let origin = query(&origin_name(ip), RecordType::Txt, cfg)?;
    let Some(mut info) = origin
        .records
        .iter()
        .filter(|r| r.rtype == "TXT")
        .find_map(|r| parse_origin(&r.data))
    else {
        return Ok(None);
    };
    // The AS name is a nice-to-have: keep the origin info if it fails.
    if let Ok(a) = query(
        &format!("AS{}.asn.cymru.com", info.asn),
        RecordType::Txt,
        cfg,
    ) {
        info.as_name = a
            .records
            .iter()
            .filter(|r| r.rtype == "TXT")
            .find_map(|r| parse_as_name(&r.data));
    }
    Ok(Some(info))
}

fn origin_name(ip: IpAddr) -> String {
    let rev = crate::dns::reverse_name(ip);
    match ip {
        IpAddr::V4(_) => rev.replace(".in-addr.arpa", ".origin.asn.cymru.com"),
        IpAddr::V6(_) => rev.replace(".ip6.arpa", ".origin6.asn.cymru.com"),
    }
}

fn fields(txt: &str) -> Vec<String> {
    txt.trim_matches('"')
        .split('|')
        .map(|f| f.trim().to_string())
        .collect()
}

/// Parse `"13335 | 1.1.1.0/24 | AU | apnic | 2011-08-11"`.
pub fn parse_origin(txt: &str) -> Option<AsnInfo> {
    let f = fields(txt);
    if f.len() < 4 {
        return None;
    }
    let origins: Vec<u32> = f[0]
        .split_whitespace()
        .filter_map(|a| a.parse().ok())
        .collect();
    Some(AsnInfo {
        asn: *origins.first()?,
        origins,
        prefix: f[1].clone(),
        country: f[2].clone(),
        registry: f[3].clone(),
        as_name: None,
    })
}

/// Parse `"13335 | US | arin | 2010-07-14 | CLOUDFLARENET, US"` → the name.
pub fn parse_as_name(txt: &str) -> Option<String> {
    let f = fields(txt);
    (f.len() >= 5 && !f[4].is_empty()).then(|| f[4..].join(" | "))
}

/// Globally routable unicast? Private, loopback, link-local, CGNAT,
/// documentation, benchmarking, multicast and reserved ranges are not.
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            !(v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_unspecified()
                || v4.is_multicast()
                || o[0] == 0
                || (o[0] == 100 && (o[1] & 0xc0) == 64) // 100.64.0.0/10 CGNAT
                || (o[0] == 192 && o[1] == 0 && o[2] == 0) // 192.0.0.0/24
                || (o[0] == 198 && (o[1] & 0xfe) == 18) // 198.18.0.0/15
                || o[0] >= 240)
        }
        IpAddr::V6(v6) => {
            let s = v6.segments();
            (s[0] & 0xe000) == 0x2000 // 2000::/3 global unicast
                && !(s[0] == 0x2001 && s[1] == 0x0db8) // documentation
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_origin() {
        let i = parse_origin("13335 | 1.1.1.0/24 | AU | apnic | 2011-08-11").unwrap();
        assert_eq!(i.asn, 13335);
        assert_eq!(i.prefix, "1.1.1.0/24");
        assert_eq!(i.country, "AU");
        assert_eq!(i.registry, "apnic");
    }

    #[test]
    fn parses_moas_and_quotes() {
        let i = parse_origin("\"15169 396982 | 8.8.8.0/24 | US | arin | 1992-12-01\"").unwrap();
        assert_eq!(i.asn, 15169);
        assert_eq!(i.origins, vec![15169, 396982]);
    }

    #[test]
    fn parses_as_name() {
        assert_eq!(
            parse_as_name("13335 | US | arin | 2010-07-14 | CLOUDFLARENET, US").as_deref(),
            Some("CLOUDFLARENET, US")
        );
        assert_eq!(parse_as_name("13335 | US | arin"), None);
    }

    #[test]
    fn rejects_garbage() {
        assert_eq!(parse_origin("hello"), None);
        assert_eq!(parse_origin("x | 1.1.1.0/24 | AU | apnic"), None);
    }

    #[test]
    fn origin_names() {
        assert_eq!(
            origin_name("1.1.1.1".parse().unwrap()),
            "1.1.1.1.origin.asn.cymru.com"
        );
        assert_eq!(
            origin_name("8.8.4.4".parse().unwrap()),
            "4.4.8.8.origin.asn.cymru.com"
        );
        assert!(origin_name("2606:4700::1111".parse().unwrap()).ends_with(".origin6.asn.cymru.com"));
    }

    #[test]
    fn public_ranges() {
        for ip in ["1.1.1.1", "8.8.8.8", "2606:4700::1111"] {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "10.0.0.1",
            "192.168.1.1",
            "172.16.0.1",
            "100.64.1.1",
            "127.0.0.1",
            "169.254.1.1",
            "198.51.100.1",
            "198.18.0.1",
            "224.0.0.1",
            "0.0.0.0",
            "::1",
            "fe80::1",
            "fd00::1",
            "2001:db8::1",
        ] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
    }
}
