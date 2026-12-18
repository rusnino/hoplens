//! `hoplens hosts`: what the hosts file does — names it blocks, names whose
//! DNS it overrides (compared with public DNS), conflicting and broken lines
//! — and, for names given, what the hosts file, the system resolver and
//! public DNS each say. Parsing and classifying: `hoplens_lookup::hosts`.

use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc;
use std::time::Duration;

use anyhow::Context;
use clap::Args;
use hoplens_lookup::hosts::{self, EntryKind, Hosts, HostsEntry};
use hoplens_lookup::{self as lookup, DnsConfig, RecordType};
use serde::Serialize;

/// The hosts file of macOS and Linux.
#[cfg(not(windows))]
pub const DEFAULT_PATH: &str = "/etc/hosts";
/// The hosts file of Windows.
#[cfg(windows)]
pub const DEFAULT_PATH: &str = r"C:\Windows\System32\drivers\etc\hosts";

#[derive(Args, Debug)]
pub struct HostsArgs {
    /// Names to check: what the hosts file, the system resolver and public
    /// DNS each say about them.
    #[arg(value_hint = clap::ValueHint::Hostname)]
    pub names: Vec<String>,
    /// The hosts file to read.
    #[arg(short = 'f', long, default_value = DEFAULT_PATH, value_hint = clap::ValueHint::FilePath)]
    pub file: PathBuf,
    /// Do not ask public DNS (1.1.1.1, then 8.8.8.8).
    #[arg(short = 'n', long = "no-dns")]
    pub no_dns: bool,
    /// List every block, also when there are many.
    #[arg(short = 'a', long)]
    pub all: bool,
}

/// More blocks than this (an ad-blocking list) are counted, not listed.
const MANY: usize = 20;
/// Overrides compared with public DNS at most.
const DNS_CHECKS: usize = 30;
/// Wait for the system resolver.
const SYSTEM_WAIT: Duration = Duration::from_secs(3);

#[derive(Serialize, Clone)]
struct EntryJson {
    line: usize,
    address: IpAddr,
    names: Vec<String>,
    /// default, block or override.
    kind: &'static str,
    /// Public DNS for the first name (overrides only).
    #[serde(skip_serializing_if = "Option::is_none")]
    dns: Option<DnsView>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
struct DnsView {
    addresses: Vec<IpAddr>,
    /// "no such name", or why DNS gave no answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
}

#[derive(Serialize)]
struct ProblemJson {
    line: usize,
    text: String,
    problem: &'static str,
}

#[derive(Serialize)]
struct ConflictJson {
    name: String,
    lines: Vec<usize>,
}

#[derive(Serialize)]
struct NameJson {
    name: String,
    hosts: Vec<EntryJson>,
    system: Vec<IpAddr>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dns: Option<DnsView>,
    verdict: String,
}

#[derive(Serialize)]
struct Report {
    format: &'static str,
    file: String,
    entries: Vec<EntryJson>,
    problems: Vec<ProblemJson>,
    conflicts: Vec<ConflictJson>,
    names: Vec<NameJson>,
}

pub fn run(args: &HostsArgs, json: bool) -> anyhow::Result<ExitCode> {
    let text = std::fs::read_to_string(&args.file)
        .with_context(|| format!("cannot read {}", args.file.display()))?;
    let parsed = hosts::parse(&text);
    let own = own_host_name();
    let cfg = DnsConfig {
        timeout: Duration::from_millis(1500),
        ..DnsConfig::default()
    };

    let mut entries: Vec<EntryJson> = parsed
        .entries
        .iter()
        .map(|e| EntryJson {
            line: e.line,
            address: e.ip,
            names: e.names.clone(),
            kind: kind_name(hosts::kind(e, own.as_deref())),
            dns: None,
        })
        .collect();
    if !args.no_dns {
        // The first name of each override, against public DNS, in parallel.
        std::thread::scope(|s| {
            let jobs: Vec<_> = entries
                .iter_mut()
                .filter(|e| e.kind == "override")
                .take(DNS_CHECKS)
                .map(|e| {
                    let (name, v4) = (e.names[0].clone(), e.address.is_ipv4());
                    let cfg = &cfg;
                    (e, s.spawn(move || public_dns(&name, v4, cfg)))
                })
                .collect();
            for (e, job) in jobs {
                e.dns = job.join().ok();
            }
        });
    }

    let names: Vec<NameJson> = args
        .names
        .iter()
        .map(|n| {
            check_name(
                n.trim(),
                &parsed,
                own.as_deref(),
                (!args.no_dns).then_some(&cfg),
            )
        })
        .collect();

    let report = Report {
        format: "hoplens-hosts/1",
        file: args.file.display().to_string(),
        entries,
        problems: parsed
            .problems
            .iter()
            .map(|p| ProblemJson {
                line: p.line,
                text: p.text.clone(),
                problem: p.problem,
            })
            .collect(),
        conflicts: hosts::conflicts(&parsed)
            .into_iter()
            .map(|(name, lines)| ConflictJson { name, lines })
            .collect(),
        names,
    };
    if json {
        crate::print_json(&report)?;
    } else {
        print_report(&report, args.all);
    }
    Ok(ExitCode::SUCCESS)
}

fn kind_name(k: EntryKind) -> &'static str {
    match k {
        EntryKind::Default => "default",
        EntryKind::Block => "block",
        EntryKind::Override => "override",
    }
}

