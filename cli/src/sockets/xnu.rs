//! The macOS kernel's (XNU's) lists of TCP and UDP sockets — the sysctls
//! `net.inet.tcp.pcblist_n` and `net.inet.udp.pcblist_n` that `netstat`
//! reads without root — and how they are merged with libproc's. Pure
//! functions over bytes, so the parser is compiled and tested on every
//! system; macos.rs reads the sysctls.
//!
//! A list is a `struct xinpgen` header, then for each socket a group of
//! records — `xinpcb_n` (addresses, ports), `xsocket_n` (the socket: its
//! handle, owner uid, the PID of its last user), two `xsockbuf_n`, an
//! `xsockstat_n` and for TCP an `xtcpcb_n` (the state) — each beginning
//! with its length and kind and padded to 8 bytes, and a closing
//! `xinpgen`. Layouts from xnu's bsd/netinet/in_pcb.h, bsd/sys/socketvar.h
//! and bsd/netinet/tcp_var.h (all `#pragma pack(4)`); the walk is
//! netstat's (network_cmds, netstat.tproj/inet.c). Fields are only ever
//! appended to these structs: a record shorter than the fields read here,
//! or one that runs past the list, means another layout, and the caller
//! falls back to libproc alone.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use super::{Entry, Protocol};

// Record kinds (xgn_kind), bsd/sys/socketvar.h.
const XSO_SOCKET: u32 = 0x001;
const XSO_INPCB: u32 = 0x010;
const XSO_TCPCB: u32 = 0x020;

/// struct xinpgen: xig_len, xig_count, xig_gen, xig_sogen.
const XINPGEN_LEN: usize = 24;

// struct xinpcb_n
const INP_FPORT: usize = 16;
const INP_LPORT: usize = 18;
const INP_GENCNT: usize = 28;
const INP_VFLAG: usize = 44;
const INP_FADDR: usize = 48;
const INP_LADDR: usize = 64;
/// The bytes up to the end of the local address.
const INPCB_NEEDED: usize = INP_LADDR + 16;

// struct xsocket_n
const SO_HANDLE: usize = 8;
const SO_STATE: usize = 26;
const SO_PROTOCOL: usize = 36;
const SO_FAMILY: usize = 40;
const SO_UID: usize = 64;
const SO_LAST_PID: usize = 68;
/// The bytes up to the end of so_last_pid.
const SOCKET_NEEDED: usize = SO_LAST_PID + 4;

// struct xtcpcb_n
const T_STATE: usize = 36;
const TCPCB_NEEDED: usize = T_STATE + 4;

/// inp_vflag (insi_vflag in libproc's in_sockinfo): which IP versions the
/// socket carries.
pub const INP_IPV4: u8 = 0x1;
pub const INP_IPV6: u8 = 0x2;

/// so_state: no descriptor refers to the socket any more (closed and
/// lingering, TIME_WAIT) or yet (a connection not yet accepted).
const SS_NOFDREF: u16 = 0x0001;

// Darwin's numbers, which differ from Linux's (AF_INET6 is 30).
const AF_INET: i32 = 2;
const AF_INET6: i32 = 30;
const IPPROTO_TCP: i32 = 6;
const IPPROTO_UDP: i32 = 17;

/// One socket of the kernel's list.
#[derive(Debug, Clone, PartialEq)]
pub struct PcbSocket {
    /// The kernel's handle for the socket, the same as libproc's soi_so; 0
    /// for a flow of the user-space network stack (Skywalk), which has no
    /// socket in the kernel.
    pub handle: u64,
    /// Without processes: they come from `merge`.
    pub entry: Entry,
    /// The process that last used the socket (netstat -v's `pid`).
    pub last_pid: i32,
    /// No descriptor refers to it: nobody holds it.
    pub no_fd: bool,
}

fn bytes<const N: usize>(b: &[u8], at: usize) -> Option<[u8; N]> {
    b.get(at..at.checked_add(N)?)?.try_into().ok()
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    bytes(b, at).map(u16::from_ne_bytes)
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    bytes(b, at).map(u32::from_ne_bytes)
}

