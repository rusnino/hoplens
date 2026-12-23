//! `hoplens sockets`: this computer's TCP and UDP sockets — listening ports
//! and connections — with the process that holds each one: "who holds port
//! 443 here?", "which program talks to 10.0.0.5?".
//!
//! Desktop-only (a phone app cannot see other apps' sockets), so it lives in
//! the CLI, not in `core/`. One backend per system, none needs root: Linux
//! reads /proc, macOS the kernel's socket lists and libproc, Windows the IP
//! Helper tables (and the services in each process from the Service Control
//! Manager). What the system hides from an ordinary user (Linux: other
//! users' processes) is counted and said, never elevated for.

use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, SocketAddr};
use std::process::ExitCode;

use anyhow::bail;
use clap::Args;
use serde::Serialize;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as os;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "macos", test))]
mod xnu;
#[cfg(target_os = "macos")]
use macos as os;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as os;

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod os {
    use std::collections::HashMap;

    pub fn snapshot() -> anyhow::Result<super::Snapshot> {
        anyhow::bail!("listing sockets is not supported on this system")
    }

    pub fn describe(_: &[u32]) -> HashMap<u32, super::ProcInfo> {
        HashMap::new()
    }
}

#[derive(Args, Debug)]
pub struct SocketsArgs {
    /// Only sockets with this address at either end: an IP address (with a
    /// port: 10.0.0.5:443), a network (10.0.0.0/8) or a host name (all its
    /// addresses from the system resolver).
    #[arg(value_name = "ADDRESS", value_hint = clap::ValueHint::Hostname)]
    pub address: Option<String>,
    /// Only sockets with this port at either end; several as 80,443.
    #[arg(short = 'p', long = "port", value_name = "PORT", value_delimiter = ',',
          value_parser = clap::value_parser!(u16).range(1..))]
    pub ports: Vec<u16>,
    /// Only listening sockets: TCP in LISTEN, UDP not connected to one peer.
    #[arg(short = 'l', long)]
    pub listen: bool,
    /// Only TCP.
    #[arg(short = 't', long)]
    pub tcp: bool,
    /// Only UDP.
    #[arg(short = 'u', long)]
    pub udp: bool,
    /// Only IPv4 sockets.
    #[arg(short = '4', long, conflicts_with = "ipv6")]
    pub ipv4: bool,
    /// Only IPv6 sockets (also those that carry IPv4, as ::ffff:a.b.c.d).
    #[arg(short = '6', long)]
    pub ipv6: bool,
    /// Only sockets of this process: a PID, or a name or part of one (case
    /// ignored), also of a service in it (Windows).
    #[arg(short = 'P', long, value_name = "NAME|PID")]
    pub process: Option<String>,
    /// Also list TIME_WAIT sockets: closed connections no process holds,
    /// which the system keeps for a minute or two (always in --json).
    #[arg(short = 'a', long)]
    pub all: bool,
    /// Also each socket's user (Linux, macOS), each process's executable
    /// path and every service in it (Windows).
    #[arg(short, long)]
    pub verbose: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Protocol {
    Tcp,
    Udp,
}

impl Protocol {
    fn id(self) -> &'static str {
        match self {
            Protocol::Tcp => "tcp",
            Protocol::Udp => "udp",
        }
    }
}

/// One socket as the system lists it. Its family is the local address's: an
/// IPv6 socket that carries IPv4 has IPv4-mapped addresses.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub protocol: Protocol,
    pub local: SocketAddr,
    /// None for a listening or unconnected socket.
    pub remote: Option<SocketAddr>,
    /// TCP state (LISTEN, ESTABLISHED, …); None for UDP.
    pub state: Option<&'static str>,
    /// TCP in LISTEN; UDP not connected to one peer.
    pub listening: bool,
    /// The processes that hold it, lowest first (a forked server shares its
    /// listener with its workers). Empty when it has none (TIME_WAIT) or
    /// they are hidden.
    pub pids: Vec<u32>,
    /// The socket's owner (Linux).
    pub uid: Option<u32>,
    /// Held by a process this user may not see (Linux: another user's).
    pub hidden_owner: bool,
}

/// Every socket the system shows this user.
#[derive(Debug, Default)]
pub struct Snapshot {
    pub entries: Vec<Entry>,
    /// Processes whose sockets could not be read, so they are missing from
    /// `entries` (macOS: other users' processes without root, only when the
    /// kernel's socket lists could not be read).
    pub unreadable: usize,
}

/// A process's name and executable, where the system tells them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProcInfo {
    pub name: Option<String>,
    pub path: Option<String>,
    /// The services running in it, by name (Windows: `svchost.exe` hosts
    /// most of them), sorted.
    pub services: Vec<String>,
}

/// One address the positional argument stands for.
#[derive(Debug, Clone, PartialEq)]
enum AddrFilter {
    Ip(IpAddr),
    Net(IpAddr, u8),
}

impl AddrFilter {
    fn matches(&self, ip: IpAddr) -> bool {
        // 10.0.0.5 matches a dual-stack socket's ::ffff:10.0.0.5.
        let canonical = ip.to_canonical();
        match *self {
            AddrFilter::Ip(a) => a.to_canonical() == canonical,
            AddrFilter::Net(net, len) => in_net(canonical, net, len) || in_net(ip, net, len),
        }
    }
}

impl std::fmt::Display for AddrFilter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AddrFilter::Ip(a) => write!(f, "{a}"),
            AddrFilter::Net(n, len) => write!(f, "{n}/{len}"),
        }
    }
}