/// The machine's host name, which Debian and Ubuntu map in the hosts file.
#[cfg(windows)]
pub(crate) fn own_host_name() -> Option<String> {
    std::env::var("COMPUTERNAME").ok().filter(|n| !n.is_empty())
}

/// The machine's host name, which Debian and Ubuntu map in the hosts file.
#[cfg(unix)]
pub(crate) fn own_host_name() -> Option<String> {
    let mut buf = [0u8; 256];
    // SAFETY: a writable buffer of the given length.
    let rc = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) };
    if rc != 0 {
        return None;
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    let name = String::from_utf8_lossy(&buf[..end]).trim().to_owned();
    (!name.is_empty()).then_some(name)
}

/// Addresses public DNS gives `name` (A for IPv4, AAAA for IPv6).
fn public_dns(name: &str, v4: bool, cfg: &DnsConfig) -> DnsView {
    let rtype = if v4 { RecordType::A } else { RecordType::Aaaa };
    match lookup::query(name, rtype, cfg) {
        Ok(a) => {
            let addresses: Vec<IpAddr> = a
                .records
                .iter()
                .filter_map(|r| r.data.parse::<IpAddr>().ok())
                .collect();
            let note = if a.rcode == "Non-Existent Domain" {
                Some("no such name".to_owned())
            } else if addresses.is_empty() {
                Some(format!("no {rtype} record"))
            } else {
                None
            };
            DnsView { addresses, note }
        }
        Err(e) => DnsView {
            addresses: Vec::new(),
            note: Some(e.to_string()),
        },
    }
}

/// The system resolver's addresses for `name` (it reads the hosts file too).
pub(crate) fn system_addresses(name: &str) -> Vec<IpAddr> {
    let (tx, rx) = mpsc::channel();
    let name = name.to_owned();
    std::thread::spawn(move || {
        let found: Vec<IpAddr> = (name.as_str(), 0)
            .to_socket_addrs()
            .map(|it| it.map(|a: SocketAddr| a.ip()).collect())
            .unwrap_or_default();
        let _ = tx.send(found);
    });
    let mut found = rx.recv_timeout(SYSTEM_WAIT).unwrap_or_default();
    found.dedup();
    found
}

