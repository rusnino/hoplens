//! Network info API for Dart — adapters over `hoplens-netinfo` and
//! `hoplens-lookup::myip`.

use std::net::IpAddr;
use std::time::Duration;

use anyhow::Context;
use hoplens_lookup::{self as lookup, DnsConfig, Family};
use hoplens_netinfo::{self as netinfo, Scope};

use super::lookup::AsnResult;

pub struct IfAddress {
    pub ip: String,
    pub prefix_len: u8,
    /// "global", "private", "carrier NAT", "link-local", "loopback", "special".
    pub scope: String,
    pub is_ipv6: bool,
}

pub struct NetInterface {
    pub name: String,
    pub up: bool,
    pub loopback: bool,
    pub addresses: Vec<IfAddress>,
}

/// Interfaces with at least one IP address; active non-loopback ones first.
pub fn local_interfaces() -> anyhow::Result<Vec<NetInterface>> {
    let list = netinfo::interfaces().context("cannot list network interfaces")?;
    Ok(list
        .into_iter()
        .map(|i| NetInterface {
            name: i.name,
            up: i.up,
            loopback: i.loopback,
            addresses: i
                .addrs
                .into_iter()
                .map(|a| IfAddress {
                    ip: a.ip.to_string(),
                    prefix_len: a.prefix_len,
                    scope: Scope::of(a.ip).label().to_string(),
                    is_ipv6: a.ip.is_ipv6(),
                })
                .collect(),
        })
        .collect())
}

pub struct PublicIp {
    pub ip: String,
    /// Origin AS of the public address, when it could be looked up.
    pub asn: Option<AsnResult>,
}

/// The public IPv4 or IPv6 address the internet sees, plus its ASN.
/// An error for IPv6 usually means there is no IPv6 connectivity.
pub fn public_ip(ipv6: bool) -> anyhow::Result<PublicIp> {
    let family = if ipv6 { Family::V6 } else { Family::V4 };
    let ip: IpAddr = lookup::public_ip(family, Duration::from_secs(3)).with_context(|| {
        if ipv6 {
            "no IPv6 connectivity"
        } else {
            "no IPv4 connectivity (or DNS to Google / OpenDNS is blocked)"
        }
    })?;
    let asn = lookup::asn_for_ip(ip, &DnsConfig::default())
        .ok()
        .flatten()
        .map(Into::into);
    Ok(PublicIp {
        ip: ip.to_string(),
        asn,
    })
}
