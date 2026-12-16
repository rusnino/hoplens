//! Names and origin AS of the routers on a path, for the trace report. The
//! same lookups as the app's hop details (app/rust/src/api/lookup.rs).

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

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
/// Failures leave the fields empty: they are context, not results. So does
/// whatever has not come back within `wait`: a slow or blocked DNS server
/// (every query tries four servers in turn) must not hold the report back.
/// Those lookups finish on their own.
pub fn lookup_all(ips: &[IpAddr], wait: Duration) -> BTreeMap<IpAddr, HopInfo> {
    let cfg = Arc::new(DnsConfig {
        timeout: Duration::from_millis(1200),
        ..DnsConfig::default()
    });
    let (tx, rx) = mpsc::channel();
    for &ip in ips {
        let (tx_host, cfg_host) = (tx.clone(), Arc::clone(&cfg));
        std::thread::spawn(move || {
            // Private addresses have no public reverse DNS: ask the system
            // resolver (DHCP names, mDNS) instead.
            let name = if lookup::is_public(ip) {
                lookup::ptr(ip, &cfg_host).ok().flatten()
            } else {
                lookup::system_name(ip)
            };
            let _ = tx_host.send(Found::Host(ip, name));
        });
        let (tx_asn, cfg_asn) = (tx.clone(), Arc::clone(&cfg));
        std::thread::spawn(move || {
            let asn = lookup::asn_for_ip(ip, &cfg_asn).ok().flatten();
            let _ = tx_asn.send(Found::Asn(ip, asn));
        });
    }
    drop(tx);
    gather(ips, &rx, wait)
}

/// One lookup's result.
enum Found {
    Host(IpAddr, Option<String>),
    Asn(IpAddr, Option<AsnInfo>),
}

/// The results that arrive within `wait` (or until every lookup is done);
/// every address has an entry.
fn gather(ips: &[IpAddr], rx: &mpsc::Receiver<Found>, wait: Duration) -> BTreeMap<IpAddr, HopInfo> {
    let mut out: BTreeMap<IpAddr, HopInfo> =
        ips.iter().map(|&ip| (ip, HopInfo::default())).collect();
    let deadline = Instant::now() + wait;
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match rx.recv_timeout(left) {
            Ok(Found::Host(ip, name)) => out.entry(ip).or_default().hostname = name,
            Ok(Found::Asn(ip, asn)) => out.entry(ip).or_default().asn = asn.map(Into::into),
            // Out of time, or every lookup has answered.
            Err(_) => break,
        }
    }
    out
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

    #[test]
    fn lookups_stop_waiting_at_the_deadline() {
        let a: IpAddr = "192.0.2.1".parse().unwrap();
        let b: IpAddr = "192.0.2.2".parse().unwrap();
        let (tx, rx) = mpsc::channel();
        tx.send(Found::Host(a, Some("router.example".into())))
            .unwrap();
        // `tx` stays open: `b`'s lookups never answer.
        let started = Instant::now();
        let got = gather(&[a, b], &rx, Duration::from_millis(100));
        assert!(started.elapsed() < Duration::from_secs(2));
        assert_eq!(got[&a].hostname.as_deref(), Some("router.example"));
        assert!(got[&b].hostname.is_none() && got[&b].asn.is_none());
        drop(tx);
    }

    #[test]
    fn lookups_end_when_every_one_has_answered() {
        let a: IpAddr = "10.0.0.1".parse().unwrap();
        let (tx, rx) = mpsc::channel();
        tx.send(Found::Host(a, None)).unwrap();
        tx.send(Found::Asn(a, None)).unwrap();
        drop(tx);
        let started = Instant::now();
        let got = gather(&[a], &rx, Duration::from_secs(30));
        assert!(started.elapsed() < Duration::from_secs(2));
        assert_eq!(got.len(), 1);
    }
}
