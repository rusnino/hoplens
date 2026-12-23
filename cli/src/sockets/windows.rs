//! Windows: the IP Helper tables (GetExtendedTcpTable, GetExtendedUdpTable)
//! list every TCP and UDP socket with its owner's PID, no administrator
//! needed. Names come from a process snapshot (Toolhelp: every process,
//! any user's); the executable's path from QueryFullProcessImageNameW,
//! which needs the right to open the process; the services in each process
//! (what an `svchost.exe` runs) from the Service Control Manager
//! (EnumServicesStatusExW: every running service with its PID, which any
//! user may list).

use std::collections::HashMap;
use std::ffi::c_void;
use std::io;
use std::mem::{offset_of, size_of, zeroed};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use anyhow::Context;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_INSUFFICIENT_BUFFER, ERROR_MORE_DATA, INVALID_HANDLE_VALUE,
    NO_ERROR,
};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, GetExtendedUdpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID,
    MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID, MIB_TCP_STATE_CLOSED, MIB_TCP_STATE_CLOSE_WAIT,
    MIB_TCP_STATE_CLOSING, MIB_TCP_STATE_DELETE_TCB, MIB_TCP_STATE_ESTAB, MIB_TCP_STATE_FIN_WAIT1,
    MIB_TCP_STATE_FIN_WAIT2, MIB_TCP_STATE_LAST_ACK, MIB_TCP_STATE_LISTEN, MIB_TCP_STATE_SYN_RCVD,
    MIB_TCP_STATE_SYN_SENT, MIB_TCP_STATE_TIME_WAIT, MIB_UDP6ROW_OWNER_PID,
    MIB_UDP6TABLE_OWNER_PID, MIB_UDPROW_OWNER_PID, MIB_UDPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_ALL,
    UDP_TABLE_OWNER_PID,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, EnumServicesStatusExW, OpenSCManagerW, ENUM_SERVICE_STATUS_PROCESSW,
    SC_ENUM_PROCESS_INFO, SC_MANAGER_ENUMERATE_SERVICE, SERVICE_ACTIVE, SERVICE_WIN32,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};

use super::{Entry, ProcInfo, Protocol, Snapshot};

pub fn snapshot() -> anyhow::Result<Snapshot> {
    let mut entries = Vec::new();
    let tcp = |af: u16| {
        table(|buf, size| {
            // SAFETY: `buf` holds `*size` bytes (or is null to ask the size).
            unsafe { GetExtendedTcpTable(buf, size, 0, u32::from(af), TCP_TABLE_OWNER_PID_ALL, 0) }
        })
        .context("cannot read the TCP table")
    };
    let udp = |af: u16| {
        table(|buf, size| {
            // SAFETY: as above.
            unsafe { GetExtendedUdpTable(buf, size, 0, u32::from(af), UDP_TABLE_OWNER_PID, 0) }
        })
        .context("cannot read the UDP table")
    };

    let t = tcp(AF_INET)?;
    // SAFETY: the table GetExtendedTcpTable wrote for AF_INET.
    for r in unsafe { rows::<MIB_TCPROW_OWNER_PID>(&t, offset_of!(MIB_TCPTABLE_OWNER_PID, table)) }
    {
        entries.push(tcp_entry(
            SocketAddr::new(v4(r.dwLocalAddr), port(r.dwLocalPort)),
            SocketAddr::new(v4(r.dwRemoteAddr), port(r.dwRemotePort)),
            r.dwState,
            r.dwOwningPid,
        ));
    }
    let t = tcp(AF_INET6)?;
    // SAFETY: the table GetExtendedTcpTable wrote for AF_INET6.
    for r in
        unsafe { rows::<MIB_TCP6ROW_OWNER_PID>(&t, offset_of!(MIB_TCP6TABLE_OWNER_PID, table)) }
    {
        entries.push(tcp_entry(
            SocketAddr::new(Ipv6Addr::from(r.ucLocalAddr).into(), port(r.dwLocalPort)),
            SocketAddr::new(Ipv6Addr::from(r.ucRemoteAddr).into(), port(r.dwRemotePort)),
            r.dwState,
            r.dwOwningPid,
        ));
    }
    let t = udp(AF_INET)?;
    // SAFETY: the table GetExtendedUdpTable wrote for AF_INET.
    for r in unsafe { rows::<MIB_UDPROW_OWNER_PID>(&t, offset_of!(MIB_UDPTABLE_OWNER_PID, table)) }
    {
        entries.push(udp_entry(
            SocketAddr::new(v4(r.dwLocalAddr), port(r.dwLocalPort)),
            r.dwOwningPid,
        ));
    }
    let t = udp(AF_INET6)?;
    // SAFETY: the table GetExtendedUdpTable wrote for AF_INET6.
    for r in
        unsafe { rows::<MIB_UDP6ROW_OWNER_PID>(&t, offset_of!(MIB_UDP6TABLE_OWNER_PID, table)) }
    {
        entries.push(udp_entry(
            SocketAddr::new(Ipv6Addr::from(r.ucLocalAddr).into(), port(r.dwLocalPort)),
            r.dwOwningPid,
        ));
    }
    Ok(Snapshot {
        entries,
        unreadable: 0,
    })
}

