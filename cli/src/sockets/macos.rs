//! macOS: two sources, neither needs root.
//!
//! - The kernel's lists of TCP and UDP sockets (sysctl
//!   `net.inet.tcp.pcblist_n`, `net.inet.udp.pcblist_n`, what `netstat`
//!   reads): every socket of the machine with its addresses, TCP state,
//!   owner uid and the PID of the process that last used it — other users'
//!   included (parsed in xnu.rs).
//! - libproc, as lsof does: every process's descriptors (PROC_PIDLISTFDS)
//!   and for each socket its addresses and TCP state
//!   (PROC_PIDFDSOCKETINFO). It says exactly which processes hold a socket
//!   (all of a forked server's), but another user's process answers EPERM
//!   without root.
//!
//! A socket in both (the same kernel handle) takes libproc's processes;
//! one only in the lists, its last user's. Should the lists not be
//! readable or have a layout xnu.rs does not know, libproc alone: other
//! users' processes are then counted, their sockets missing.

use std::collections::HashMap;
use std::ffi::{c_int, c_void, CStr};
use std::io;
use std::mem::{size_of, zeroed};
use std::net::SocketAddr;

use anyhow::Context;

use super::xnu::{self, address, tcp_state};
use super::{Entry, ProcInfo, Protocol, Snapshot};

// sys/proc_info.h
const PROC_ALL_PIDS: u32 = 1;
const PROC_PIDFDSOCKETINFO: c_int = 3;
const SOCKINFO_IN: c_int = 1;
const SOCKINFO_TCP: c_int = 2;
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
    // The lists first: a socket opened while libproc walks the processes
    // is then still found, with its exact owner.
    let pcb = pcb_sockets();
    let (fds, unreadable) = libproc_sockets()?;
    if let Some(entries) = pcb.and_then(|pcb| xnu::merge(&fds, pcb, alive)) {
        return Ok(Snapshot {
            entries,
            unreadable: 0,
        });
    }
    Ok(Snapshot {
        entries: fds.into_iter().map(|(_, e)| e).collect(),
        unreadable,
    })
}

/// Every socket of the kernel's TCP and UDP lists; None when a list cannot
/// be read or has a layout xnu.rs does not know.
pub fn pcb_sockets() -> Option<Vec<xnu::PcbSocket>> {
    let mut all = Vec::new();
    for (name, protocol) in [
        (c"net.inet.tcp.pcblist_n", Protocol::Tcp),
        (c"net.inet.udp.pcblist_n", Protocol::Udp),
    ] {
        let buf = sysctl(name).ok()?;
        all.extend(xnu::parse(&buf, protocol).ok()?);
    }
    Some(all)
}

/// A sysctl's value, asked for again while it grows between the calls.
fn sysctl(name: &CStr) -> io::Result<Vec<u8>> {
    for _ in 0..8 {
        let mut len: libc::size_t = 0;
        // SAFETY: a null buffer asks for the size.
        let rc = unsafe {
            libc::sysctlbyname(
                name.as_ptr(),
                std::ptr::null_mut(),
                &mut len,
                std::ptr::null_mut(),
                0,
            )
        };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }
        if len > 256 << 20 {
            return Err(io::Error::other("an implausibly large list"));
        }
        // Room for sockets opened meanwhile.
        let mut buf = vec![0u8; len + len / 4 + 4096];
        let mut got = buf.len();
        // SAFETY: the buffer holds `got` bytes; the kernel sets how many it
        // wrote.
        let rc = unsafe {
            libc::sysctlbyname(
                name.as_ptr(),
                buf.as_mut_ptr().cast(),
                &mut got,
                std::ptr::null_mut(),
                0,
            )
        };
        if rc == 0 {
            buf.truncate(got);
            return Ok(buf);
        }
        let e = io::Error::last_os_error();
        if e.raw_os_error() != Some(libc::ENOMEM) {
            return Err(e);
        }
    }
    Err(io::Error::other("the list kept growing"))
}

/// The process still runs (another user's answers EPERM).
fn alive(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return false;
    };
    // SAFETY: signal 0 sends nothing, it only checks; pid > 0 here (0
    // would mean this process group).
    pid > 0 && (unsafe { libc::kill(pid, 0) } == 0 || errno() == libc::EPERM)
}

/// The sockets of every process this user may read, each with the kernel's
/// handle for it, and how many processes refused (EPERM).
fn libproc_sockets() -> anyhow::Result<(Vec<(u64, Entry)>, usize)> {
    let mut entries: Vec<(u64, Entry)> = Vec::new();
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
                    if !entries[i].1.pids.contains(&pid) {
                        entries[i].1.pids.push(pid);
                    }
                    continue;
                }
                seen.insert(handle, entries.len());
            }
            entry.pids.push(pid);
            entries.push((handle, entry));
        }
    }
    for (_, e) in &mut entries {
        e.pids.sort_unstable();
    }
    Ok((entries, unreadable))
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

