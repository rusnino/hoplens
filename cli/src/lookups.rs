//! `hoplens dns | whois | asn | myip`: adapters over `hoplens-lookup`.

use std::net::{IpAddr, SocketAddr};
use std::process::ExitCode;
use std::time::Duration;

use anyhow::{anyhow, Context};
use clap::Args;
use hoplens_lookup::{self as lookup, DnsConfig, RecordType};
use serde::Serialize;

use crate::hops::Asn;

#[derive(Args, Debug)]
pub struct DnsArgs {
    /// Name to look up (for PTR, an IP address works too).
    #[arg(value_hint = clap::ValueHint::Hostname)]
    pub name: String,
    /// Record type: A, AAAA, CNAME, MX, NS, TXT, PTR, SOA, CAA or SRV.
    #[arg(default_value = "A", value_parser = record_types(), ignore_case = true, hide_possible_values = true)]
    pub rtype: String,
    /// DNS servers to ask, in order ("9.9.9.9", "192.168.1.1:53,1.1.1.1").
    /// Default: 1.1.1.1, then 8.8.8.8.
    #[arg(short = 's', long)]
    pub server: Option<String>,
}

#[derive(Serialize)]
struct DnsRecordJson<'a> {
    name: &'a str,
    #[serde(rename = "type")]
    rtype: &'a str,
    ttl: u32,
    data: &'a str,
}

#[derive(Serialize)]
struct DnsJson<'a> {
    format: &'static str,
    query: &'a str,
    #[serde(rename = "type")]
    rtype: String,
    server: SocketAddr,
    rcode: &'a str,
    elapsed_ms: f64,
    via_tcp: bool,
    records: Vec<DnsRecordJson<'a>>,
}

