//! Linux: /proc/net/{tcp,tcp6,udp,udp6} list every socket of this network
//! namespace with its owner's uid and its inode; the links in
//! /proc/<pid>/fd ("socket:[inode]") say which processes hold it. Other
//! users' fd directories are readable only by root, so their sockets keep
//! the uid but not the process.

use std::collections::{HashMap, HashSet};
use std::ffi::CStr;
use std::fs;
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use anyhow::Context;

use super::{Entry, ProcInfo, Protocol, Snapshot};

/// TCP_LISTEN in /proc/net/tcp.
const LISTEN: u8 = 0x0A;

/// One line of /proc/net/{tcp,udp}[6].
#[derive(Debug, PartialEq)]
struct Row {
    local: SocketAddr,
    remote: SocketAddr,
    state: u8,
    uid: u32,
    inode: u64,
}

/// The rows of one table; the header and lines that do not parse are
/// skipped.
fn parse_table(text: &str) -> Vec<Row> {
    text.lines().skip(1).filter_map(parse_row).collect()
}

fn parse_row(line: &str) -> Option<Row> {
    // sl local rem st tx:rx tr:when retrnsmt uid timeout inode …
    let f: Vec<&str> = line.split_whitespace().collect();
    if f.len() < 10 {
        return None;
    }
    Some(Row {
        local: parse_endpoint(f[1])?,
        remote: parse_endpoint(f[2])?,
        state: u8::from_str_radix(f[3], 16).ok()?,
        uid: f[7].parse().ok()?,
        inode: f[9].parse().ok()?,
    })
}

/// "0100007F:0277", or 32 hex digits for IPv6: the address as the kernel
/// stores it (network order), printed one 32-bit word at a time in this
/// machine's byte order; the port in hex.
fn parse_endpoint(s: &str) -> Option<SocketAddr> {
    let (addr, port) = s.split_once(':')?;
    let port = u16::from_str_radix(port, 16).ok()?;
    let word = |i: usize| -> Option<[u8; 4]> {
        let hex = addr.get(i * 8..i * 8 + 8)?;
        Some(u32::from_str_radix(hex, 16).ok()?.to_ne_bytes())
    };
    let ip: IpAddr = match addr.len() {
        8 => Ipv4Addr::from(word(0)?).into(),
        32 => {
            let mut b = [0u8; 16];
            for (i, chunk) in b.chunks_mut(4).enumerate() {
                chunk.copy_from_slice(&word(i)?);
            }
            Ipv6Addr::from(b).into()
        }
        _ => return None,
    };
    Some(SocketAddr::new(ip, port))
}

/// include/net/tcp_states.h.
fn tcp_state(st: u8) -> &'static str {
    match st {
        0x01 => "ESTABLISHED",
        0x02 => "SYN_SENT",
        // 0x0C: TCP_NEW_SYN_RECV, a request not yet accepted.
        0x03 | 0x0C => "SYN_RECV",
        0x04 => "FIN_WAIT1",
        0x05 => "FIN_WAIT2",
        0x06 => "TIME_WAIT",
        0x07 => "CLOSED",
        0x08 => "CLOSE_WAIT",
        0x09 => "LAST_ACK",
        LISTEN => "LISTEN",
        0x0B => "CLOSING",
        _ => "UNKNOWN",
    }
}

fn entry(protocol: Protocol, row: &Row) -> Entry {
    let unconnected = row.remote.ip().is_unspecified() && row.remote.port() == 0;
    Entry {
        protocol,
        local: row.local,
        remote: (!unconnected).then_some(row.remote),
        state: (protocol == Protocol::Tcp).then(|| tcp_state(row.state)),
        listening: match protocol {
            Protocol::Tcp => row.state == LISTEN,
            Protocol::Udp => unconnected,
        },
        pids: Vec::new(),
        // Inode 0: no process holds it (TIME_WAIT), nor does the uid say
        // anything then.
        uid: (row.inode != 0).then_some(row.uid),
        hidden_owner: false,
    }
}

pub fn snapshot() -> anyhow::Result<Snapshot> {
    let mut entries = Vec::new();
    let mut inodes = Vec::new();
    let mut read = 0;
    for (file, protocol) in [
        ("tcp", Protocol::Tcp),
        ("tcp6", Protocol::Tcp),
        ("udp", Protocol::Udp),
        ("udp6", Protocol::Udp),
    ] {
        let path = format!("/proc/net/{file}");
        let text = match fs::read_to_string(&path) {
            Ok(t) => t,
            // A kernel without IPv6 has no tcp6 and udp6.
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(e).with_context(|| format!("cannot read {path}")),
        };
        read += 1;
        for row in parse_table(&text) {
            entries.push(entry(protocol, &row));
            inodes.push(row.inode);
        }
    }
    if read == 0 {
        anyhow::bail!("cannot read /proc/net/tcp: is /proc mounted?");
    }
    let wanted: HashSet<u64> = inodes.iter().copied().filter(|&i| i != 0).collect();
    let owners = socket_owners(&wanted);
    for (e, inode) in entries.iter_mut().zip(inodes) {
        if inode == 0 {
            continue;
        }
        match owners.get(&inode) {
            Some(pids) => e.pids.clone_from(pids),
            None => e.hidden_owner = true,
        }
    }
    // Every socket is listed: what a process hides is only its name.
    Ok(Snapshot {
        entries,
        unreadable: 0,
    })
}