fn in_net(ip: IpAddr, net: IpAddr, len: u8) -> bool {
    match (ip, net) {
        (IpAddr::V4(a), IpAddr::V4(n)) => {
            let mask = u32::MAX.checked_shl(32 - u32::from(len)).unwrap_or(0);
            u32::from(a) & mask == u32::from(n) & mask
        }
        (IpAddr::V6(a), IpAddr::V6(n)) => {
            let mask = u128::MAX.checked_shl(128 - u32::from(len)).unwrap_or(0);
            u128::from(a) & mask == u128::from(n) & mask
        }
        _ => false,
    }
}

/// What the positional argument means.
#[derive(Debug, PartialEq)]
enum Target {
    /// Addresses or networks, and a port when one was given (10.0.0.5:443).
    Addresses(Vec<AddrFilter>, Option<u16>),
    /// A host name (with its port) for the system resolver.
    Name(String, Option<u16>),
}

fn parse_target(s: &str) -> Result<Target, String> {
    let s = s.trim();
    if s.is_empty() {
        return Err("an empty address".into());
    }
    let port_of = |p: u16| {
        (p != 0)
            .then_some(p)
            .ok_or_else(|| format!("{s}: port 0 is no port"))
    };
    if let Ok(sa) = s.parse::<SocketAddr>() {
        return Ok(Target::Addresses(
            vec![AddrFilter::Ip(sa.ip())],
            Some(port_of(sa.port())?),
        ));
    }
    let bare = s.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = bare.parse::<IpAddr>() {
        return Ok(Target::Addresses(vec![AddrFilter::Ip(ip)], None));
    }
    if let Some((net, len)) = s.split_once('/') {
        let net: IpAddr = net
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse()
            .map_err(|_| format!("{s}: not a network such as 10.0.0.0/8"))?;
        let max = if net.is_ipv4() { 32 } else { 128 };
        let len: u8 = len
            .parse()
            .ok()
            .filter(|l| *l <= max)
            .ok_or_else(|| format!("{s}: the prefix length is 0 to {max}"))?;
        return Ok(Target::Addresses(vec![AddrFilter::Net(net, len)], None));
    }
    let (name, port) = match s.rsplit_once(':') {
        Some((h, p))
            if !h.contains(':') && !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) =>
        {
            let p: u16 = p
                .parse()
                .map_err(|_| format!("{s}: the port is 1 to 65535"))?;
            (h, Some(port_of(p)?))
        }
        _ => (s, None),
    };
    if name.is_empty() || name.contains(|c: char| c.is_whitespace() || c == '/' || c == ':') {
        return Err(format!("{s}: not an address, a network or a host name"));
    }
    Ok(Target::Name(name.to_owned(), port))
}

#[derive(Debug, Clone, PartialEq)]
enum ProcessFilter {
    Pid(u32),
    /// Lowercase.
    Name(String),
}

/// The filters of one run.
#[derive(Debug, Default)]
struct Query {
    /// Empty: any address.
    addresses: Vec<AddrFilter>,
    /// Empty: any port.
    ports: Vec<u16>,
    listen: bool,
    /// None: both.
    protocol: Option<Protocol>,
    /// None: both.
    ip_version: Option<u8>,
    process: Option<ProcessFilter>,
}

impl Query {
    /// Everything but the process, which is known only after the sockets.
    fn keeps(&self, e: &Entry) -> bool {
        let ends = || std::iter::once(e.local).chain(e.remote);
        (!self.listen || e.listening)
            && self.protocol.is_none_or(|p| p == e.protocol)
            && self.ip_version.is_none_or(|v| v == version(e))
            && (self.ports.is_empty() || ends().any(|a| self.ports.contains(&a.port())))
            && (self.addresses.is_empty()
                || ends().any(|a| self.addresses.iter().any(|f| f.matches(a.ip()))))
    }

    fn keeps_process(&self, e: &Entry, procs: &HashMap<u32, ProcInfo>) -> bool {
        match &self.process {
            None => true,
            Some(ProcessFilter::Pid(p)) => e.pids.contains(p),
            Some(ProcessFilter::Name(n)) => e.pids.iter().any(|pid| {
                procs.get(pid).is_some_and(|p| {
                    let file = p.path.as_deref().map(file_name);
                    p.name
                        .iter()
                        .map(String::as_str)
                        .chain(file)
                        .chain(p.services.iter().map(String::as_str))
                        .any(|s| s.to_lowercase().contains(n.as_str()))
                })
            }),
        }
    }
}

fn version(e: &Entry) -> u8 {
    if e.local.is_ipv4() {
        4
    } else {
        6
    }
}

/// The last part of a path, `/` or `\` separated (a Windows path read on
/// any system in the tests).
fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

#[derive(Serialize, Debug)]
struct ProcessJson {
    pid: u32,
    name: Option<String>,
    path: Option<String>,
    /// The services running in the process (Windows); empty elsewhere.
    services: Vec<String>,
}

#[derive(Serialize, Debug)]
struct SocketJson {
    protocol: &'static str,
    ip_version: u8,
    local_address: IpAddr,
    local_port: u16,
    remote_address: Option<IpAddr>,
    remote_port: Option<u16>,
    state: Option<&'static str>,
    listening: bool,
    processes: Vec<ProcessJson>,
    /// Held by a process this user may not see: run with sudo to name it.
    owner_hidden: bool,
    uid: Option<u32>,
    user: Option<String>,
}