fn check_name(name: &str, parsed: &Hosts, own: Option<&str>, cfg: Option<&DnsConfig>) -> NameJson {
    let in_hosts: Vec<&HostsEntry> = hosts::entries_for(parsed, name);
    let system = system_addresses(name);
    let dns = cfg.map(|cfg| {
        let mut v4 = public_dns(name, true, cfg);
        let v6 = public_dns(name, false, cfg);
        v4.addresses.extend(v6.addresses);
        if !v4.addresses.is_empty() {
            v4.note = None;
        } else if v4.note.as_deref() != Some("no such name")
            && v6.note.as_deref() != Some("no such name")
        {
            v4.note = Some("no A or AAAA record".to_owned());
        }
        v4
    });
    let hosts: Vec<EntryJson> = in_hosts
        .iter()
        .map(|e| EntryJson {
            line: e.line,
            address: e.ip,
            names: e.names.clone(),
            kind: kind_name(hosts::kind(e, own)),
            dns: None,
        })
        .collect();
    let verdict = verdict(&hosts, &system, dns.as_ref());
    NameJson {
        name: name.to_owned(),
        hosts,
        system,
        dns,
        verdict,
    }
}

/// One sentence on what decides `name`'s address.
fn verdict(hosts: &[EntryJson], system: &[IpAddr], dns: Option<&DnsView>) -> String {
    if let Some(first) = hosts.first() {
        let line = first.line;
        return match (first.kind, dns) {
            ("block", _) => format!("blocked by the hosts file (line {line})"),
            ("default", _) => format!("one of the system's own names (line {line})"),
            (_, Some(d)) if d.addresses.is_empty() => {
                format!("only the hosts file knows this name (line {line})")
            }
            (_, Some(d)) if hosts.iter().any(|h| d.addresses.contains(&h.address)) => {
                format!("the hosts file says what DNS says (line {line})")
            }
            (_, Some(_)) => format!("the hosts file overrides DNS (line {line})"),
            (_, None) => format!("set by the hosts file (line {line})"),
        };
    }
    match dns {
        None if system.is_empty() => "the system resolver does not know this name".to_owned(),
        None => "not in the hosts file".to_owned(),
        Some(d) if system.is_empty() && d.addresses.is_empty() => "no such name".to_owned(),
        Some(_) if system.is_empty() => {
            "the system resolver does not resolve it, public DNS does".to_owned()
        }
        Some(d) if d.addresses.is_empty() => {
            "only the system resolver knows it (a local or company DNS name)".to_owned()
        }
        Some(d) if system.iter().any(|a| d.addresses.contains(a)) => {
            "not in the hosts file; the system resolver agrees with public DNS".to_owned()
        }
        Some(_) => "not in the hosts file; the system resolver answers differently from public DNS (company DNS, a VPN or DNS filtering)".to_owned(),
    }
}

fn print_report(r: &Report, all: bool) {
    let count = |k: &str| r.entries.iter().filter(|e| e.kind == k).count();
    let (defaults, blocks, overrides) = (count("default"), count("block"), count("override"));
    if r.names.is_empty() {
        let plural = |n: usize, w: &str| format!("{n} {w}{}", if n == 1 { "" } else { "s" });
        if blocks + overrides == 0 {
            let entries = if defaults == 1 {
                "1 entry".to_owned()
            } else {
                format!("{defaults} entries")
            };
            println!(
                "{}: {entries}, all of the system — no blocks or overrides",
                r.file
            );
        } else {
            println!(
                "{}: {} of the system, {}, {}",
                r.file,
                defaults,
                plural(blocks, "block"),
                plural(overrides, "override")
            );
        }
        let listed = |kind: &'static str| r.entries.iter().filter(move |e| e.kind == kind);
        if overrides > 0 {
            println!("Overrides (DNS is not asked for these names):");
            for e in listed("override") {
                let dns = match &e.dns {
                    Some(d) => format!("   DNS: {}", dns_text(d, Some(e.address))),
                    None => String::new(),
                };
                println!(
                    "  line {:<5} {:<16} {}{dns}",
                    e.line,
                    e.address,
                    e.names.join(" ")
                );
            }
        }
        if blocks > 0 {
            println!("Blocks (names pointed at 0.0.0.0, :: or loopback):");
            if blocks > MANY && !all {
                let names: usize = listed("block").map(|e| e.names.len()).sum();
                println!("  {names} names on {blocks} lines (list them with --all)");
            } else {
                for e in listed("block") {
                    println!(
                        "  line {:<5} {:<16} {}",
                        e.line,
                        e.address,
                        e.names.join(" ")
                    );
                }
            }
        }
    }
    for c in &r.conflicts {
        let lines: Vec<String> = c.lines.iter().map(usize::to_string).collect();
        println!(
            "Conflict: {} on lines {} — only the first counts",
            c.name,
            lines.join(", ")
        );
    }
    for p in &r.problems {
        println!(
            "Not understood: line {}: \"{}\" — {}",
            p.line, p.text, p.problem
        );
    }
    for n in &r.names {
        println!("{}", n.name);
        if n.hosts.is_empty() {
            println!("  hosts:   -");
        }
        for h in &n.hosts {
            println!("  hosts:   line {} → {} ({})", h.line, h.address, h.kind);
        }
        println!("  system:  {}", addresses_text(&n.system));
        if let Some(d) = &n.dns {
            println!("  DNS:     {}", dns_text(d, None));
        }
        println!("  → {}", n.verdict);
    }
}