/// inode → the processes that hold it (lowest PID first), from the links in
/// /proc/<pid>/fd that this user may read.
fn socket_owners(wanted: &HashSet<u64>) -> HashMap<u64, Vec<u32>> {
    let mut owners: HashMap<u64, Vec<u32>> = HashMap::new();
    let Ok(proc_dir) = fs::read_dir("/proc") else {
        return owners;
    };
    for dir in proc_dir.flatten() {
        let Some(pid) = dir.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        // Another user's (without root), or ended meanwhile.
        let Ok(fds) = fs::read_dir(dir.path().join("fd")) else {
            continue;
        };
        for fd in fds.flatten() {
            let Ok(link) = fs::read_link(fd.path()) else {
                continue;
            };
            let Some(inode) = link.to_str().and_then(socket_inode) else {
                continue;
            };
            if wanted.contains(&inode) {
                let pids = owners.entry(inode).or_default();
                if !pids.contains(&pid) {
                    pids.push(pid);
                }
            }
        }
    }
    for pids in owners.values_mut() {
        pids.sort_unstable();
    }
    owners
}

/// "socket:[12345]" → 12345.
fn socket_inode(link: &str) -> Option<u64> {
    link.strip_prefix("socket:[")?
        .strip_suffix(']')?
        .parse()
        .ok()
}

/// Name (/proc/<pid>/comm, readable for every process) and executable
/// (/proc/<pid>/exe, only for this user's processes without root).
pub fn describe(pids: &[u32]) -> HashMap<u32, ProcInfo> {
    pids.iter()
        .map(|&pid| {
            let name = fs::read_to_string(format!("/proc/{pid}/comm"))
                .ok()
                .map(|s| s.trim_end_matches('\n').to_owned())
                .filter(|s| !s.is_empty());
            let path = fs::read_link(format!("/proc/{pid}/exe"))
                .ok()
                .map(|p| p.to_string_lossy().into_owned());
            (pid, ProcInfo { name, path })
        })
        .collect()
}