#[derive(Serialize, Debug, Default)]
struct FiltersJson {
    address: Option<String>,
    /// What `address` stands for: addresses, networks, or a name's addresses.
    addresses: Vec<String>,
    ports: Vec<u16>,
    listen: bool,
    protocol: Option<&'static str>,
    ip_version: Option<u8>,
    process: Option<String>,
    /// The host name that was resolved (the text's first line).
    #[serde(skip)]
    name: Option<String>,
}

#[derive(Serialize, Debug)]
struct Report {
    format: &'static str,
    filters: FiltersJson,
    count: usize,
    listening: usize,
    /// Sockets matching every filter but the process whose process is not
    /// known (Linux: other users' processes, named with sudo).
    unnamed: usize,
    /// Processes whose sockets could not be read and are missing from the
    /// list (macOS: other users' processes without root, only when the
    /// kernel's socket lists could not be read; 0 elsewhere).
    unreadable_processes: usize,
    note: Option<String>,
    sockets: Vec<SocketJson>,
}

pub fn run(args: &SocketsArgs, json: bool) -> anyhow::Result<ExitCode> {
    let (query, filters) = query(args)?;
    let snap = os::snapshot()?;
    let mut kept: Vec<Entry> = snap
        .entries
        .into_iter()
        .filter(|e| query.keeps(e))
        .collect();
    let unnamed = kept.iter().filter(|e| e.hidden_owner).count();
    let mut pids: Vec<u32> = kept.iter().flat_map(|e| e.pids.iter().copied()).collect();
    pids.sort_unstable();
    pids.dedup();
    let procs = os::describe(&pids);
    kept.retain(|e| query.keeps_process(e, &procs));
    sort(&mut kept);
    let users = user_names(&kept);
    let report = Report {
        format: "hoplens-sockets/1",
        count: kept.len(),
        listening: kept.iter().filter(|e| e.listening).count(),
        unnamed,
        unreadable_processes: snap.unreadable,
        note: note(
            unnamed,
            snap.unreadable,
            query.process.is_some(),
            elevated(),
        ),
        sockets: kept
            .iter()
            .map(|e| socket_json(e, &procs, &users))
            .collect(),
        filters,
    };
    if json {
        crate::print_json(&report)?;
    } else {
        print!("{}", text(&report, args.verbose, args.all));
    }
    Ok(if report.sockets.is_empty() {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    })
}

/// The filters from the command line; a host name is resolved here.
fn query(args: &SocketsArgs) -> anyhow::Result<(Query, FiltersJson)> {
    let mut q = Query {
        ports: args.ports.clone(),
        listen: args.listen,
        protocol: match (args.tcp, args.udp) {
            (true, false) => Some(Protocol::Tcp),
            (false, true) => Some(Protocol::Udp),
            _ => None,
        },
        ip_version: match (args.ipv4, args.ipv6) {
            (true, _) => Some(4),
            (_, true) => Some(6),
            _ => None,
        },
        ..Query::default()
    };
    if let Some(p) = &args.process {
        let p = p.trim();
        if p.is_empty() {
            bail!("--process: a name or a PID");
        }
        q.process = Some(match p.parse::<u32>() {
            Ok(pid) => ProcessFilter::Pid(pid),
            Err(_) => ProcessFilter::Name(p.to_lowercase()),
        });
    }
    let mut resolved = None;
    if let Some(a) = &args.address {
        let (addresses, port) = match parse_target(a).map_err(anyhow::Error::msg)? {
            Target::Addresses(list, port) => (list, port),
            Target::Name(name, port) => {
                let found = crate::hosts::system_addresses(&name);
                if found.is_empty() {
                    bail!("cannot resolve {name}");
                }
                resolved = Some(name);
                (found.into_iter().map(AddrFilter::Ip).collect(), port)
            }
        };
        q.addresses = addresses;
        if let Some(p) = port {
            if !q.ports.contains(&p) {
                q.ports.push(p);
            }
        }
    }
    let filters = FiltersJson {
        address: args.address.as_ref().map(|a| a.trim().to_owned()),
        addresses: q.addresses.iter().map(ToString::to_string).collect(),
        ports: q.ports.clone(),
        listen: q.listen,
        protocol: q.protocol.map(Protocol::id),
        ip_version: q.ip_version,
        process: args.process.as_ref().map(|p| p.trim().to_owned()),
        name: resolved,
    };
    Ok((q, filters))
}

/// Listening sockets first, by port; then the others by protocol and the
/// remote end.
fn sort(list: &mut [Entry]) {
    list.sort_by(|a, b| {
        let key = |e: &Entry| {
            (
                !e.listening,
                if e.listening { e.local.port() } else { 0 },
                e.protocol,
                version(e),
                e.remote.map(|r| (r.ip(), r.port())),
                e.local.ip(),
                e.local.port(),
            )
        };
        key(a).cmp(&key(b))
    });
}

