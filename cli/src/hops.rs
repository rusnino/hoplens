//! Names and origin AS of the routers on a path, for the trace report. The
//! same lookups as the app's hop details (app/rust/src/api/lookup.rs).

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::mpsc;
use std::time::Duration;

use hoplens_lookup::{self as lookup, AsnInfo, DnsConfig};
use serde::Serialize;

#[derive(Debug, Clone, Default, Serialize)]
pub struct HopInfo {
    pub hostname: Option<String>,
    pub asn: Option<Asn>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Asn {
    pub asn: u32,
    pub origins: Vec<u32>,
    pub prefix: String,
    pub country: String,
    pub registry: String,
    pub as_name: Option<String>,
}

impl From<AsnInfo> for Asn {
    fn from(i: AsnInfo) -> Self {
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

impl Asn {
    /// "AS13335 CLOUDFLARENET" (the holder name without its country).
    pub fn short(&self) -> String {
        match self
            .as_name
            .as_deref()
            .map(|n| n.split(',').next().unwrap_or(n).trim())
        {
            Some(name) if !name.is_empty() => format!("AS{} {name}", self.asn),
            _ => format!("AS{}", self.asn),
        }
    }
}

/// Reverse name and origin AS of every address, all looked up in parallel.
/// Failures leave the fields empty: they are context, not results.
pub fn lookup_all(ips: &[IpAddr]) -> BTreeMap<IpAddr, HopInfo> {
    let cfg = DnsConfig {
        timeout: Duration::from_millis(1200),
        ..DnsConfig::default()
    };
    std::thread::scope(|s| {
        let jobs: Vec<_> = ips
            .iter()
            .map(|&ip| {
                let cfg = &cfg;
                let host = s.spawn(move || {
                    // Private addresses have no public reverse DNS: ask the
                    // system resolver (DHCP names, mDNS) instead.
                    if lookup::is_public(ip) {
                        lookup::ptr(ip, cfg).ok().flatten()
                    } else {
                        system_name_within(ip, Duration::from_millis(1500))
                    }
                });
                let asn = s.spawn(move || lookup::asn_for_ip(ip, cfg).ok().flatten());
                (ip, host, asn)
            })
            .collect();
        jobs.into_iter()
            .map(|(ip, host, asn)| {
                let info = HopInfo {
                    hostname: host.join().ok().flatten(),
                    asn: asn.join().ok().flatten().map(Into::into),
                };
                (ip, info)
            })
            .collect()
    })
}

/// [`lookup::system_name`] with a deadline; a slow lookup finishes on its own.
fn system_name_within(ip: IpAddr, wait: Duration) -> Option<String> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(lookup::system_name(ip));
    });
    rx.recv_timeout(wait).ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_as_names_drop_the_country() {
        let mut a = Asn {
            asn: 13335,
            origins: vec![13335],
            prefix: "1.1.1.0/24".into(),
            country: "US".into(),
            registry: "arin".into(),
            as_name: Some("CLOUDFLARENET, US".into()),
        };
        assert_eq!(a.short(), "AS13335 CLOUDFLARENET");
        a.as_name = None;
        assert_eq!(a.short(), "AS13335");
    }
}