/// The user name of `uid` (the passwd database, through NSS where glibc has it).
pub fn user_name(uid: u32) -> Option<String> {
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
    let name = unsafe { CStr::from_ptr(pwd.pw_name) };
    Some(name.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Lines as the kernel writes them on a little-endian machine.
    const TCP: &str = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:0277 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 23456 1 0000000000000000 100 0 0 10 0
   1: 0501A8C0:C350 0500000A:1538 01 00000000:00000000 02:000A7F1B 00000000  1000        0 34567 2 0000000000000000 20 4 30 10 -1
   2: 0501A8C0:C351 0E5DB85D:01BB 06 00000000:00000000 03:00001773 00000000     0        0 0 3 0000000000000000
   3: 0501A8C0:C352 0E5DB85D:01BB 02 00000000:00000000 01:00000064 00000002  1000        0 45678 2 0000000000000000 400 0 0 10 -1
   4: 0501A8C0:C353 0E5DB85D:01BB 03 00000000:00000000 00:00000000 00000000  1000        0 0 1
   5: 0501A8C0:C354 0E5DB85D:01BB 04 00000000:00000000 00:00000000 00000000  1000        0 1 1
   6: 0501A8C0:C355 0E5DB85D:01BB 05 00000000:00000000 00:00000000 00000000  1000        0 2 1
   7: 0501A8C0:C356 0E5DB85D:01BB 07 00000000:00000000 00:00000000 00000000  1000        0 3 1
   8: 0501A8C0:C357 0E5DB85D:01BB 08 00000000:00000000 00:00000000 00000000  1000        0 4 1
   9: 0501A8C0:C358 0E5DB85D:01BB 09 00000000:00000000 00:00000000 00000000  1000        0 5 1
  10: 0501A8C0:C359 0E5DB85D:01BB 0B 00000000:00000000 00:00000000 00000000  1000        0 6 1
  11: 0501A8C0:C35A 0E5DB85D:01BB 0C 00000000:00000000 00:00000000 00000000  1000        0 7 1
  12: garbage
";

    const TCP6: &str = "  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 00000000000000000000000000000000:0016 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 11111 1 0000000000000000 100 0 0 10 0
   1: 00000000000000000000000001000000:1538 00000000000000000000000001000000:D431 01 00000000:00000000 00:00000000 00000000   113        0 22222 1 0000000000000000 20 4 0 10 -1
   2: 0000000000000000FFFF00000501A8C0:01BB 0000000000000000FFFF00000500000A:C001 01 00000000:00000000 00:00000000 00000000    33        0 33333 1 0000000000000000 20 4 0 10 -1
   3: B80D0120000000000000000001000000:0050 B80D0120000000000000000002000000:E000 01 00000000:00000000 00:00000000 00000000  1000        0 44444 1 0000000000000000 20 4 0 10 -1
";

    const UDP: &str = "   sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode ref pointer drops
  123: 3500007F:0035 00000000:0000 07 00000000:00000000 00:00000000 00000000   101        0 5555 2 0000000000000000 0
  456: 0501A8C0:D5A1 08080808:0035 01 00000000:00000000 00:00000000 00000000  1000        0 6666 2 0000000000000000 0
";

    const UDP6: &str = "  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode ref pointer drops
  789: 00000000000000000000000000000000:14E9 00000000000000000000000000000000:0000 07 00000000:00000000 00:00000000 00000000   107        0 7777 2 0000000000000000 0
";

    fn sa(s: &str) -> SocketAddr {
        s.parse().unwrap()
    }

    #[test]
    #[cfg(target_endian = "little")]
    fn ipv4_tables() {
        let rows = parse_table(TCP);
        assert_eq!(rows.len(), 12, "the garbage line is skipped");
        assert_eq!(
            rows[0],
            Row {
                local: sa("127.0.0.1:631"),
                remote: sa("0.0.0.0:0"),
                state: LISTEN,
                uid: 0,
                inode: 23456
            }
        );
        let listener = entry(Protocol::Tcp, &rows[0]);
        assert_eq!(
            (listener.state, listener.remote, listener.listening),
            (Some("LISTEN"), None, true)
        );
        assert_eq!(listener.uid, Some(0));
        let conn = entry(Protocol::Tcp, &rows[1]);
        assert_eq!(conn.local, sa("192.168.1.5:50000"));
        assert_eq!(conn.remote, Some(sa("10.0.0.5:5432")));
        assert_eq!(
            (conn.state, conn.listening, conn.uid),
            (Some("ESTABLISHED"), false, Some(1000))
        );
        // TIME_WAIT: no inode, no owner, no uid.
        let tw = entry(Protocol::Tcp, &rows[2]);
        assert_eq!((tw.state, tw.uid), (Some("TIME_WAIT"), None));
        assert_eq!(tw.remote, Some(sa("93.184.93.14:443")));
        let states: Vec<&str> = rows.iter().map(|r| tcp_state(r.state)).collect();
        assert_eq!(
            states,
            [
                "LISTEN",
                "ESTABLISHED",
                "TIME_WAIT",
                "SYN_SENT",
                "SYN_RECV",
                "FIN_WAIT1",
                "FIN_WAIT2",
                "CLOSED",
                "CLOSE_WAIT",
                "LAST_ACK",
                "CLOSING",
                "SYN_RECV"
            ]
        );
        assert_eq!(tcp_state(0x42), "UNKNOWN");
    }

    #[test]
    #[cfg(target_endian = "little")]
    fn ipv6_tables_and_mapped_ipv4() {
        let rows = parse_table(TCP6);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].local, sa("[::]:22"));
        let any = entry(Protocol::Tcp, &rows[0]);
        assert!(any.listening && any.remote.is_none());
        assert_eq!(rows[1].local, sa("[::1]:5432"));
        assert_eq!(rows[1].remote, sa("[::1]:54321"));
        // A dual-stack socket's IPv4 peer.
        assert_eq!(rows[2].local, sa("[::ffff:192.168.1.5]:443"));
        assert_eq!(rows[2].remote, sa("[::ffff:10.0.0.5]:49153"));
        assert_eq!(rows[3].local, sa("[2001:db8::1]:80"));
        assert_eq!(rows[3].remote, sa("[2001:db8::2]:57344"));
    }

    #[test]
    #[cfg(target_endian = "little")]
    fn udp_tables() {
        let rows = parse_table(UDP);
        let bound = entry(Protocol::Udp, &rows[0]);
        assert_eq!(bound.local, sa("127.0.0.53:53"));
        assert_eq!(
            (bound.state, bound.remote, bound.listening),
            (None, None, true)
        );
        let connected = entry(Protocol::Udp, &rows[1]);
        assert_eq!(connected.remote, Some(sa("8.8.8.8:53")));
        assert!(!connected.listening);
        let rows = parse_table(UDP6);
        assert_eq!(rows[0].local, sa("[::]:5353"));
        assert_eq!(rows[0].uid, 107);
        assert!(entry(Protocol::Udp, &rows[0]).listening);
    }

    #[test]
    fn bad_endpoints() {
        for bad in [
            "0100007F",
            "0100007F:",
            "0100007:0050",
            "ZZ00007F:0050",
            "0100007F:10000",
            "",
        ] {
            assert_eq!(parse_endpoint(bad), None, "{bad}");
        }
        assert_eq!(parse_row("   0: 0100007F:0277 00000000:0000 0A"), None);
    }

    #[test]
    fn socket_links() {
        assert_eq!(socket_inode("socket:[12345]"), Some(12345));
        assert_eq!(socket_inode("pipe:[12345]"), None);
        assert_eq!(socket_inode("/dev/null"), None);
        assert_eq!(socket_inode("socket:[]"), None);
    }

    #[test]
    fn users() {
        assert_eq!(user_name(0).as_deref(), Some("root"));
    }
}
