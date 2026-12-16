//! Temporary experiment (not shipped): what IcmpSendEcho2 / Icmp6SendEcho2
//! return for DF probes of various sizes and TTLs, and what Windows caches
//! as the path MTU. Usage: winprobe <target> <ttl> <df 0|1> <size>...
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::ptr;
use std::time::Instant;
use windows_sys::Win32::Foundation::{GetLastError, INVALID_HANDLE_VALUE};
use windows_sys::Win32::NetworkManagement::IpHelper::*;
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN6, SOCKADDR_INET};

fn sa(a: &SOCKADDR_INET) -> Option<IpAddr> {
    unsafe {
        match a.si_family {
            AF_INET => Some(IpAddr::V4(Ipv4Addr::from(a.Ipv4.sin_addr.S_un.S_addr.to_ne_bytes()))),
            AF_INET6 => Some(IpAddr::V6(Ipv6Addr::from(a.Ipv6.sin6_addr.u.Byte))),
            _ => None,
        }
    }
}

fn paths(dest: IpAddr) -> String {
    let mut t: *mut MIB_IPPATH_TABLE = ptr::null_mut();
    let rc = unsafe { GetIpPathTable(AF_UNSPEC, &mut t) };
    if rc != 0 { return format!("GetIpPathTable rc={rc}"); }
    let mut out = Vec::new();
    unsafe {
        let n = (*t).NumEntries as usize;
        let rows = std::slice::from_raw_parts((*t).Table.as_ptr(), n);
        for r in rows {
            if sa(&r.Destination) == Some(dest) {
                out.push(format!("src={:?} if={} nexthop={:?} pmtu={} reach={}", sa(&r.Source), r.InterfaceIndex, sa(&r.CurrentNextHop), r.PathMtu, r.IsReachable));
            }
        }
        FreeMibTable(t.cast());
    }
    if out.is_empty() { "no path entry".into() } else { out.join(" | ") }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let target: IpAddr = args[1].parse().unwrap();
    let ttl: u8 = args[2].parse().unwrap();
    let df: bool = args[3] == "1";
    for s in &args[4..] {
        let size: usize = s.parse().unwrap();
        let hdr = if target.is_ipv6() { 48 } else { 28 };
        let data = vec![0x41u8; size.saturating_sub(hdr)];
        let opts = IP_OPTION_INFORMATION { Ttl: ttl, Tos: 0, Flags: if df { 2 } else { 0 }, OptionsSize: 0, OptionsData: ptr::null_mut() };
        let mut buf = vec![0u64; (64 + data.len() + 8 + 600) / 8 + 1];
        let blen = (buf.len() * 8) as u32;
        let t0 = Instant::now();
        let (n, status, from, dsize) = unsafe {
            match target {
                IpAddr::V4(v4) => {
                    let h = IcmpCreateFile();
                    assert!(h != INVALID_HANDLE_VALUE);
                    let n = IcmpSendEcho2(h, ptr::null_mut(), None, ptr::null(), u32::from_ne_bytes(v4.octets()), data.as_ptr().cast(), data.len() as u16, &opts, buf.as_mut_ptr().cast(), blen, 1000);
                    let err = GetLastError();
                    IcmpCloseHandle(h);
                    let r: ICMP_ECHO_REPLY = ptr::read(buf.as_ptr().cast());
                    (n, if n == 0 { err } else { r.Status }, IpAddr::V4(Ipv4Addr::from(r.Address.to_ne_bytes())), r.DataSize)
                }
                IpAddr::V6(v6) => {
                    let h = Icmp6CreateFile();
                    let mut src: SOCKADDR_IN6 = std::mem::zeroed(); src.sin6_family = AF_INET6;
                    let mut dst: SOCKADDR_IN6 = std::mem::zeroed(); dst.sin6_family = AF_INET6; dst.sin6_addr.u.Byte = v6.octets();
                    let n = Icmp6SendEcho2(h, ptr::null_mut(), None, ptr::null(), &src, &dst, data.as_ptr().cast(), data.len() as u16, &opts, buf.as_mut_ptr().cast(), blen, 1000);
                    let err = GetLastError();
                    IcmpCloseHandle(h);
                    let r: ICMPV6_ECHO_REPLY_LH = ptr::read(buf.as_ptr().cast());
                    let w = r.Address.sin6_addr; let mut o = [0u8;16];
                    for (i, x) in w.iter().enumerate() { o[2*i..2*i+2].copy_from_slice(&x.to_ne_bytes()); }
                    (n, if n == 0 { err } else { r.Status }, IpAddr::V6(Ipv6Addr::from(o)), 0u16)
                }
            }
        };
        println!("{target} ttl={ttl} df={df} size={size}: replies={n} status={status} from={from} datasize={dsize} {:?} || {}", t0.elapsed(), paths(target));
    }
}
