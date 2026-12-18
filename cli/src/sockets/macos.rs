//! macOS: libproc, as lsof does — every process's descriptors
//! (PROC_PIDLISTFDS), and for each socket its addresses and TCP state
//! (PROC_PIDFDSOCKETINFO). Another user's process answers EPERM without
//! root: its sockets are not listed but counted.

use std::collections::HashMap;
use std::ffi::{c_int, c_void};
use std::io;
use std::mem::{size_of, zeroed};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use anyhow::Context;

use super::{Entry, ProcInfo, Protocol, Snapshot};

// sys/proc_info.h
const PROC_ALL_PIDS: u32 = 1;
const PROC_PIDFDSOCKETINFO: c_int = 3;
const SOCKINFO_IN: c_int = 1;
const SOCKINFO_TCP: c_int = 2;
const INI_IPV4: u8 = 0x1;
const INI_IPV6: u8 = 0x2;
const TSI_S_LISTEN: c_int = 1;

#[allow(dead_code)] // the kernel's layout: every field, read or not
#[repr(C)]
struct ProcFileInfo {
    fi_openflags: u32,
    fi_status: u32,
    fi_offset: i64,
    fi_type: i32,
    fi_guardflags: u32,
}

#[allow(dead_code)] // the kernel's layout: every field, read or not
#[repr(C)]
struct VinfoStat {
    vst_dev: u32,
    vst_mode: u16,
    vst_nlink: u16,
    vst_ino: u64,
    vst_uid: u32,
    vst_gid: u32,
    /// atime, mtime, ctime, birthtime, each with its nanoseconds.
    vst_times: [i64; 8],
    vst_size: i64,
    vst_blocks: i64,
    vst_blksize: i32,
    vst_flags: u32,
    vst_gen: u32,
    vst_rdev: u32,
    vst_qspare: [i64; 2],
}

#[allow(dead_code)] // the kernel's layout: every field, read or not
#[repr(C)]
struct SockbufInfo {
    sbi_cc: u32,
    sbi_hiwat: u32,
    sbi_mbcnt: u32,
    sbi_mbmax: u32,
    sbi_lowat: u32,
    sbi_flags: i16,
    sbi_timeo: i16,
}

/// struct in_sockinfo. The addresses are `union { struct in4in6_addr;
/// struct in6_addr; }`: IPv4 in the last four bytes.
#[allow(dead_code)] // the kernel's layout: every field, read or not
#[repr(C)]
#[derive(Clone, Copy)]
struct InSockInfo {
    insi_fport: c_int,
    insi_lport: c_int,
    insi_gencnt: u64,
    insi_flags: u32,
    insi_flow: u32,
    insi_vflag: u8,
    insi_ip_ttl: u8,
    rfu_1: u32,
    insi_faddr: [u8; 16],
    insi_laddr: [u8; 16],
    insi_v4_tos: u8,
    insi_v6: InSockInfoV6,
}

#[allow(dead_code)] // the kernel's layout: every field, read or not
#[repr(C)]
#[derive(Clone, Copy)]
struct InSockInfoV6 {
    in6_hlim: u8,
    in6_cksum: c_int,
    in6_ifindex: u16,
    in6_hops: i16,
}

#[allow(dead_code)] // the kernel's layout: every field, read or not
#[repr(C)]
#[derive(Clone, Copy)]
struct TcpSockInfo {
    tcpsi_ini: InSockInfo,
    tcpsi_state: c_int,
    tcpsi_timer: [c_int; 4],
    tcpsi_mss: c_int,
    tcpsi_flags: u32,
    rfu_1: u32,
    tcpsi_tp: u64,
}

/// soi_proto: the largest member (un_sockinfo) is 528 bytes.
#[allow(dead_code)] // the kernel's layout: every field, read or not
#[repr(C)]
union SoiProto {
    pri_in: InSockInfo,
    pri_tcp: TcpSockInfo,
    max: [u64; 66],
}

#[allow(dead_code)] // the kernel's layout: every field, read or not
#[repr(C)]
struct SocketInfo {
    soi_stat: VinfoStat,
    soi_so: u64,
    soi_pcb: u64,
    soi_type: c_int,
    soi_protocol: c_int,
    soi_family: c_int,
    soi_options: i16,
    soi_linger: i16,
    soi_state: i16,
    soi_qlen: i16,
    soi_incqlen: i16,
    soi_qlimit: i16,
    soi_timeo: i16,
    soi_error: u16,
    soi_oobmark: u32,
    soi_rcv: SockbufInfo,
    soi_snd: SockbufInfo,
    soi_kind: c_int,
    rfu_1: u32,
    soi_proto: SoiProto,
}