fn socket_json(
    e: &Entry,
    procs: &HashMap<u32, ProcInfo>,
    users: &BTreeMap<u32, String>,
) -> SocketJson {
    SocketJson {
        protocol: e.protocol.id(),
        ip_version: version(e),
        local_address: e.local.ip(),
        local_port: e.local.port(),
        remote_address: e.remote.map(|r| r.ip()),
        remote_port: e.remote.map(|r| r.port()),
        state: e.state,
        listening: e.listening,
        processes: e
            .pids
            .iter()
            .map(|&pid| {
                let info = procs.get(&pid).cloned().unwrap_or_default();
                ProcessJson {
                    pid,
                    // Linux cuts names at 15 characters: the executable's
                    // file name is the whole of it.
                    name: match (info.name, info.path.as_deref().map(file_name)) {
                        (Some(n), Some(f)) if n.len() == 15 && f.starts_with(&n) => {
                            Some(f.to_owned())
                        }
                        (None, f) => f.map(str::to_owned),
                        (n, _) => n,
                    },
                    path: info.path,
                    services: info.services,
                }
            })
            .collect(),
        owner_hidden: e.hidden_owner,
        uid: e.uid,
        user: e.uid.and_then(|u| users.get(&u).cloned()),
    }
}

/// User names of the sockets' owners (Linux and macOS tell the owner of
/// every socket).
fn user_names(list: &[Entry]) -> BTreeMap<u32, String> {
    let mut uids: Vec<u32> = list.iter().filter_map(|e| e.uid).collect();
    uids.sort_unstable();
    uids.dedup();
    uids.into_iter()
        .filter_map(|u| user_name(u).map(|n| (u, n)))
        .collect()
}

/// The user name of `uid` (the passwd database, through NSS where glibc
/// has it, Open Directory on macOS).
#[cfg(unix)]
fn user_name(uid: u32) -> Option<String> {
    // SAFETY: all-zero is a valid passwd (null pointers, zero ids).
    let mut pwd: libc::passwd = unsafe { std::mem::zeroed() };
    let mut buf = vec![0 as libc::c_char; 16 * 1024];
    let mut found: *mut libc::passwd = std::ptr::null_mut();
    // SAFETY: the buffers are writable and their length is given; `found`
    // points into `pwd` on success.
    let rc = unsafe { libc::getpwuid_r(uid, &mut pwd, buf.as_mut_ptr(), buf.len(), &mut found) };
    if rc != 0 || found.is_null() || pwd.pw_name.is_null() {
        return None;
    }
    // SAFETY: getpwuid_r succeeded: pw_name is a C string inside `buf`.
    let name = unsafe { std::ffi::CStr::from_ptr(pwd.pw_name) };
    Some(name.to_string_lossy().into_owned())
}

#[cfg(not(unix))]
fn user_name(_uid: u32) -> Option<String> {
    None
}

/// Running as root: nothing is hidden.
#[cfg(unix)]
fn elevated() -> bool {
    // SAFETY: no arguments, no failure.
    unsafe { libc::geteuid() == 0 }
}

/// Windows names every process (Toolhelp) without administrator rights.
#[cfg(not(unix))]
fn elevated() -> bool {
    false
}

/// What the system hid, and how to see it.
fn note(unnamed: usize, unreadable: usize, by_process: bool, elevated: bool) -> Option<String> {
    let s = |n: usize| if n == 1 { "" } else { "s" };
    if unnamed > 0 {
        return Some(if elevated {
            let checked = |who: &str| {
                if by_process {
                    format!(", so {who} could not be checked for --process")
                } else {
                    String::new()
                }
            };
            if unnamed == 1 {
                format!(
                    "The process of 1 socket was not found (another PID namespace, such as a container's, or it just closed){}.",
                    checked("it")
                )
            } else {
                format!(
                    "The processes of {unnamed} sockets were not found (another PID namespace, such as a container's, or they just closed){}.",
                    checked("they")
                )
            }
        } else if by_process {
            format!(
                "{unnamed} socket{} of other users' processes could not be checked for --process: run with sudo for the full picture.",
                s(unnamed)
            )
        } else {
            format!(
                "{unnamed} socket{} belong{} to other users' processes, unnamed without root: run with sudo for the full picture.",
                s(unnamed),
                if unnamed == 1 { "s" } else { "" }
            )
        });
    }
    if unreadable > 0 && !elevated {
        return Some(format!(
            "{unreadable} process{} of other users could not be read, so their sockets are missing: run with sudo for the full picture.",
            if unreadable == 1 { "" } else { "es" }
        ));
    }
    None
}

fn endpoint(ip: IpAddr, port: u16) -> String {
    SocketAddr::new(ip, port).to_string()
}

/// The services of a process for the Process cell: three at most, all
/// with -v.
fn services_label(services: &[String], verbose: bool) -> String {
    const SHOWN: usize = 3;
    if verbose || services.len() <= SHOWN {
        services.join(", ")
    } else {
        format!(
            "{} and {} more",
            services[..SHOWN].join(", "),
            services.len() - SHOWN
        )
    }
}

/// The Process cell: the first process's name with its services and how
/// many share the socket; whose it is when the process is hidden; "-" for
/// none.
fn process_cell(s: &SocketJson, verbose: bool) -> String {
    let Some(first) = s.processes.first() else {
        return match (&s.user, s.uid) {
            _ if !s.owner_hidden => "-".to_owned(),
            (Some(u), _) if !verbose => format!("(user {u})"),
            (None, Some(uid)) if !verbose => format!("(uid {uid})"),
            // -v shows the user in its own column.
            _ => "?".to_owned(),
        };
    };
    let mut cell = first.name.clone().unwrap_or_else(|| "?".to_owned());
    if !first.services.is_empty() {
        cell.push_str(&format!(" ({})", services_label(&first.services, verbose)));
    }
    if s.processes.len() > 1 {
        cell.push_str(&format!(" +{}", s.processes.len() - 1));
    }
    if verbose {
        if let Some(p) = &first.path {
            cell.push_str("  ");
            cell.push_str(p);
        }
    }
    cell
}