/// One table, asked for again while it grows between the calls.
fn table(get: impl Fn(*mut c_void, *mut u32) -> u32) -> io::Result<Vec<u64>> {
    let mut size: u32 = 0;
    let mut buf: Vec<u64> = Vec::new();
    for _ in 0..8 {
        let ptr = if buf.is_empty() {
            std::ptr::null_mut()
        } else {
            buf.as_mut_ptr().cast::<c_void>()
        };
        match get(ptr, &mut size) {
            NO_ERROR => return Ok(buf),
            ERROR_INSUFFICIENT_BUFFER => {
                // Room for sockets opened meanwhile.
                buf = vec![0; (size as usize).div_ceil(8) + 64];
                size = u32::try_from(buf.len() * 8).map_err(io::Error::other)?;
            }
            e => return Err(io::Error::from_raw_os_error(e as i32)),
        }
    }
    Err(io::Error::other("the table kept growing"))
}

/// The rows of a MIB_*TABLE_OWNER_PID: a u32 count, then the rows from
/// `offset` on.
///
/// # Safety
/// `buf` must hold such a table with rows of type `T`.
unsafe fn rows<T: Copy>(buf: &[u64], offset: usize) -> Vec<T> {
    let bytes = buf.len() * 8;
    if bytes < offset {
        return Vec::new();
    }
    let base = buf.as_ptr().cast::<u8>();
    // SAFETY: the count is the first u32 of the table; the rows that fit
    // in the buffer follow at `offset`, aligned (the buffer is 8-aligned,
    // the offset a multiple of the rows' alignment).
    unsafe {
        let count = base.cast::<u32>().read() as usize;
        let n = count.min((bytes - offset) / size_of::<T>());
        std::slice::from_raw_parts(base.add(offset).cast::<T>(), n).to_vec()
    }
}

/// An IPv4 address as the tables keep it: network order in memory.
fn v4(addr: u32) -> IpAddr {
    Ipv4Addr::from(addr.to_ne_bytes()).into()
}

/// A port in the low 16 bits, network order.
fn port(p: u32) -> u16 {
    u16::from_be(p as u16)
}

fn tcp_entry(local: SocketAddr, remote: SocketAddr, state: u32, pid: u32) -> Entry {
    let state = state as i32;
    let listening = state == MIB_TCP_STATE_LISTEN;
    // A listener's remote port is not always zero: no remote at all.
    let unconnected = listening || (remote.ip().is_unspecified() && remote.port() == 0);
    Entry {
        protocol: Protocol::Tcp,
        local,
        remote: (!unconnected).then_some(remote),
        state: Some(tcp_state(state)),
        listening,
        pids: owner(pid),
        uid: None,
        hidden_owner: false,
    }
}

/// Windows lists no remote end for UDP: every socket counts as listening.
fn udp_entry(local: SocketAddr, pid: u32) -> Entry {
    Entry {
        protocol: Protocol::Udp,
        local,
        remote: None,
        state: None,
        listening: true,
        pids: owner(pid),
        uid: None,
        hidden_owner: false,
    }
}