fn addresses_text(a: &[IpAddr]) -> String {
    if a.is_empty() {
        return "-".to_owned();
    }
    a.iter()
        .map(IpAddr::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Public DNS's answer; with `hosts_ip`, whether it differs from the file.
fn dns_text(d: &DnsView, hosts_ip: Option<IpAddr>) -> String {
    if d.addresses.is_empty() {
        return d.note.clone().unwrap_or_else(|| "-".to_owned());
    }
    let text = addresses_text(&d.addresses);
    match hosts_ip {
        Some(ip) if !d.addresses.contains(&ip) => format!("{text} (differs)"),
        Some(_) => format!("{text} (same)"),
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(kind: &'static str, address: &str) -> EntryJson {
        EntryJson {
            line: 3,
            address: address.parse().unwrap(),
            names: vec!["app.example".into()],
            kind,
            dns: None,
        }
    }

    fn dns(addresses: &[&str]) -> DnsView {
        DnsView {
            addresses: addresses.iter().map(|a| a.parse().unwrap()).collect(),
            note: None,
        }
    }

    #[test]
    fn verdicts_for_names_in_the_hosts_file() {
        let none: [IpAddr; 0] = [];
        assert_eq!(
            verdict(&[entry("block", "0.0.0.0")], &none, None),
            "blocked by the hosts file (line 3)"
        );
        let o = [entry("override", "10.0.0.5")];
        assert_eq!(
            verdict(&o, &none, Some(&dns(&["192.0.2.1"]))),
            "the hosts file overrides DNS (line 3)"
        );
        assert_eq!(
            verdict(&o, &none, Some(&dns(&["10.0.0.5", "192.0.2.1"]))),
            "the hosts file says what DNS says (line 3)"
        );
        assert_eq!(
            verdict(&o, &none, Some(&dns(&[]))),
            "only the hosts file knows this name (line 3)"
        );
    }

    #[test]
    fn verdicts_for_names_only_in_dns() {
        let sys: Vec<IpAddr> = vec!["192.0.2.1".parse().unwrap()];
        assert!(verdict(&[], &sys, Some(&dns(&["192.0.2.1"]))).contains("agrees"));
        assert!(verdict(&[], &sys, Some(&dns(&["198.51.100.7"]))).contains("differently"));
        assert!(verdict(&[], &[], Some(&dns(&["198.51.100.7"]))).contains("public DNS does"));
        assert!(verdict(&[], &sys, Some(&dns(&[]))).contains("only the system resolver"));
        assert_eq!(verdict(&[], &[], Some(&dns(&[]))), "no such name");
    }

    #[test]
    fn dns_answers_say_whether_they_differ() {
        let d = dns(&["192.0.2.1"]);
        assert_eq!(
            dns_text(&d, Some("10.0.0.5".parse().unwrap())),
            "192.0.2.1 (differs)"
        );
        assert_eq!(
            dns_text(&d, Some("192.0.2.1".parse().unwrap())),
            "192.0.2.1 (same)"
        );
        let none = DnsView {
            addresses: vec![],
            note: Some("no such name".into()),
        };
        assert_eq!(dns_text(&none, None), "no such name");
    }
}
