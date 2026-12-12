//! Real-internet checks (public DNS, Team Cymru, IANA WHOIS).
//! Run with HOPLENS_LIVE=1; skipped otherwise. CI runs them on every push.

use std::time::Duration;

use hoplens_lookup::{
    asn_for_ip, is_public, ptr, public_ip, query, whois, DnsConfig, Family, RecordType,
};

fn enabled() -> bool {
    let on = std::env::var("HOPLENS_LIVE").as_deref() == Ok("1");
    if !on {
        eprintln!("skipping: set HOPLENS_LIVE=1 to query the real internet");
    }
    on
}

#[test]
fn public_dns_answers() {
    if !enabled() {
        return;
    }
    let cfg = DnsConfig::default();
    let a = query("one.one.one.one", RecordType::A, &cfg).unwrap();
    eprintln!("A via {} in {:?}: {:?}", a.server, a.elapsed, a.records);
    assert!(a.records.iter().any(|r| r.data == "1.1.1.1"));

    let mx = query("gmail.com", RecordType::Mx, &cfg).unwrap();
    assert!(!mx.records.is_empty(), "{mx:?}");

    let name = ptr("1.1.1.1".parse().unwrap(), &cfg).unwrap();
    assert_eq!(name.as_deref(), Some("one.one.one.one"));
}

#[test]
fn cymru_asn() {
    if !enabled() {
        return;
    }
    let info = asn_for_ip("1.1.1.1".parse().unwrap(), &DnsConfig::default())
        .unwrap()
        .expect("1.1.1.1 is announced");
    eprintln!("{info:?}");
    assert_eq!(info.asn, 13335);
    assert!(info.as_name.unwrap_or_default().contains("CLOUDFLARE"));
}

#[test]
fn iana_whois_referral() {
    if !enabled() {
        return;
    }
    let chain = whois("example.com", Duration::from_secs(10)).unwrap();
    for r in &chain {
        eprintln!("--- {} ({} bytes)", r.server, r.text.len());
    }
    assert_eq!(chain[0].server, "whois.iana.org");
    assert!(chain.len() >= 2, "IANA should refer to the .com registry");
    assert!(chain
        .iter()
        .any(|r| r.text.to_ascii_uppercase().contains("EXAMPLE.COM")));
}

#[test]
fn public_ipv4_over_dns() {
    if !enabled() {
        return;
    }
    let ip = public_ip(Family::V4, Duration::from_secs(3)).unwrap();
    eprintln!("public IPv4: {ip}");
    assert!(ip.is_ipv4() && is_public(ip), "{ip}");
    // IPv6 may be missing on CI runners; it must fail cleanly, not hang.
    match public_ip(Family::V6, Duration::from_secs(3)) {
        Ok(v6) => eprintln!("public IPv6: {v6}"),
        Err(e) => eprintln!("no IPv6: {e}"),
    }
}
