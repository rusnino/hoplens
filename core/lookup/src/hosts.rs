//! The hosts file (`/etc/hosts` on macOS and Linux): parsing, which entries
//! are the system's own defaults, and what an entry does to a name. The
//! desktop tools read the file; a phone app cannot (sandbox) and need not.

use std::net::IpAddr;

/// One address line of a hosts file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostsEntry {
    /// Line number, from 1.
    pub line: usize,
    pub ip: IpAddr,
    /// As written (compare them with [`same_name`]).
    pub names: Vec<String>,
}

/// A line that is neither blank, a comment nor a valid entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostsProblem {
    pub line: usize,
    /// The line without its comment.
    pub text: String,
    pub problem: &'static str,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hosts {
    pub entries: Vec<HostsEntry>,
    pub problems: Vec<HostsProblem>,
}

/// What an entry that is not one of the system's defaults does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    /// localhost, the machine's own name, multicast names: shipped by the OS.
    Default,
    /// Points names at 0.0.0.0, :: or a loopback address: blocks them (ad
    /// blockers, parental controls, malware).
    Block,
    /// Points names at another address: overrides DNS for them.
    Override,
}

/// Parses a hosts file. Comments start at `#`; an address may carry an IPv6
/// zone (`fe80::1%lo0`), which is dropped.
pub fn parse(text: &str) -> Hosts {
    let mut hosts = Hosts::default();
    for (i, raw) in text.lines().enumerate() {
        let line = i + 1;
        let content = raw.split('#').next().unwrap_or("").trim();
        if content.is_empty() {
            continue;
        }
        let mut fields = content.split_whitespace();
        let Some(addr) = fields.next() else { continue };
        let names: Vec<String> = fields.map(str::to_owned).collect();
        let ip = addr.split('%').next().unwrap_or(addr).parse::<IpAddr>();
        match (ip, names.is_empty()) {
            (Err(_), _) => hosts.problems.push(HostsProblem {
                line,
                text: content.to_owned(),
                problem: "not an IP address",
            }),
            (Ok(_), true) => hosts.problems.push(HostsProblem {
                line,
                text: content.to_owned(),
                problem: "an address without names",
            }),
            (Ok(ip), false) => hosts.entries.push(HostsEntry { line, ip, names }),
        }
    }
    hosts
}

/// Names are compared without case and without a trailing dot.
pub fn same_name(a: &str, b: &str) -> bool {
    a.trim_end_matches('.')
        .eq_ignore_ascii_case(b.trim_end_matches('.'))
}

const LOCAL_NAMES: &[&str] = &[
    "localhost",
    "localhost.localdomain",
    "localhost4",
    "localhost4.localdomain4",
    "localhost6",
    "localhost6.localdomain6",
    "ip6-localhost",
    "ip6-loopback",
    "broadcasthost",
];

const MULTICAST_NAMES: &[&str] = &[
    "ip6-localnet",
    "ip6-mcastprefix",
    "ip6-allnodes",
    "ip6-allrouters",
    "ip6-allhosts",
];

/// What `entry` does. `own_name` is the machine's host name, which Debian
/// and Ubuntu put on 127.0.1.1 (and others on 127.0.0.1).
pub fn kind(entry: &HostsEntry, own_name: Option<&str>) -> EntryKind {
    let local = |n: &String| {
        LOCAL_NAMES.iter().any(|l| same_name(n, l))
            || own_name.is_some_and(|own| {
                same_name(n, own)
                    || n.split_once('.')
                        .is_some_and(|(short, _)| same_name(short, own))
                    || own
                        .split_once('.')
                        .is_some_and(|(short, _)| same_name(n, short))
            })
    };
    let ip = entry.ip;
    let loopback_or_link_local =
        ip.is_loopback() || matches!(ip, IpAddr::V6(v6) if (v6.segments()[0] & 0xffc0) == 0xfe80);
    if loopback_or_link_local && entry.names.iter().all(local) {
        return EntryKind::Default;
    }
    if ip == IpAddr::from([255, 255, 255, 255]) && entry.names.iter().all(local) {
        return EntryKind::Default;
    }
    if matches!(ip, IpAddr::V6(v6) if v6.segments()[0] >= 0xfe00)
        && entry
            .names
            .iter()
            .all(|n| MULTICAST_NAMES.iter().any(|m| same_name(n, m)))
    {
        return EntryKind::Default;
    }
    if ip.is_unspecified() || ip.is_loopback() {
        EntryKind::Block
    } else {
        EntryKind::Override
    }
}