/// PID 0, the System Idle Process, stands for "nobody" (TIME_WAIT).
fn owner(pid: u32) -> Vec<u32> {
    if pid == 0 {
        Vec::new()
    } else {
        vec![pid]
    }
}

fn tcp_state(s: i32) -> &'static str {
    match s {
        MIB_TCP_STATE_CLOSED | MIB_TCP_STATE_DELETE_TCB => "CLOSED",
        MIB_TCP_STATE_LISTEN => "LISTEN",
        MIB_TCP_STATE_SYN_SENT => "SYN_SENT",
        MIB_TCP_STATE_SYN_RCVD => "SYN_RECV",
        MIB_TCP_STATE_ESTAB => "ESTABLISHED",
        MIB_TCP_STATE_FIN_WAIT1 => "FIN_WAIT1",
        MIB_TCP_STATE_FIN_WAIT2 => "FIN_WAIT2",
        MIB_TCP_STATE_CLOSE_WAIT => "CLOSE_WAIT",
        MIB_TCP_STATE_CLOSING => "CLOSING",
        MIB_TCP_STATE_LAST_ACK => "LAST_ACK",
        MIB_TCP_STATE_TIME_WAIT => "TIME_WAIT",
        _ => "UNKNOWN",
    }
}

/// Names of every process (one snapshot), paths where the process opens,
/// the services in each.
pub fn describe(pids: &[u32]) -> HashMap<u32, ProcInfo> {
    let mut names = process_names();
    let mut services = services_by_pid();
    pids.iter()
        .map(|&pid| {
            let info = ProcInfo {
                name: names.remove(&pid),
                path: image_path(pid),
                services: services.remove(&pid).unwrap_or_default(),
            };
            (pid, info)
        })
        .collect()
}

/// The running services of every process, by PID: one list from the
/// Service Control Manager, which any user may enumerate
/// (SC_MANAGER_ENUMERATE_SERVICE). Empty if it refuses.
fn services_by_pid() -> HashMap<u32, Vec<String>> {
    let mut found = Vec::new();
    // SAFETY: the manager's handle is checked and closed; each call gets
    // the buffer's size in bytes, and the services it says it wrote are
    // read only as far as the buffer goes (`services`).
    unsafe {
        let scm = OpenSCManagerW(
            std::ptr::null(),
            std::ptr::null(),
            SC_MANAGER_ENUMERATE_SERVICE,
        );
        if scm.is_null() {
            return HashMap::new();
        }
        // 64 KiB holds a few hundred services; ERROR_MORE_DATA resumes.
        let mut buf: Vec<u64> = vec![0; 8 * 1024];
        let mut resume: u32 = 0;
        for _ in 0..64 {
            let mut needed: u32 = 0;
            let mut count: u32 = 0;
            let size = u32::try_from(buf.len() * 8).unwrap_or(u32::MAX);
            let ok = EnumServicesStatusExW(
                scm,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_ACTIVE,
                buf.as_mut_ptr().cast(),
                size,
                &mut needed,
                &mut count,
                &mut resume,
                std::ptr::null(),
            );
            let more = ok == 0 && GetLastError() == ERROR_MORE_DATA;
            if ok == 0 && !more {
                break;
            }
            found.extend(services(&buf, count as usize));
            if !more {
                break;
            }
            if count == 0 {
                // Not even one fitted: a larger buffer.
                buf = vec![0; (needed as usize).div_ceil(8) + 1024];
            }
        }
        CloseServiceHandle(scm);
    }
    by_pid(found)
}