fn i32_at(b: &[u8], at: usize) -> Option<i32> {
    bytes(b, at).map(i32::from_ne_bytes)
}

fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    bytes(b, at).map(u64::from_ne_bytes)
}

/// The kernel pads every record to 8 bytes (ROUNDUP64).
fn padded(len: usize) -> Option<usize> {
    len.checked_add(7).map(|l| l & !7)
}

/// One socket's records, gathered as netstat does: by kind, in any order.
#[derive(Default)]
struct Group<'a> {
    inp: Option<&'a [u8]>,
    so: Option<&'a [u8]>,
    tcp: Option<&'a [u8]>,
}

/// The sockets of one list (`net.inet.tcp.pcblist_n` for `Protocol::Tcp`,
/// `net.inet.udp.pcblist_n` for UDP); Err when the bytes do not have the
/// layout this parser knows.
pub fn parse(buf: &[u8], protocol: Protocol) -> Result<Vec<PcbSocket>, &'static str> {
    let (Some(head_len), Some(count), Some(gen)) = (u32_at(buf, 0), u32_at(buf, 4), u64_at(buf, 8))
    else {
        return Err("shorter than its header");
    };
    let head_len = head_len as usize;
    if head_len < XINPGEN_LEN || head_len > buf.len() {
        return Err("a header of another length");
    }
    let mut out = Vec::new();
    if count == 0 {
        return Ok(out);
    }
    let mut group = Group::default();
    let (mut records, mut groups) = (0usize, 0usize);
    let mut at = padded(head_len).ok_or("a header of another length")?;
    while at < buf.len() {
        let (Some(len), Some(kind)) = (u32_at(buf, at), u32_at(buf, at + 4)) else {
            return Err("a record cut short");
        };
        let len = len as usize;
        // The closing xinpgen (netstat stops at a record this short).
        if len == XINPGEN_LEN {
            break;
        }
        if len < XINPGEN_LEN {
            return Err("a record shorter than any the kernel writes");
        }
        let rec = at
            .checked_add(len)
            .and_then(|end| buf.get(at..end))
            .ok_or("a record past the end of the list")?;
        records += 1;
        // A kind seen twice before its group is complete starts another
        // group: the incomplete one is dropped.
        let slot = match kind {
            XSO_INPCB if len < INPCB_NEEDED => return Err("an xinpcb_n too short"),
            XSO_SOCKET if len < SOCKET_NEEDED => return Err("an xsocket_n too short"),
            XSO_TCPCB if len < TCPCB_NEEDED => return Err("an xtcpcb_n too short"),
            XSO_INPCB => Some(0),
            XSO_SOCKET => Some(1),
            XSO_TCPCB if protocol == Protocol::Tcp => Some(2),
            // Socket buffers, statistics and kinds of later kernels.
            _ => None,
        };
        if let Some(slot) = slot {
            let taken = match slot {
                0 => group.inp.is_some(),
                1 => group.so.is_some(),
                _ => group.tcp.is_some(),
            };
            if taken {
                group = Group::default();
            }
            match slot {
                0 => group.inp = Some(rec),
                1 => group.so = Some(rec),
                _ => group.tcp = Some(rec),
            }
        }
        if let (Some(inp), Some(so)) = (group.inp, group.so) {
            let tcp = group.tcp;
            if protocol == Protocol::Udp || tcp.is_some() {
                groups += 1;
                out.extend(socket(inp, so, tcp, protocol, gen));
                group = Group::default();
            }
        }
        at = padded(len)
            .and_then(|l| at.checked_add(l))
            .ok_or("a record past the end of the list")?;
    }
    if records > 0 && groups == 0 {
        return Err("records, but no socket made of them");
    }
    Ok(out)
}