pub fn dns(args: &DnsArgs, json: bool) -> anyhow::Result<ExitCode> {
    let rt = record_type(&args.rtype)?;
    let query = match (rt, args.name.trim().parse::<IpAddr>()) {
        (RecordType::Ptr, Ok(ip)) => lookup::reverse_name(ip),
        _ => args.name.trim().to_string(),
    };
    let cfg = dns_config(args.server.as_deref())?;
    let a = lookup::query(&query, rt, &cfg)?;
    let elapsed_ms = crate::text::ms(a.elapsed);
    if json {
        crate::print_json(&DnsJson {
            format: "hoplens-dns/1",
            query: &query,
            rtype: rt.to_string(),
            server: a.server,
            rcode: &a.rcode,
            elapsed_ms,
            via_tcp: a.via_tcp,
            records: a
                .records
                .iter()
                .map(|r| DnsRecordJson {
                    name: &r.name,
                    rtype: &r.rtype,
                    ttl: r.ttl,
                    data: &r.data,
                })
                .collect(),
        })?;
    } else {
        let tcp = if a.via_tcp { " over TCP" } else { "" };
        println!(
            ";; {query} {rt} from {}{tcp} in {elapsed_ms:.1} ms: {}",
            a.server, a.rcode
        );
        let width = a.records.iter().map(|r| r.name.len()).max().unwrap_or(0);
        for r in &a.records {
            println!(
                "{:<width$}  {:>6}  {:<5}  {}",
                r.name, r.ttl, r.rtype, r.data
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// The record types, for --help and the shells' completion (the same as
/// `RecordType::ALL`; a test keeps them in step).
const RECORD_TYPES: [&str; 10] = [
    "A", "AAAA", "CNAME", "MX", "NS", "TXT", "PTR", "SOA", "CAA", "SRV",
];

fn record_types() -> clap::builder::PossibleValuesParser {
    clap::builder::PossibleValuesParser::new(RECORD_TYPES)
}

fn record_type(s: &str) -> anyhow::Result<RecordType> {
    RecordType::ALL
        .into_iter()
        .find(|t| t.to_string().eq_ignore_ascii_case(s.trim()))
        .ok_or_else(|| {
            let all: Vec<String> = RecordType::ALL.iter().map(ToString::to_string).collect();
            anyhow!("unsupported record type {s}: use one of {}", all.join(", "))
        })
}

/// `--server`: a comma-separated list of IP addresses, port 53 unless given.
fn dns_config(server: Option<&str>) -> anyhow::Result<DnsConfig> {
    let mut cfg = DnsConfig::default();
    let servers = server
        .iter()
        .flat_map(|s| s.split(','))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.parse::<SocketAddr>()
                .or_else(|_| s.parse::<IpAddr>().map(|ip| SocketAddr::new(ip, 53)))
                .with_context(|| format!("a DNS server must be an IP address: {s}"))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    if !servers.is_empty() {
        cfg.servers = servers;
    }
    Ok(cfg)
}

#[derive(Args, Debug)]
pub struct WhoisArgs {
    /// Domain, IP address or AS number ("AS13335").
    #[arg(value_hint = clap::ValueHint::Hostname)]
    pub query: String,
}

#[derive(Serialize)]
struct WhoisPart<'a> {
    server: &'a str,
    text: &'a str,
}

pub fn whois(args: &WhoisArgs, json: bool) -> anyhow::Result<ExitCode> {
    let parts = lookup::whois(args.query.trim(), Duration::from_secs(8))?;
    if json {
        let parts: Vec<WhoisPart> = parts
            .iter()
            .map(|p| WhoisPart {
                server: &p.server,
                text: &p.text,
            })
            .collect();
        crate::print_json(&serde_json::json!({
            "format": "hoplens-whois/1",
            "query": args.query.trim(),
            "responses": parts,
        }))?;
    } else {
        for (i, p) in parts.iter().enumerate() {
            if i > 0 {
                println!();
            }
            println!("% {}", p.server);
            println!("{}", p.text.trim_end());
        }
    }
    Ok(ExitCode::SUCCESS)
}

#[derive(Args, Debug)]
pub struct AsnArgs {
    /// Public IP address.
    pub ip: IpAddr,
}

pub fn asn(args: &AsnArgs, json: bool) -> anyhow::Result<ExitCode> {
    let info: Option<Asn> = lookup::asn_for_ip(args.ip, &DnsConfig::default())?.map(Into::into);
    if json {
        crate::print_json(&serde_json::json!({
            "format": "hoplens-asn/1",
            "ip": args.ip,
            "asn": info,
        }))?;
    } else {
        match &info {
            Some(a) => println!("{}", asn_line(a)),
            None => println!(
                "{}: no origin AS (a private or reserved address, or not announced)",
                args.ip
            ),
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn asn_line(a: &Asn) -> String {
    let name = a.as_name.as_deref().unwrap_or("(name unknown)");
    let moas = if a.origins.len() > 1 {
        let all: Vec<String> = a.origins.iter().map(|o| format!("AS{o}")).collect();
        format!(", also announced by {}", all[1..].join(", "))
    } else {
        String::new()
    };
    format!(
        "AS{} {name} — prefix {}, {} ({}){moas}",
        a.asn, a.prefix, a.country, a.registry
    )
}

#[derive(Args, Debug)]
pub struct MyipArgs {
    /// IPv4 only.
    #[arg(short = '4', long, conflicts_with = "ipv6")]
    pub ipv4: bool,
    /// IPv6 only.
    #[arg(short = '6', long)]
    pub ipv6: bool,
}

#[derive(Serialize)]
struct PublicIp {
    ip: Option<IpAddr>,
    asn: Option<Asn>,
    error: Option<String>,
}

pub fn myip(args: &MyipArgs, json: bool) -> anyhow::Result<ExitCode> {
    let mut families = Vec::new();
    if !args.ipv6 {
        families.push(("IPv4", lookup::Family::V4));
    }
    if !args.ipv4 {
        families.push(("IPv6", lookup::Family::V6));
    }
    let results: Vec<(&str, PublicIp)> = std::thread::scope(|s| {
        let jobs: Vec<_> = families
            .iter()
            .map(|&(label, family)| (label, s.spawn(move || public_ip(family))))
            .collect();
        jobs.into_iter()
            .map(|(label, job)| {
                let r = job.join().unwrap_or_else(|_| PublicIp {
                    ip: None,
                    asn: None,
                    error: Some("lookup failed".into()),
                });
                (label, r)
            })
            .collect()
    });
    if json {
        let mut doc = serde_json::json!({ "format": "hoplens-myip/1" });
        for (label, r) in &results {
            doc[label.to_ascii_lowercase()] = serde_json::to_value(r)?;
        }
        crate::print_json(&doc)?;
    } else {
        for (label, r) in &results {
            match (&r.ip, &r.asn, &r.error) {
                (Some(ip), Some(a), _) => println!("{label}: {ip}  {}", a.short()),
                (Some(ip), None, _) => println!("{label}: {ip}"),
                (None, _, e) => println!("{label}: {}", e.as_deref().unwrap_or("unknown")),
            }
        }
    }
    let any = results.iter().any(|(_, r)| r.ip.is_some());
    Ok(if any {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

fn public_ip(family: lookup::Family) -> PublicIp {
    match lookup::public_ip(family, Duration::from_secs(3)) {
        Ok(ip) => PublicIp {
            ip: Some(ip),
            asn: lookup::asn_for_ip(ip, &DnsConfig::default())
                .ok()
                .flatten()
                .map(Into::into),
            error: None,
        },
        Err(_) => PublicIp {
            ip: None,
            asn: None,
            error: Some(match family {
                lookup::Family::V6 => "no IPv6 connectivity".into(),
                _ => "no IPv4 connectivity (or DNS to Google / OpenDNS is blocked)".into(),
            }),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_listed_record_types_are_the_supported_ones() {
        let all: Vec<String> = RecordType::ALL.iter().map(ToString::to_string).collect();
        assert_eq!(all, RECORD_TYPES);
    }

    #[test]
    fn record_types_ignore_case() {
        assert_eq!(record_type("aaaa").unwrap(), RecordType::Aaaa);
        assert_eq!(record_type(" MX ").unwrap(), RecordType::Mx);
        let e = record_type("HINFO").unwrap_err().to_string();
        assert!(
            e.starts_with("unsupported record type HINFO: use one of A, AAAA"),
            "{e}"
        );
    }

    #[test]
    fn server_lists() {
        let addrs = |s: &str| -> Vec<String> {
            dns_config(Some(s))
                .unwrap()
                .servers
                .iter()
                .map(ToString::to_string)
                .collect()
        };
        assert_eq!(addrs("9.9.9.9"), ["9.9.9.9:53"]);
        assert_eq!(
            addrs("192.168.1.1, [2001:db8::1]:5353"),
            ["192.168.1.1:53", "[2001:db8::1]:5353"]
        );
        assert_eq!(
            dns_config(None).unwrap().servers,
            DnsConfig::default().servers
        );
        assert!(dns_config(Some("dns.example")).is_err());
    }

    #[test]
    fn asn_lines() {
        let a = Asn {
            asn: 13335,
            origins: vec![13335, 64496],
            prefix: "1.1.1.0/24".into(),
            country: "US".into(),
            registry: "arin".into(),
            as_name: Some("CLOUDFLARENET, US".into()),
        };
        assert_eq!(
            asn_line(&a),
            "AS13335 CLOUDFLARENET, US — prefix 1.1.1.0/24, US (arin), also announced by AS64496"
        );
    }
}