/// The (PID, service name) pairs EnumServicesStatusExW wrote into `buf`:
/// `count` ENUM_SERVICE_STATUS_PROCESSW, whose names point into the same
/// buffer (a name pointing elsewhere is skipped).
///
/// # Safety
/// `buf` must hold what EnumServicesStatusExW wrote, `count` as it said.
unsafe fn services(buf: &[u64], count: usize) -> Vec<(u32, String)> {
    let base = buf.as_ptr().cast::<u8>();
    let bytes = buf.len() * 8;
    let n = count.min(bytes / size_of::<ENUM_SERVICE_STATUS_PROCESSW>());
    // SAFETY: n items fit in the buffer, which is 8-aligned like them.
    let items =
        unsafe { std::slice::from_raw_parts(base.cast::<ENUM_SERVICE_STATUS_PROCESSW>(), n) };
    let wide: &[u16] =
        // SAFETY: the buffer's bytes as UTF-16 units (it is 8-aligned).
        unsafe { std::slice::from_raw_parts(base.cast::<u16>(), bytes / 2) };
    items
        .iter()
        .filter_map(|s| {
            let at = (s.lpServiceName as usize).checked_sub(base as usize)?;
            if at % 2 != 0 || at >= bytes {
                return None;
            }
            let rest = &wide[at / 2..];
            let len = rest.iter().position(|&c| c == 0)?;
            Some((
                s.ServiceStatusProcess.dwProcessId,
                String::from_utf16_lossy(&rest[..len]),
            ))
        })
        .collect()
}

/// Services grouped by process, each list sorted (case ignored); PID 0 is
/// a service that is not running in any process.
fn by_pid(list: Vec<(u32, String)>) -> HashMap<u32, Vec<String>> {
    let mut map: HashMap<u32, Vec<String>> = HashMap::new();
    for (pid, name) in list {
        if pid != 0 && !name.is_empty() {
            map.entry(pid).or_default().push(name);
        }
    }
    for names in map.values_mut() {
        names.sort_by_key(|n| n.to_lowercase());
        names.dedup();
    }
    map
}

fn process_names() -> HashMap<u32, String> {
    let mut names = HashMap::new();
    // SAFETY: a process snapshot, walked with an entry whose dwSize is set,
    // and closed.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return names;
        }
        let mut e: PROCESSENTRY32W = zeroed();
        e.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snap, &mut e);
        while more != 0 {
            let len = e
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(e.szExeFile.len());
            names.insert(
                e.th32ProcessID,
                String::from_utf16_lossy(&e.szExeFile[..len]),
            );
            more = Process32NextW(snap, &mut e);
        }
        CloseHandle(snap);
    }
    names
}