/// One complete group as an entry; None for one netstat skips too.
fn socket(
    inp: &[u8],
    so: &[u8],
    tcp: Option<&[u8]>,
    protocol: Protocol,
    gen: u64,
) -> Option<PcbSocket> {
    let want = match protocol {
        Protocol::Tcp => IPPROTO_TCP,
        Protocol::Udp => IPPROTO_UDP,
    };
    if i32_at(so, SO_PROTOCOL)? != want {
        return None;
    }
    // Freed while the kernel copied the list out.
    if u64_at(inp, INP_GENCNT)? > gen {
        return None;
    }
    let vflag = *inp.get(INP_VFLAG)?;
    if vflag & (INP_IPV4 | INP_IPV6) == 0 {
        return None;
    }
    let v6_socket = match i32_at(so, SO_FAMILY)? {
        AF_INET => false,
        AF_INET6 => true,
        // A user-space flow names no family: its flags say it.
        _ => vflag & INP_IPV4 == 0,
    };
    let local = SocketAddr::new(
        address(&bytes(inp, INP_LADDR)?, vflag, v6_socket),
        u16::from_be(u16_at(inp, INP_LPORT)?),
    );
    let remote = SocketAddr::new(
        address(&bytes(inp, INP_FADDR)?, vflag, v6_socket),
        u16::from_be(u16_at(inp, INP_FPORT)?),
    );
    let state = match tcp {
        Some(t) => Some(i32_at(t, T_STATE)?),
        None => None,
    };
    let unconnected = remote.ip().is_unspecified() && remote.port() == 0;
    let listening = match state {
        Some(s) => s == TCPS_LISTEN,
        None => unconnected,
    };
    let handle = u64_at(so, SO_HANDLE)?;
    Some(PcbSocket {
        handle,
        entry: Entry {
            protocol,
            local,
            remote: (!unconnected && !listening).then_some(remote),
            state: state.map(tcp_state),
            listening,
            pids: Vec::new(),
            // A user-space flow has no socket, so no owner.
            uid: (handle != 0).then(|| u32_at(so, SO_UID)).flatten(),
            hidden_owner: false,
        },
        last_pid: i32_at(so, SO_LAST_PID)?,
        no_fd: u16_at(so, SO_STATE)? & SS_NOFDREF != 0,
    })
}

const TCPS_LISTEN: i32 = 1;

/// TCPS_* (netinet/tcp_fsm.h; libproc's TSI_S_* are the same numbers).
pub fn tcp_state(s: i32) -> &'static str {
    match s {
        0 => "CLOSED",
        1 => "LISTEN",
        2 => "SYN_SENT",
        3 => "SYN_RECV",
        4 => "ESTABLISHED",
        5 => "CLOSE_WAIT",
        6 => "FIN_WAIT1",
        7 => "CLOSING",
        8 => "LAST_ACK",
        9 => "FIN_WAIT2",
        10 => "TIME_WAIT",
        _ => "UNKNOWN",
    }
}

/// An address as the kernel keeps it (`union { struct in_addr_4in6;
/// struct in6_addr; }`, IPv4 in the last four bytes). An IPv6 socket that
/// carries IPv4 (a dual-stack server's IPv4 client) is shown IPv4-mapped,
/// as on Linux.
pub fn address(raw: &[u8; 16], vflag: u8, v6_socket: bool) -> IpAddr {
    if vflag & INP_IPV4 != 0 && (vflag & INP_IPV6 == 0 || !v6_socket) {
        let v4 = Ipv4Addr::new(raw[12], raw[13], raw[14], raw[15]);
        if v6_socket {
            v4.to_ipv6_mapped().into()
        } else {
            v4.into()
        }
    } else {
        Ipv6Addr::from(*raw).into()
    }
}