/// The entries for `name`, in file order: resolvers use the first one of
/// each address family.
pub fn entries_for<'a>(hosts: &'a Hosts, name: &str) -> Vec<&'a HostsEntry> {
    hosts
        .entries
        .iter()
        .filter(|e| e.names.iter().any(|n| same_name(n, name)))
        .collect()
}

/// Names given different addresses of one family on several lines; the
/// resolver takes the first, so the later lines do nothing. Each name once,
/// with its lines.
pub fn conflicts(hosts: &Hosts) -> Vec<(String, Vec<usize>)> {
    let mut out: Vec<(String, Vec<usize>)> = Vec::new();
    for (i, e) in hosts.entries.iter().enumerate() {
        for name in &e.names {
            if out.iter().any(|(n, _)| same_name(n, name)) {
                continue;
            }
            let lines: Vec<usize> = hosts.entries[i..]
                .iter()
                .filter(|o| {
                    o.ip.is_ipv4() == e.ip.is_ipv4() && o.names.iter().any(|n| same_name(n, name))
                })
                .map(|o| o.line)
                .collect();
            let differs = hosts.entries[i..].iter().any(|o| {
                o.ip.is_ipv4() == e.ip.is_ipv4()
                    && o.ip != e.ip
                    && o.names.iter().any(|n| same_name(n, name))
            });
            if differs {
                out.push((name.clone(), lines));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEBIAN: &str = "127.0.0.1\tlocalhost\n127.0.1.1\tbuild-box.example.org\tbuild-box\n\n# The following lines are desirable for IPv6 capable hosts\n::1     localhost ip6-localhost ip6-loopback\nff02::1 ip6-allnodes\nff02::2 ip6-allrouters\n";
    const MACOS: &str = "##\n# Host Database\n##\n127.0.0.1\tlocalhost\n255.255.255.255\tbroadcasthost\n::1             localhost\nfe80::1%lo0\tlocalhost\n";

    #[test]
    fn stock_files_are_all_defaults() {
        for (text, own) in [(DEBIAN, "build-box"), (MACOS, "Ruslans-MacBook-Air")] {
            let hosts = parse(text);
            assert!(hosts.problems.is_empty(), "{:?}", hosts.problems);
            assert!(!hosts.entries.is_empty());
            for e in &hosts.entries {
                assert_eq!(kind(e, Some(own)), EntryKind::Default, "{e:?}");
            }
        }
    }

    #[test]
    fn blocks_overrides_and_problems() {
        let text = "0.0.0.0 ads.example.com tracker.example.net # ad blocker\n\
                    127.0.0.1 telemetry.example.com\n\
                    10.1.2.3 intranet.corp.example  intranet\n\
                    not-an-ip somename\n\
                    192.0.2.7\n";
        let hosts = parse(text);
        let kinds: Vec<EntryKind> = hosts.entries.iter().map(|e| kind(e, None)).collect();
        assert_eq!(
            kinds,
            [EntryKind::Block, EntryKind::Block, EntryKind::Override]
        );
        assert_eq!(
            hosts.entries[0].names,
            ["ads.example.com", "tracker.example.net"]
        );
        assert_eq!(hosts.problems.len(), 2);
        assert_eq!(
            (hosts.problems[0].line, hosts.problems[0].problem),
            (4, "not an IP address")
        );
        assert_eq!(hosts.problems[1].problem, "an address without names");
    }

    #[test]
    fn lookups_ignore_case_and_the_trailing_dot() {
        let hosts = parse("10.0.0.5 Intranet.Corp.Example\n10.0.0.6 other\n");
        let found = entries_for(&hosts, "intranet.corp.example.");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].line, 1);
        assert!(entries_for(&hosts, "missing").is_empty());
    }

    #[test]
    fn later_lines_for_the_same_name_conflict() {
        let hosts = parse(
            "10.0.0.5 app.example\n10.0.0.9 app.example\n::1 localhost\n2001:db8::5 app.example\n10.0.0.5 same.example\n10.0.0.5 same.example\n",
        );
        // The IPv6 line for app.example is no conflict; repeating the same
        // address is none either.
        assert_eq!(conflicts(&hosts), [("app.example".to_owned(), vec![1, 2])]);
    }
}