fn image_path(pid: u32) -> Option<String> {
    // SAFETY: the handle is checked and closed; the buffer's length is given
    // and QueryFullProcessImageNameW sets the length it wrote.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len);
        CloseHandle(h);
        (ok != 0).then(|| String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_rows() {
        // Two IPv4 TCP rows after the count, as GetExtendedTcpTable writes them.
        let mut buf = vec![0u64; 8];
        let row = |state: i32, port: u16, pid: u32| MIB_TCPROW_OWNER_PID {
            dwState: state as u32,
            dwLocalAddr: u32::from_ne_bytes([127, 0, 0, 1]),
            dwLocalPort: u32::from(port.to_be()),
            dwRemoteAddr: 0,
            dwRemotePort: 0x1234,
            dwOwningPid: pid,
        };
        // SAFETY: the buffer is 64 bytes: a count and two 24-byte rows.
        unsafe {
            let base = buf.as_mut_ptr().cast::<u8>();
            base.cast::<u32>().write(2);
            let rows_at = base
                .add(offset_of!(MIB_TCPTABLE_OWNER_PID, table))
                .cast::<MIB_TCPROW_OWNER_PID>();
            rows_at.write(row(MIB_TCP_STATE_LISTEN, 135, 1044));
            rows_at.add(1).write(row(MIB_TCP_STATE_TIME_WAIT, 50000, 0));
        }
        // SAFETY: the table written above.
        let r = unsafe {
            rows::<MIB_TCPROW_OWNER_PID>(&buf, offset_of!(MIB_TCPTABLE_OWNER_PID, table))
        };
        assert_eq!(r.len(), 2);
        let e = tcp_entry(
            SocketAddr::new(v4(r[0].dwLocalAddr), port(r[0].dwLocalPort)),
            SocketAddr::new(v4(r[0].dwRemoteAddr), port(r[0].dwRemotePort)),
            r[0].dwState,
            r[0].dwOwningPid,
        );
        assert_eq!(e.local, "127.0.0.1:135".parse().unwrap());
        assert_eq!(
            (e.state, e.remote, e.listening),
            (Some("LISTEN"), None, true)
        );
        assert_eq!(e.pids, [1044]);
        assert_eq!(owner(r[1].dwOwningPid), Vec::<u32>::new());
        // A count larger than the buffer is cut to what fits.
        // SAFETY: as above.
        unsafe { buf.as_mut_ptr().cast::<u32>().write(1000) };
        // SAFETY: the count is clamped to the buffer.
        assert_eq!(unsafe { rows::<MIB_TCPROW_OWNER_PID>(&buf, 4) }.len(), 2);
    }

    #[test]
    fn services_as_the_manager_writes_them() {
        // Two entries, their names after them in the same buffer; a third
        // whose name points outside it.
        let mut buf = vec![0u64; 64];
        let item = size_of::<ENUM_SERVICE_STATUS_PROCESSW>();
        let base = buf.as_mut_ptr().cast::<u8>();
        let names_at = 3 * item;
        // SAFETY: everything written lies inside the 512-byte buffer.
        unsafe {
            let mut at = names_at;
            let mut put = |i: usize, name: &str, pid: u32| {
                let p = base.add(at).cast::<u16>();
                for (k, c) in name.encode_utf16().chain([0]).enumerate() {
                    p.add(k).write(c);
                }
                let e = base.add(i * item).cast::<ENUM_SERVICE_STATUS_PROCESSW>();
                (*e).lpServiceName = p;
                (*e).ServiceStatusProcess.dwProcessId = pid;
                at += (name.len() + 1) * 2;
            };
            put(0, "Dnscache", 1044);
            put(1, "BITS", 0);
            let e = base.add(2 * item).cast::<ENUM_SERVICE_STATUS_PROCESSW>();
            (*e).lpServiceName = std::ptr::dangling_mut();
        }
        // SAFETY: the entries written above.
        let list = unsafe { services(&buf, 3) };
        assert_eq!(
            list,
            [(1044, "Dnscache".to_owned()), (0, "BITS".to_owned())]
        );
        // A count beyond the buffer is cut to what fits.
        // SAFETY: as above.
        assert_eq!(unsafe { services(&buf[..item / 8], 3) }.len(), 0);

        let map = by_pid(vec![
            (1044, "RpcSs".into()),
            (1044, "RpcEptMapper".into()),
            (0, "BITS".into()),
            (888, "Dnscache".into()),
        ]);
        assert_eq!(map[&1044], ["RpcEptMapper", "RpcSs"]);
        assert_eq!(map.len(), 2);
    }

    /// The manager lists running services without administrator rights
    /// (GitHub's runner is an administrator: this checks the API, not the
    /// rights), and some socket's process hosts one — RPC on 135 at least.
    #[test]
    fn sockets_of_services() {
        let services = services_by_pid();
        assert!(!services.is_empty(), "no running service listed");
        let snap = snapshot().unwrap();
        let mut pids: Vec<u32> = snap.entries.iter().flat_map(|e| e.pids.clone()).collect();
        pids.sort_unstable();
        pids.dedup();
        let procs = describe(&pids);
        let hosting: Vec<&Entry> = snap
            .entries
            .iter()
            .filter(|e| e.pids.iter().any(|p| !procs[p].services.is_empty()))
            .collect();
        for e in hosting.iter().take(10) {
            let p = &procs[&e.pids[0]];
            eprintln!(
                "  {:?} {} {:?} {:?}",
                e.protocol, e.local, p.name, p.services
            );
        }
        let rpc = snap
            .entries
            .iter()
            .find(|e| e.protocol == Protocol::Tcp && e.listening && e.local.port() == 135);
        eprintln!(
            "TCP 135: {:?}",
            rpc.map(|e| e.pids.iter().map(|p| &procs[p]).collect::<Vec<_>>())
        );
        assert!(!hosting.is_empty(), "no socket of a service's process");
    }
}