/// Every socket of the kernel's lists, with its processes: one libproc
/// found (`fds`, by handle) keeps the processes that hold it — exact, every
/// one of them. Another gets the process that last used it if that still
/// runs (`alive`), none when no descriptor refers to it (TIME_WAIT, a
/// connection not yet accepted), PID 0 for the kernel's own, and is
/// unnamed (`hidden_owner`) when its last user has exited (another process
/// inherited it: without root, it cannot be found). libproc's sockets the
/// lists lack (opened meanwhile) are added.
///
/// None when libproc's handles are nowhere in the lists, so they cannot be
/// compared: then libproc's list stands alone.
pub fn merge(
    fds: &[(u64, Entry)],
    pcb: Vec<PcbSocket>,
    alive: impl Fn(u32) -> bool,
) -> Option<Vec<Entry>> {
    let index: HashMap<u64, usize> = fds
        .iter()
        .enumerate()
        .filter(|(_, (h, _))| *h != 0)
        .map(|(i, (h, _))| (*h, i))
        .collect();
    let mut used = vec![false; fds.len()];
    let mut out = Vec::with_capacity(pcb.len() + fds.len());
    for s in pcb {
        let found = if s.handle == 0 {
            None
        } else {
            index.get(&s.handle).copied()
        };
        if let Some(i) = found {
            if !used[i] {
                used[i] = true;
                let mut e = fds[i].1.clone();
                e.uid = s.entry.uid;
                out.push(e);
            }
            continue;
        }
        let mut e = s.entry;
        if !s.no_fd {
            match u32::try_from(s.last_pid) {
                Ok(0) => e.pids = vec![0],
                Ok(pid) if alive(pid) => e.pids = vec![pid],
                _ => e.hidden_owner = true,
            }
        }
        out.push(e);
    }
    if !index.is_empty() && !used.contains(&true) {
        return None;
    }
    out.extend(
        fds.iter()
            .zip(&used)
            .filter(|(_, used)| !**used)
            .map(|((_, e), _)| e.clone()),
    );
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const XSO_RCVBUF: u32 = 0x002;
    const XSO_SNDBUF: u32 = 0x004;
    const XSO_STATS: u32 = 0x008;

    /// A record as the kernel writes it: its length and kind, the fields,
    /// zeros up to `len`, padding to 8 bytes.
    fn record(out: &mut Vec<u8>, len: usize, kind: u32, fields: &[(usize, &[u8])]) {
        let start = out.len();
        out.resize(start + len, 0);
        out[start..start + 4].copy_from_slice(&(len as u32).to_ne_bytes());
        out[start + 4..start + 8].copy_from_slice(&kind.to_ne_bytes());
        for (at, b) in fields {
            out[start + at..start + at + b.len()].copy_from_slice(b);
        }
        out.resize(padded(out.len()).unwrap(), 0);
    }

    fn header(out: &mut Vec<u8>, count: u32, gen: u64) {
        out.extend((XINPGEN_LEN as u32).to_ne_bytes());
        out.extend(count.to_ne_bytes());
        out.extend(gen.to_ne_bytes());
        out.extend(0u64.to_ne_bytes());
    }

    struct Pcb {
        local: SocketAddr,
        remote: SocketAddr,
        /// For an IPv6 socket: IPV4, IPV6 or both.
        vflag: u8,
        family: i32,
        protocol: i32,
        state: Option<i32>,
        handle: u64,
        so_state: u16,
        uid: u32,
        last_pid: i32,
        gencnt: u64,
    }

    fn pcb(local: &str, remote: &str) -> Pcb {
        let local: SocketAddr = local.parse().unwrap();
        Pcb {
            local,
            remote: remote.parse().unwrap(),
            vflag: if local.is_ipv4() { INP_IPV4 } else { INP_IPV6 },
            family: if local.is_ipv4() { AF_INET } else { AF_INET6 },
            protocol: IPPROTO_TCP,
            state: Some(4),
            handle: 0x1000,
            so_state: 0,
            uid: 501,
            last_pid: 700,
            gencnt: 5,
        }
    }

    fn raw(ip: IpAddr) -> [u8; 16] {
        match ip {
            IpAddr::V4(v4) => {
                let mut r = [0u8; 16];
                r[12..].copy_from_slice(&v4.octets());
                r
            }
            IpAddr::V6(v6) => v6.octets(),
        }
    }

    /// One socket's group in the kernel's order (in_pcblist.c).
    fn group(out: &mut Vec<u8>, p: &Pcb) {
        record(
            out,
            104,
            XSO_INPCB,
            &[
                (INP_FPORT, &p.remote.port().to_be().to_ne_bytes()),
                (INP_LPORT, &p.local.port().to_be().to_ne_bytes()),
                (INP_GENCNT, &p.gencnt.to_ne_bytes()),
                (INP_VFLAG, &[p.vflag]),
                (INP_FADDR, &raw(p.remote.ip())),
                (INP_LADDR, &raw(p.local.ip())),
            ],
        );
        record(
            out,
            104,
            XSO_SOCKET,
            &[
                (SO_HANDLE, &p.handle.to_ne_bytes()),
                (SO_STATE, &p.so_state.to_ne_bytes()),
                (SO_PROTOCOL, &p.protocol.to_ne_bytes()),
                (SO_FAMILY, &p.family.to_ne_bytes()),
                (SO_UID, &p.uid.to_ne_bytes()),
                (SO_LAST_PID, &p.last_pid.to_ne_bytes()),
            ],
        );
        record(out, 32, XSO_RCVBUF, &[]);
        record(out, 32, XSO_SNDBUF, &[]);
        record(out, 136, XSO_STATS, &[]);
        if let Some(s) = p.state {
            // 204 bytes, padded to 208.
            record(out, 204, XSO_TCPCB, &[(T_STATE, &s.to_ne_bytes())]);
        }
    }

    fn list(count: u32, groups: &[&Pcb]) -> Vec<u8> {
        let mut b = Vec::new();
        header(&mut b, count, 10);
        for p in groups {
            group(&mut b, p);
        }
        header(&mut b, count, 11);
        b
    }

    fn sa(s: &str) -> SocketAddr {
        s.parse().unwrap()
    }

    #[test]
    fn tcp_list() {
        let mut listener = pcb("127.0.0.1:8080", "0.0.0.0:0");
        listener.state = Some(1);
        listener.last_pid = 812;
        // A dual-stack listener: an IPv6 socket that also carries IPv4.
        let mut dual = pcb("[::]:22", "[::]:0");
        dual.state = Some(1);
        dual.vflag = INP_IPV4 | INP_IPV6;
        dual.handle = 0x2000;
        dual.uid = 0;
        dual.last_pid = 1;
        // A dual-stack server's IPv4 client.
        let mut mapped = pcb("[::ffff:192.168.1.5]:22", "[::ffff:10.0.0.7]:50000");
        mapped.vflag = INP_IPV4;
        mapped.handle = 0x3000;
        let mut closed = pcb("192.168.1.5:50001", "93.184.215.14:443");
        closed.state = Some(10);
        closed.so_state = SS_NOFDREF;
        closed.handle = 0x4000;
        // Freed while the list was copied out: skipped, as by netstat.
        let mut freed = pcb("192.168.1.5:50002", "93.184.215.14:443");
        freed.gencnt = 11;
        let mut b = list(5, &[&listener, &dual, &mapped, &closed, &freed]);
        // A record of a kind this parser does not know, before the end.
        let end = b.len() - XINPGEN_LEN;
        let mut unknown = Vec::new();
        record(&mut unknown, 44, 0x400, &[]);
        b.splice(end..end, unknown);

        let got = parse(&b, Protocol::Tcp).unwrap();
        assert_eq!(got.len(), 4, "{got:?}");
        let l = &got[0];
        assert_eq!((l.handle, l.last_pid, l.no_fd), (0x1000, 812, false));
        assert_eq!(l.entry.local, sa("127.0.0.1:8080"));
        assert_eq!(
            (l.entry.state, l.entry.listening, l.entry.remote),
            (Some("LISTEN"), true, None)
        );
        assert_eq!(l.entry.uid, Some(501));
        assert_eq!(got[1].entry.local, sa("[::]:22"));
        assert_eq!(got[1].entry.uid, Some(0));
        let m = &got[2].entry;
        assert_eq!(m.local, sa("[::ffff:192.168.1.5]:22"));
        assert_eq!(m.remote, Some(sa("[::ffff:10.0.0.7]:50000")));
        assert_eq!((m.state, m.listening), (Some("ESTABLISHED"), false));
        assert!(got[3].no_fd);
        assert_eq!(got[3].entry.state, Some("TIME_WAIT"));
        assert_eq!(got[3].entry.remote, Some(sa("93.184.215.14:443")));
    }

    #[test]
    fn udp_list() {
        let mut bound = pcb("0.0.0.0:5353", "0.0.0.0:0");
        bound.protocol = IPPROTO_UDP;
        bound.state = None;
        bound.uid = 65;
        bound.last_pid = 401;
        let mut connected = pcb("192.168.1.5:55000", "1.1.1.1:53");
        connected.protocol = IPPROTO_UDP;
        connected.state = None;
        connected.handle = 0x5000;
        // A flow of the user-space network stack: no socket, no family.
        let mut flow = pcb("[2001:db8::5]:60000", "[2001:db8::1]:443");
        flow.protocol = IPPROTO_UDP;
        flow.state = None;
        flow.family = 0;
        flow.handle = 0;
        flow.uid = 0;
        flow.last_pid = 902;
        // A TCP socket in the UDP list: skipped.
        let stray = pcb("127.0.0.1:1", "127.0.0.1:2");
        let b = list(4, &[&bound, &connected, &flow, &stray]);
        let got = parse(&b, Protocol::Udp).unwrap();
        assert_eq!(got.len(), 3, "{got:?}");
        let u = &got[0].entry;
        assert_eq!(
            (u.protocol, u.local, u.remote, u.state, u.listening),
            (Protocol::Udp, sa("0.0.0.0:5353"), None, None, true)
        );
        assert_eq!((u.uid, got[0].last_pid), (Some(65), 401));
        let c = &got[1].entry;
        assert_eq!((c.remote, c.listening), (Some(sa("1.1.1.1:53")), false));
        let f = &got[2];
        assert_eq!((f.handle, f.last_pid, f.entry.uid), (0, 902, None));
        assert_eq!(f.entry.local, sa("[2001:db8::5]:60000"));
    }

    #[test]
    fn layouts_it_does_not_know() {
        let p = pcb("127.0.0.1:8080", "0.0.0.0:0");
        let good = list(1, &[&p]);
        assert_eq!(parse(&good, Protocol::Tcp).unwrap().len(), 1);
        // No sockets at all: the header alone.
        let mut empty = Vec::new();
        header(&mut empty, 0, 1);
        assert_eq!(parse(&empty, Protocol::Tcp), Ok(Vec::new()));

        assert!(parse(&good[..20], Protocol::Tcp).is_err());
        // A header longer than the list.
        let mut b = good.clone();
        b[..4].copy_from_slice(&10_000u32.to_ne_bytes());
        assert!(parse(&b, Protocol::Tcp).is_err());
        // Cut inside a record.
        assert_eq!(
            parse(&good[..XINPGEN_LEN + 60], Protocol::Tcp),
            Err("a record past the end of the list")
        );
        assert_eq!(
            parse(&good[..XINPGEN_LEN + 4], Protocol::Tcp),
            Err("a record cut short")
        );
        // A record length that would run past the list (or overflow).
        let mut b = good.clone();
        b[XINPGEN_LEN..XINPGEN_LEN + 4].copy_from_slice(&u32::MAX.to_ne_bytes());
        assert!(parse(&b, Protocol::Tcp).is_err());
        // An xinpcb_n too short for the addresses.
        let mut b = Vec::new();
        header(&mut b, 1, 10);
        record(&mut b, 40, XSO_INPCB, &[]);
        assert_eq!(parse(&b, Protocol::Tcp), Err("an xinpcb_n too short"));
        // A record shorter than any the kernel writes.
        let mut b = Vec::new();
        header(&mut b, 1, 10);
        record(&mut b, 16, XSO_STATS, &[]);
        assert!(parse(&b, Protocol::Tcp).is_err());
        // Records, none of a kind it knows: renumbered kinds.
        let mut b = Vec::new();
        header(&mut b, 1, 10);
        record(&mut b, 104, 0x4000, &[]);
        record(&mut b, 104, 0x8000, &[]);
        header(&mut b, 1, 10);
        assert_eq!(
            parse(&b, Protocol::Tcp),
            Err("records, but no socket made of them")
        );
    }

    #[test]
    fn an_incomplete_group_is_dropped() {
        let a = pcb("127.0.0.1:1000", "0.0.0.0:0");
        let mut b = Vec::new();
        header(&mut b, 2, 10);
        // An xinpcb_n alone, then a whole group.
        record(&mut b, 104, XSO_INPCB, &[]);
        group(&mut b, &a);
        header(&mut b, 2, 10);
        let got = parse(&b, Protocol::Tcp).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].entry.local, sa("127.0.0.1:1000"));
    }

    #[test]
    fn addresses() {
        let mut raw = [0u8; 16];
        raw[12..].copy_from_slice(&[192, 168, 1, 5]);
        assert_eq!(
            address(&raw, INP_IPV4, false),
            "192.168.1.5".parse::<IpAddr>().unwrap()
        );
        assert_eq!(
            address(&raw, INP_IPV4, true),
            "::ffff:192.168.1.5".parse::<IpAddr>().unwrap()
        );
        let any = [0u8; 16];
        assert_eq!(
            address(&any, INP_IPV4 | INP_IPV6, true),
            "::".parse::<IpAddr>().unwrap()
        );
        assert_eq!(tcp_state(4), "ESTABLISHED");
        assert_eq!(tcp_state(42), "UNKNOWN");
    }

    fn entry(local: &str, pids: &[u32]) -> Entry {
        Entry {
            protocol: Protocol::Tcp,
            local: sa(local),
            remote: None,
            state: Some("LISTEN"),
            listening: true,
            pids: pids.to_vec(),
            uid: None,
            hidden_owner: false,
        }
    }

    fn kernel(handle: u64, local: &str, last_pid: i32, no_fd: bool) -> PcbSocket {
        let mut e = entry(local, &[]);
        e.uid = Some(if handle == 0 { 0 } else { 501 });
        PcbSocket {
            handle,
            entry: e,
            last_pid,
            no_fd,
        }
    }

    #[test]
    fn merged_with_libproc() {
        let fds = vec![
            // A forked server's listener, held by two processes.
            (0xa, entry("0.0.0.0:80", &[812, 813])),
            // Opened after the lists were read.
            (0xb, entry("127.0.0.1:9000", &[900])),
        ];
        let pcb = vec![
            kernel(0xa, "0.0.0.0:80", 813, false),
            // Other users' processes: running, exited.
            kernel(0xc, "0.0.0.0:5353", 401, false),
            kernel(0xd, "0.0.0.0:22", 77, false),
            // Nobody holds it; the kernel's own; a user-space flow.
            kernel(0xe, "192.168.1.5:50000", 700, true),
            kernel(0xf, "192.168.1.5:50001", 0, false),
            kernel(0, "[2001:db8::5]:60000", 902, false),
        ];
        let got = merge(&fds, pcb, |pid| pid != 77).unwrap();
        let by = |local: &str| got.iter().find(|e| e.local == sa(local)).unwrap();
        let web = by("0.0.0.0:80");
        assert_eq!((web.pids.as_slice(), web.uid), (&[812, 813][..], Some(501)));
        assert_eq!(by("0.0.0.0:5353").pids, [401]);
        let gone = by("0.0.0.0:22");
        assert!(gone.pids.is_empty() && gone.hidden_owner, "{gone:?}");
        let closed = by("192.168.1.5:50000");
        assert!(closed.pids.is_empty() && !closed.hidden_owner);
        assert_eq!(by("192.168.1.5:50001").pids, [0]);
        assert_eq!(by("[2001:db8::5]:60000").pids, [902]);
        let late = by("127.0.0.1:9000");
        assert_eq!((late.pids.as_slice(), late.uid), (&[900][..], None));
        assert_eq!(got.len(), 7);

        // libproc's handles nowhere in the lists: not comparable.
        let other = vec![kernel(0x99, "0.0.0.0:80", 813, false)];
        assert_eq!(merge(&fds, other, |_| true), None);
        // No sockets of this user's: nothing to compare.
        let alone = merge(&[], vec![kernel(0xc, "0.0.0.0:5353", 401, false)], |_| true);
        assert_eq!(alone.unwrap()[0].pids, [401]);
    }
}