/// A closed connection the system keeps for late packets: no process
/// holds it, and there can be hundreds.
fn waiting(s: &SocketJson) -> bool {
    s.state == Some("TIME_WAIT") && s.processes.is_empty()
}

fn text(r: &Report, verbose: bool, all: bool) -> String {
    let mut out = String::new();
    if let Some(name) = &r.filters.name {
        out.push_str(&format!("{name}: {}\n", r.filters.addresses.join(", ")));
    }
    let listed: Vec<&SocketJson> = r.sockets.iter().filter(|s| all || !waiting(s)).collect();
    if !listed.is_empty() {
        let rows: Vec<[String; 7]> = listed
            .iter()
            .map(|s| {
                [
                    format!("{}{}", s.protocol, if s.ip_version == 6 { "6" } else { "" }),
                    endpoint(s.local_address, s.local_port),
                    match (s.remote_address, s.remote_port) {
                        (Some(ip), Some(port)) => endpoint(ip, port),
                        _ => "*".to_owned(),
                    },
                    s.state.unwrap_or("-").to_owned(),
                    s.user
                        .clone()
                        .or(s.uid.map(|u| u.to_string()))
                        .unwrap_or_else(|| "-".to_owned()),
                    s.processes
                        .first()
                        .map_or_else(|| "-".to_owned(), |p| p.pid.to_string()),
                    process_cell(s, verbose),
                ]
            })
            .collect();
        let header = [
            "Proto", "Local", "Remote", "State", "User", "PID", "Process",
        ];
        // The User column only with -v, and where the system tells owners.
        let user = verbose && listed.iter().any(|s| s.uid.is_some());
        let width = |i: usize| {
            rows.iter()
                .map(|row| row[i].chars().count())
                .chain([header[i].len()])
                .max()
                .unwrap_or(0)
        };
        let widths: Vec<usize> = (0..7).map(width).collect();
        let line = |cells: [&str; 7]| {
            let mut l = String::new();
            for (i, cell) in cells.iter().enumerate() {
                if i == 4 && !user {
                    continue;
                }
                if i == 5 {
                    l.push_str(&format!("{cell:>w$}  ", w = widths[i]));
                } else if i == 6 {
                    l.push_str(cell);
                } else {
                    l.push_str(&format!("{cell:<w$}  ", w = widths[i]));
                }
            }
            l.truncate(l.trim_end().len());
            l.push('\n');
            l
        };
        out.push_str(&line(header));
        for row in &rows {
            out.push_str(&line(row.each_ref().map(String::as_str)));
        }
    }
    let n = r.count;
    let hidden = r.sockets.len() - listed.len();
    out.push_str(&if n == 0 {
        "No socket matches.\n".to_owned()
    } else if hidden > 0 {
        format!(
            "{n} socket{}, {} listening; {hidden} in TIME_WAIT not listed (--all lists them)\n",
            if n == 1 { "" } else { "s" },
            r.listening
        )
    } else {
        format!(
            "{n} socket{}, {} listening\n",
            if n == 1 { "" } else { "s" },
            r.listening
        )
    });
    if let Some(note) = &r.note {
        out.push_str(note);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sa(s: &str) -> SocketAddr {
        s.parse().unwrap()
    }

    fn tcp(local: &str, remote: Option<&str>, state: &'static str, pids: &[u32]) -> Entry {
        Entry {
            protocol: Protocol::Tcp,
            local: sa(local),
            remote: remote.map(sa),
            state: Some(state),
            listening: state == "LISTEN",
            pids: pids.to_vec(),
            uid: None,
            hidden_owner: false,
        }
    }

    fn udp(local: &str, pids: &[u32]) -> Entry {
        Entry {
            protocol: Protocol::Udp,
            local: sa(local),
            remote: None,
            state: None,
            listening: true,
            pids: pids.to_vec(),
            uid: None,
            hidden_owner: false,
        }
    }

    #[test]
    fn targets() {
        let ip = |s: &str| AddrFilter::Ip(s.parse().unwrap());
        assert_eq!(
            parse_target("10.0.0.5"),
            Ok(Target::Addresses(vec![ip("10.0.0.5")], None))
        );
        assert_eq!(
            parse_target(" [2001:db8::1] "),
            Ok(Target::Addresses(vec![ip("2001:db8::1")], None))
        );
        assert_eq!(
            parse_target("10.0.0.5:443"),
            Ok(Target::Addresses(vec![ip("10.0.0.5")], Some(443)))
        );
        assert_eq!(
            parse_target("[::1]:5432"),
            Ok(Target::Addresses(vec![ip("::1")], Some(5432)))
        );
        assert_eq!(
            parse_target("10.0.0.0/8"),
            Ok(Target::Addresses(
                vec![AddrFilter::Net("10.0.0.0".parse().unwrap(), 8)],
                None
            ))
        );
        assert_eq!(
            parse_target("example.com"),
            Ok(Target::Name("example.com".into(), None))
        );
        assert_eq!(
            parse_target("db.lan:5432"),
            Ok(Target::Name("db.lan".into(), Some(5432)))
        );
        for bad in [
            "",
            "10.0.0.0/33",
            "fe80::/129",
            "x/8",
            "a b",
            "10.0.0.5:0",
            "db:99999",
        ] {
            assert!(parse_target(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn addresses_match_ipv4_mapped_and_networks() {
        let one = AddrFilter::Ip("10.0.0.5".parse().unwrap());
        assert!(one.matches("10.0.0.5".parse().unwrap()));
        assert!(one.matches("::ffff:10.0.0.5".parse().unwrap()));
        assert!(!one.matches("10.0.0.6".parse().unwrap()));
        let net = AddrFilter::Net("10.0.0.0".parse().unwrap(), 8);
        assert!(net.matches("10.200.1.1".parse().unwrap()));
        assert!(net.matches("::ffff:10.1.2.3".parse().unwrap()));
        assert!(!net.matches("11.0.0.1".parse().unwrap()));
        let v6 = AddrFilter::Net("2001:db8::".parse().unwrap(), 32);
        assert!(v6.matches("2001:db8:1::7".parse().unwrap()));
        assert!(!v6.matches("2001:db9::7".parse().unwrap()));
        assert!(
            AddrFilter::Net("0.0.0.0".parse().unwrap(), 0).matches("192.0.2.1".parse().unwrap())
        );
    }

    #[test]
    fn filters() {
        let listener = tcp("0.0.0.0:443", None, "LISTEN", &[10]);
        let conn = tcp(
            "192.168.1.5:50000",
            Some("10.0.0.5:5432"),
            "ESTABLISHED",
            &[20],
        );
        let mapped = tcp(
            "[::ffff:192.168.1.5]:50001",
            Some("[::ffff:10.0.0.5]:443"),
            "ESTABLISHED",
            &[20],
        );
        let dns = udp("[::]:53", &[30]);
        let svc = udp("0.0.0.0:5355", &[1044]);
        let q = |f: fn(&mut Query)| {
            let mut q = Query::default();
            f(&mut q);
            q
        };
        let all = [&listener, &conn, &mapped, &dns];
        let kept = |q: &Query| all.iter().filter(|e| q.keeps(e)).count();
        assert_eq!(kept(&Query::default()), 4);
        assert_eq!(kept(&q(|q| q.listen = true)), 2);
        assert_eq!(kept(&q(|q| q.protocol = Some(Protocol::Udp))), 1);
        assert_eq!(kept(&q(|q| q.ip_version = Some(6))), 2);
        // A port at either end.
        assert_eq!(kept(&q(|q| q.ports = vec![443])), 2);
        assert_eq!(kept(&q(|q| q.ports = vec![5432, 53])), 2);
        // An address at either end, mapped or not.
        assert_eq!(
            kept(&q(
                |q| q.addresses = vec![AddrFilter::Ip("10.0.0.5".parse().unwrap())]
            )),
            2
        );
        let procs: HashMap<u32, ProcInfo> = [
            (
                10,
                ProcInfo {
                    name: Some("nginx".into()),
                    path: Some("/usr/sbin/nginx".into()),
                    ..ProcInfo::default()
                },
            ),
            (
                20,
                ProcInfo {
                    name: None,
                    path: Some(r"C:\Program Files\App\Teams.exe".into()),
                    ..ProcInfo::default()
                },
            ),
            (
                1044,
                ProcInfo {
                    name: Some("svchost.exe".into()),
                    services: vec!["Dnscache".into()],
                    ..ProcInfo::default()
                },
            ),
        ]
        .into();
        let by = |f: ProcessFilter, e: &Entry| {
            Query {
                process: Some(f),
                ..Query::default()
            }
            .keeps_process(e, &procs)
        };
        assert!(by(ProcessFilter::Pid(10), &listener));
        assert!(!by(ProcessFilter::Pid(10), &conn));
        assert!(by(ProcessFilter::Name("ngin".into()), &listener));
        assert!(by(ProcessFilter::Name("teams".into()), &conn));
        assert!(!by(ProcessFilter::Name("teams".into()), &dns));
        // A service in the process.
        assert!(by(ProcessFilter::Name("dnscache".into()), &svc));
        assert!(by(ProcessFilter::Name("svchost".into()), &svc));
        assert!(!by(ProcessFilter::Name("dhcp".into()), &svc));
    }

    #[test]
    fn listeners_come_first_by_port() {
        let mut list = vec![
            tcp(
                "192.168.1.5:50000",
                Some("10.0.0.5:5432"),
                "ESTABLISHED",
                &[1],
            ),
            udp("0.0.0.0:5353", &[2]),
            tcp("0.0.0.0:22", None, "LISTEN", &[3]),
            tcp(
                "192.168.1.5:50001",
                Some("1.1.1.1:443"),
                "ESTABLISHED",
                &[1],
            ),
        ];
        sort(&mut list);
        let order: Vec<u32> = list.iter().map(|e| e.pids[0]).collect();
        assert_eq!(order, [3, 2, 1, 1]);
        assert_eq!(list[2].remote, Some(sa("1.1.1.1:443")));
    }

    #[test]
    fn notes_say_what_is_hidden() {
        assert_eq!(note(0, 0, false, false), None);
        assert!(note(3, 0, false, false)
            .unwrap()
            .starts_with("3 sockets belong to other users' processes"));
        assert!(note(1, 0, false, false)
            .unwrap()
            .starts_with("1 socket belongs"));
        assert!(note(2, 0, true, false).unwrap().contains("--process"));
        assert!(note(2, 0, false, true).unwrap().contains("container"));
        assert!(note(1, 0, true, true)
            .unwrap()
            .ends_with("so it could not be checked for --process."));
        assert!(note(0, 5, false, false)
            .unwrap()
            .starts_with("5 processes of other users"));
        assert_eq!(note(0, 5, false, true), None);
    }

    fn report(sockets: Vec<SocketJson>) -> Report {
        Report {
            format: "hoplens-sockets/1",
            filters: FiltersJson::default(),
            count: sockets.len(),
            listening: sockets.iter().filter(|s| s.listening).count(),
            unnamed: 1,
            unreadable_processes: 0,
            note: note(1, 0, false, false),
            sockets,
        }
    }

    #[test]
    fn the_table() {
        let users: BTreeMap<u32, String> = [(0, "root".to_owned())].into();
        let procs: HashMap<u32, ProcInfo> = [
            (
                812,
                ProcInfo {
                    name: Some("nginx".into()),
                    path: Some("/usr/sbin/nginx".into()),
                    ..ProcInfo::default()
                },
            ),
            (
                813,
                ProcInfo {
                    name: Some("nginx".into()),
                    path: None,
                    ..ProcInfo::default()
                },
            ),
            (
                99,
                ProcInfo {
                    name: Some("systemd-resolve".into()),
                    path: Some("/usr/lib/systemd/systemd-resolved".into()),
                    ..ProcInfo::default()
                },
            ),
        ]
        .into();
        let mut hidden = tcp("[::]:22", None, "LISTEN", &[]);
        hidden.uid = Some(0);
        hidden.hidden_owner = true;
        let list = [
            hidden,
            tcp("0.0.0.0:80", None, "LISTEN", &[812, 813]),
            udp("127.0.0.53:53", &[99]),
            tcp(
                "192.168.1.5:50000",
                Some("93.184.215.14:443"),
                "TIME_WAIT",
                &[],
            ),
        ];
        let r = report(
            list.iter()
                .map(|e| socket_json(e, &procs, &users))
                .collect(),
        );
        assert_eq!(
            r.sockets[2].processes[0].name.as_deref(),
            Some("systemd-resolved")
        );
        assert_eq!(
            text(&r, false, true),
            "\
Proto  Local              Remote             State      PID  Process
tcp6   [::]:22            *                  LISTEN       -  (user root)
tcp    0.0.0.0:80         *                  LISTEN     812  nginx +1
udp    127.0.0.53:53      *                  -           99  systemd-resolved
tcp    192.168.1.5:50000  93.184.215.14:443  TIME_WAIT    -  -
4 sockets, 3 listening
1 socket belongs to other users' processes, unnamed without root: run with sudo for the full picture.
"
        );
        assert_eq!(
            text(&r, false, false).lines().nth(4),
            Some("4 sockets, 3 listening; 1 in TIME_WAIT not listed (--all lists them)")
        );
        let verbose = text(&r, true, true);
        assert!(
            verbose.starts_with(
                "Proto  Local              Remote             State      User  PID  Process\n"
            ),
            "{verbose}"
        );
        assert!(verbose.contains("nginx +1  /usr/sbin/nginx"), "{verbose}");
        assert!(verbose.contains("root    -  ?\n"), "{verbose}");
        let json = serde_json::to_value(&r).unwrap();
        assert_eq!(json["sockets"][1]["processes"][1]["pid"], 813);
        assert_eq!(json["sockets"][0]["user"], "root");
        assert_eq!(
            json["sockets"][0]["remote_address"],
            serde_json::Value::Null
        );
        assert_eq!(json["sockets"][3]["remote_port"], 443);
        assert_eq!(json["sockets"][1]["processes"][0]["services"], json!([]));
    }

    /// Windows: the services in a process follow its name.
    #[test]
    fn services_in_the_table() {
        let users = BTreeMap::new();
        let svchost = |services: &[&str]| ProcInfo {
            name: Some("svchost.exe".into()),
            path: Some(r"C:\Windows\System32\svchost.exe".into()),
            services: services.iter().map(|s| (*s).to_owned()).collect(),
        };
        let procs: HashMap<u32, ProcInfo> = [
            (1044, svchost(&["RpcEptMapper", "RpcSs"])),
            (
                1500,
                svchost(&[
                    "Dhcp",
                    "EventLog",
                    "lmhosts",
                    "TimeBrokerSvc",
                    "WinHttpAutoProxySvc",
                ]),
            ),
            (
                4,
                ProcInfo {
                    name: Some("System".into()),
                    ..ProcInfo::default()
                },
            ),
        ]
        .into();
        let list = [
            tcp("0.0.0.0:135", None, "LISTEN", &[1044]),
            tcp("0.0.0.0:445", None, "LISTEN", &[4]),
            udp("0.0.0.0:68", &[1500]),
        ];
        let mut r = report(
            list.iter()
                .map(|e| socket_json(e, &procs, &users))
                .collect(),
        );
        r.note = None;
        assert_eq!(
            text(&r, false, false),
            "\
Proto  Local        Remote  State    PID  Process
tcp    0.0.0.0:135  *       LISTEN  1044  svchost.exe (RpcEptMapper, RpcSs)
tcp    0.0.0.0:445  *       LISTEN     4  System
udp    0.0.0.0:68   *       -       1500  svchost.exe (Dhcp, EventLog, lmhosts and 2 more)
3 sockets, 3 listening
"
        );
        let verbose = text(&r, true, false);
        assert!(
            verbose.contains(
                "svchost.exe (Dhcp, EventLog, lmhosts, TimeBrokerSvc, WinHttpAutoProxySvc)  C:\\Windows\\System32\\svchost.exe\n"
            ),
            "{verbose}"
        );
        let json = serde_json::to_value(&r).unwrap();
        assert_eq!(
            json["sockets"][0]["processes"][0]["services"],
            json!(["RpcEptMapper", "RpcSs"])
        );
        assert_eq!(json["sockets"][1]["processes"][0]["services"], json!([]));
    }

    #[cfg(unix)]
    #[test]
    fn users() {
        assert_eq!(user_name(0).as_deref(), Some("root"));
    }

    #[test]
    fn nothing_matched() {
        let mut r = report(vec![]);
        r.note = None;
        r.filters.address = Some("db.example:5432".into());
        r.filters.name = Some("db.example".into());
        r.filters.addresses = vec!["192.0.2.7".into()];
        assert_eq!(
            text(&r, false, false),
            "db.example: 192.0.2.7\nNo socket matches.\n"
        );
        r.filters.address = Some("192.0.2.7".into());
        r.filters.name = None;
        assert_eq!(text(&r, false, false), "No socket matches.\n");
    }

    /// The child of `finds_a_child_process_socket`: a listener on a loopback
    /// port, which it prints, until its stdin closes (a minute at most).
    /// Does nothing as an ordinary test.
    #[test]
    fn child_listener() {
        use std::io::{Read, Write};
        if std::env::var_os(CHILD).is_none() {
            return;
        }
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut out = std::io::stdout();
        writeln!(out, "listening on {}", l.local_addr().unwrap().port()).unwrap();
        out.flush().unwrap();
        // A minute at most, should the parent never close it.
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = std::io::stdin().read(&mut [0u8; 1]);
            let _ = tx.send(());
        });
        let _ = rx.recv_timeout(std::time::Duration::from_secs(60));
    }

    const CHILD: &str = "HOPLENS_SOCKETS_TEST_CHILD";

    /// Another process's socket: this test binary started again as
    /// `child_listener`, found by its PID and named.
    #[test]
    fn finds_a_child_process_socket() {
        use std::io::BufRead;
        use std::process::{Command, Stdio};
        let exe = std::env::current_exe().unwrap();
        let mut child = Command::new(&exe)
            .args([
                "--exact",
                "sockets::tests::child_listener",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CHILD, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = std::io::BufReader::new(child.stdout.take().unwrap());
        let mut port: Option<u16> = None;
        let mut line = String::new();
        while port.is_none() && out.read_line(&mut line).unwrap_or(0) > 0 {
            // libtest may print "test … ... " before it on the same line.
            port = line
                .rsplit_once("listening on ")
                .and_then(|(_, p)| p.trim().parse().ok());
            line.clear();
        }
        let port = port.expect("the child's port");
        let pid = child.id();
        let snap = os::snapshot();
        let procs = os::describe(&[pid]);
        // Closing its stdin ends the child; the rest of its output is read
        // so that it does not write into a closed pipe.
        drop(child.stdin.take());
        let _ = std::io::copy(&mut out, &mut std::io::sink());
        let _ = child.wait();

        let snap = snap.unwrap();
        let found: Vec<&Entry> = snap
            .entries
            .iter()
            .filter(|e| e.protocol == Protocol::Tcp && e.local.port() == port && e.listening)
            .collect();
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].pids, [pid], "{:?}", found[0]);
        let name = procs[&pid].name.as_deref().unwrap_or_default();
        let exe_name = exe.file_name().unwrap().to_string_lossy();
        assert!(
            !name.is_empty()
                && (exe_name.starts_with(name.trim_end_matches(".exe")) || exe_name.contains(name)),
            "{name} vs {exe_name}"
        );
    }

    /// The system lists this test's own sockets with this process as their
    /// owner: a TCP listener, a connection to it (both ends) and a UDP
    /// socket. No root needed on any system.
    #[test]
    fn finds_its_own_sockets() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let client = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let (_server, _) = listener.accept().unwrap();
        let udp = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let udp_port = udp.local_addr().unwrap().port();
        let me = std::process::id();

        let snap = os::snapshot().unwrap();
        let find = |f: &dyn Fn(&Entry) -> bool| {
            snap.entries
                .iter()
                .find(|e| f(e))
                .unwrap_or_else(|| panic!("not found among {} sockets", snap.entries.len()))
                .clone()
        };
        let l = find(&|e| e.protocol == Protocol::Tcp && e.local.port() == port && e.listening);
        assert_eq!((l.state, l.remote), (Some("LISTEN"), None));
        assert!(l.pids.contains(&me), "{l:?}");
        let c = find(&|e| e.protocol == Protocol::Tcp && e.remote.map(|r| r.port()) == Some(port));
        assert_eq!(c.state, Some("ESTABLISHED"));
        assert_eq!(c.local, client.local_addr().unwrap());
        assert!(c.pids.contains(&me), "{c:?}");
        let u = find(&|e| e.protocol == Protocol::Udp && e.local.port() == udp_port);
        assert!(
            u.listening && u.remote.is_none() && u.state.is_none(),
            "{u:?}"
        );
        assert!(u.pids.contains(&me), "{u:?}");

        let procs = os::describe(&[me]);
        let mine = &procs[&me];
        let exe = std::env::current_exe().unwrap();
        let exe_name = exe.file_name().unwrap().to_string_lossy();
        let name = mine.name.as_deref().unwrap();
        assert!(
            exe_name.starts_with(name.trim_end_matches(".exe")) || exe_name.contains(name),
            "{name} vs {exe_name}"
        );
        assert!(
            mine.path
                .as_deref()
                .is_some_and(|p| p.ends_with(&*exe_name)),
            "{mine:?}"
        );
    }
}