#[allow(dead_code)] // the kernel's layout: every field, read or not
#[repr(C)]
struct SocketFdInfo {
    pfi: ProcFileInfo,
    psi: SocketInfo,
}

// The layout of the kernel's struct socket_fdinfo.
const _: () = assert!(size_of::<InSockInfo>() == 80);
const _: () = assert!(size_of::<TcpSockInfo>() == 120);
const _: () = assert!(std::mem::offset_of!(SocketInfo, soi_proto) == 240);
const _: () = assert!(size_of::<SocketFdInfo>() == 792);

/// Room beyond the struct, should a newer kernel's be larger.
#[allow(dead_code)] // the kernel's layout: every field, read or not
#[repr(C)]
struct SocketFdBuf {
    info: SocketFdInfo,
    spare: [u64; 64],
}

/// The bytes up to the end of soi_proto's TCP member: less means another
/// layout.
const NEEDED: c_int = (size_of::<ProcFileInfo>() + 240 + size_of::<TcpSockInfo>()) as c_int;

fn errno() -> c_int {
    io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

fn clear_errno() {
    // SAFETY: errno of this thread.
    unsafe { *libc::__error() = 0 };
}

pub fn snapshot() -> anyhow::Result<Snapshot> {
    let mut entries: Vec<Entry> = Vec::new();
    // A socket shared by several processes (a forked server) is one entry.
    let mut seen: HashMap<u64, usize> = HashMap::new();
    let mut unreadable = 0;
    for pid in all_pids().context("cannot list processes")? {
        let fds = match descriptors(pid) {
            Ok(fds) => fds,
            Err(e) if e == libc::EPERM => {
                unreadable += 1;
                continue;
            }
            // Ended meanwhile.
            Err(_) => continue,
        };
        for fd in fds
            .iter()
            .filter(|f| f.proc_fdtype == libc::PROX_FDTYPE_SOCKET as u32)
        {
            let Some((handle, mut entry)) = socket(pid, fd.proc_fd) else {
                continue;
            };
            let pid = pid as u32;
            if handle != 0 {
                if let Some(&i) = seen.get(&handle) {
                    if !entries[i].pids.contains(&pid) {
                        entries[i].pids.push(pid);
                    }
                    continue;
                }
                seen.insert(handle, entries.len());
            }
            entry.pids.push(pid);
            entries.push(entry);
        }
    }
    for e in &mut entries {
        e.pids.sort_unstable();
    }
    Ok(Snapshot {
        entries,
        unreadable,
    })
}

fn all_pids() -> io::Result<Vec<c_int>> {
    // SAFETY: a null buffer asks for the size in bytes.
    let bytes = unsafe { libc::proc_listpids(PROC_ALL_PIDS, 0, std::ptr::null_mut(), 0) };
    if bytes <= 0 {
        return Err(io::Error::last_os_error());
    }
    // Room for processes started meanwhile.
    let mut pids: Vec<c_int> = vec![0; bytes as usize / size_of::<c_int>() + 64];
    let size = (pids.len() * size_of::<c_int>()) as c_int;
    // SAFETY: the buffer holds `size` bytes.
    let bytes = unsafe { libc::proc_listpids(PROC_ALL_PIDS, 0, pids.as_mut_ptr().cast(), size) };
    if bytes <= 0 {
        return Err(io::Error::last_os_error());
    }
    pids.truncate(bytes as usize / size_of::<c_int>());
    pids.retain(|&p| p > 0);
    Ok(pids)
}

/// A process's descriptors, or the errno that refused them.
fn descriptors(pid: c_int) -> Result<Vec<libc::proc_fdinfo>, c_int> {
    let item = size_of::<libc::proc_fdinfo>();
    clear_errno();
    // SAFETY: a null buffer asks for the size in bytes.
    let bytes =
        unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0) };
    if bytes <= 0 {
        return match errno() {
            0 => Ok(Vec::new()),
            e => Err(e),
        };
    }
    let n = bytes as usize / item + 16;
    // SAFETY: proc_fdinfo is two integers: all-zero is valid.
    let mut fds: Vec<libc::proc_fdinfo> = vec![unsafe { zeroed() }; n];
    clear_errno();
    // SAFETY: the buffer holds n items.
    let bytes = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDLISTFDS,
            0,
            fds.as_mut_ptr().cast::<c_void>(),
            (n * item) as c_int,
        )
    };
    if bytes <= 0 {
        return match errno() {
            0 => Ok(Vec::new()),
            e => Err(e),
        };
    }
    fds.truncate(bytes as usize / item);
    Ok(fds)
}