/// Executable (proc_pidpath, any user's process) and name: proc_name for
/// this user's processes (it asks PROC_PIDTBSDINFO, refused for another
/// user's), else the executable's file name, else the short name any
/// process tells (PROC_PIDT_SHORTBSDINFO, 15 characters); PID 0 is the
/// kernel.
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
            let name = (n > 0)
                .then(|| String::from_utf8_lossy(&name[..n as usize]).into_owned())
                .or_else(|| path.as_deref().map(|p| super::file_name(p).to_owned()))
                .filter(|n| !n.is_empty())
                .or_else(|| short_name(pid))
                .or_else(|| (pid == 0).then(|| "kernel_task".to_owned()));
            (
                pid,
                ProcInfo {
                    name,
                    path,
                    ..ProcInfo::default()
                },
            )
        })
        .collect()
}

/// The process's command name (p_comm), which any user may read.
fn short_name(pid: u32) -> Option<String> {
    // SAFETY: plain integers and a byte array: all-zero is valid.
    let mut info: libc::proc_bsdshortinfo = unsafe { zeroed() };
    let size = size_of::<libc::proc_bsdshortinfo>() as c_int;
    // SAFETY: the buffer holds the size given.
    let got = unsafe {
        libc::proc_pidinfo(
            pid as c_int,
            libc::PROC_PIDT_SHORTBSDINFO,
            0,
            (&raw mut info).cast::<c_void>(),
            size,
        )
    };
    if got != size {
        return None;
    }
    let comm: Vec<u8> = info
        .pbsi_comm
        .iter()
        .map(|&c| c as u8)
        .take_while(|&c| c != 0)
        .collect();
    (!comm.is_empty()).then(|| String::from_utf8_lossy(&comm).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports() {
        assert_eq!(port(i32::from(443u16.to_be())), 443);
    }

    /// The kernel's lists are read without root and merged with libproc's
    /// without duplicates; other users' sockets (root's and the system's
    /// daemons: mDNSResponder on UDP 5353 at least) now have a PID and a
    /// name.
    #[test]
    fn other_users_sockets_have_their_process() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let pcb = pcb_sockets().expect("the kernel's PCB lists, read and understood");
        assert!(
            pcb.iter().any(|s| s.entry.local.port() == port),
            "this test's listener among {} sockets of the lists",
            pcb.len()
        );
        let snap = snapshot().unwrap();
        assert_eq!(snap.unreadable, 0, "the lists were used");
        let me = std::process::id();
        // SAFETY: no arguments, no failure.
        let uid = unsafe { libc::geteuid() };
        let mine: Vec<&Entry> = snap
            .entries
            .iter()
            .filter(|e| e.protocol == Protocol::Tcp && e.local.port() == port)
            .collect();
        assert_eq!(mine.len(), 1, "listed once: {mine:?}");
        assert_eq!(
            (mine[0].pids.as_slice(), mine[0].uid),
            (&[me][..], Some(uid))
        );

        let others: Vec<&Entry> = snap
            .entries
            .iter()
            .filter(|e| e.uid.is_some_and(|u| u != uid))
            .collect();
        let named: Vec<&Entry> = others
            .iter()
            .copied()
            .filter(|e| !e.pids.is_empty())
            .collect();
        let mut pids: Vec<u32> = named.iter().flat_map(|e| e.pids.clone()).collect();
        pids.sort_unstable();
        pids.dedup();
        let procs = describe(&pids);
        eprintln!(
            "{} sockets of other users, {} with a PID, {} unnamed; {} TIME_WAIT",
            others.len(),
            named.len(),
            others.iter().filter(|e| e.hidden_owner).count(),
            snap.entries
                .iter()
                .filter(|e| e.state == Some("TIME_WAIT"))
                .count()
        );
        for e in named.iter().take(15) {
            let p = &procs[&e.pids[0]];
            eprintln!(
                "  {:?} {} uid {:?} pid {} {:?} {:?}",
                e.protocol, e.local, e.uid, e.pids[0], p.name, p.path
            );
        }
        let mdns = named.iter().find(|e| {
            e.protocol == Protocol::Udp
                && e.local.port() == 5353
                && procs[&e.pids[0]].name.as_deref() == Some("mDNSResponder")
        });
        eprintln!("mDNSResponder on UDP 5353: {mdns:?}");
        assert!(
            !named.is_empty(),
            "no socket of another user's process has a PID: {others:?}"
        );
        // One may have exited since: named, not all of them.
        assert!(
            named.iter().any(|e| procs[&e.pids[0]].name.is_some()),
            "other users' processes are named"
        );
        let other = named.iter().find(|e| e.pids[0] != 0).map(|e| e.pids[0]);
        if let Some(pid) = other {
            eprintln!("short name of {pid}: {:?}", short_name(pid));
            assert!(short_name(pid).is_some(), "PROC_PIDT_SHORTBSDINFO of {pid}");
        }
    }
}