/// The socket behind one descriptor, with the kernel's handle for it (the
/// same in every process that shares it); None for other kinds of socket.
fn socket(pid: c_int, fd: c_int) -> Option<(u64, Entry)> {
    // SAFETY: plain integers and byte arrays: all-zero is valid.
    let mut buf: SocketFdBuf = unsafe { zeroed() };
    // SAFETY: the buffer holds the size given.
    let got = unsafe {
        libc::proc_pidfdinfo(
            pid,
            fd,
            PROC_PIDFDSOCKETINFO,
            (&raw mut buf).cast::<c_void>(),
            size_of::<SocketFdBuf>() as c_int,
        )
    };
    if got < NEEDED {
        return None;
    }
    let si = &buf.info.psi;
    let v6 = match si.soi_family {
        libc::AF_INET => false,
        libc::AF_INET6 => true,
        _ => return None,
    };
    // SAFETY: soi_kind says which member the kernel filled; every member
    // is plain data.
    let (ini, protocol, state) = unsafe {
        match si.soi_kind {
            SOCKINFO_TCP => (
                si.soi_proto.pri_tcp.tcpsi_ini,
                Protocol::Tcp,
                Some(si.soi_proto.pri_tcp.tcpsi_state),
            ),
            SOCKINFO_IN if si.soi_protocol == libc::IPPROTO_UDP => {
                (si.soi_proto.pri_in, Protocol::Udp, None)
            }
            _ => return None,
        }
    };
    let local = SocketAddr::new(
        address(&ini.insi_laddr, ini.insi_vflag, v6),
        port(ini.insi_lport),
    );
    let remote = SocketAddr::new(
        address(&ini.insi_faddr, ini.insi_vflag, v6),
        port(ini.insi_fport),
    );
    let unconnected = remote.ip().is_unspecified() && remote.port() == 0;
    let listening = match state {
        Some(s) => s == TSI_S_LISTEN,
        None => unconnected,
    };
    Some((
        si.soi_so,
        Entry {
            protocol,
            local,
            remote: (!unconnected && !listening).then_some(remote),
            state: state.map(tcp_state),
            listening,
            pids: Vec::new(),
            uid: None,
            hidden_owner: false,
        },
    ))
}

/// Ports are in network byte order.
fn port(p: c_int) -> u16 {
    u16::from_be(p as u16)
}

/// An IPv6 socket that carries IPv4 (a dual-stack server's IPv4 client)
/// keeps IPv4 in the last four bytes: shown IPv4-mapped, as on Linux.
fn address(raw: &[u8; 16], vflag: u8, v6_socket: bool) -> IpAddr {
    if vflag & INI_IPV4 != 0 && (vflag & INI_IPV6 == 0 || !v6_socket) {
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

/// TSI_S_* in netinet/tcp_fsm.h order.
fn tcp_state(s: c_int) -> &'static str {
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

/// Name (proc_name) and executable (proc_pidpath).
pub fn describe(pids: &[u32]) -> HashMap<u32, ProcInfo> {
    pids.iter()
        .map(|&pid| {
            let mut path = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
            // SAFETY: the buffer holds the size given.
            let n = unsafe {
                libc::proc_pidpath(pid as c_int, path.as_mut_ptr().cast(), path.len() as u32)
            };
            let path = (n > 0).then(|| String::from_utf8_lossy(&path[..n as usize]).into_owned());
            let mut name = [0u8; 256];
            // SAFETY: the buffer holds the size given.
            let n = unsafe {
                libc::proc_name(pid as c_int, name.as_mut_ptr().cast(), name.len() as u32)
            };
            let name = (n > 0).then(|| String::from_utf8_lossy(&name[..n as usize]).into_owned());
            (pid, ProcInfo { name, path })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_ports() {
        let mut raw = [0u8; 16];
        raw[12..].copy_from_slice(&[192, 168, 1, 5]);
        assert_eq!(
            address(&raw, INI_IPV4, false),
            "192.168.1.5".parse::<IpAddr>().unwrap()
        );
        assert_eq!(
            address(&raw, INI_IPV4, true),
            "::ffff:192.168.1.5".parse::<IpAddr>().unwrap()
        );
        let any = [0u8; 16];
        assert_eq!(
            address(&any, INI_IPV4 | INI_IPV6, true),
            "::".parse::<IpAddr>().unwrap()
        );
        assert_eq!(port(i32::from(443u16.to_be())), 443);
        assert_eq!(tcp_state(4), "ESTABLISHED");
    }
}
