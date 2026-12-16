//! Local network interfaces (via `getifaddrs`; on Windows
//! `GetAdaptersAddresses`) and address classification.
//!
//! `getifaddrs` is available to sandboxed apps on iOS and on Android API 24+
//! (our minSdk), unlike `/proc/net/*` or routing sockets. Hardware (MAC)
//! addresses are deliberately not read: both platforms hide or randomise them.

use std::io;
use std::net::IpAddr;

/// One IP address on an interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IfAddr {
    pub ip: IpAddr,
    /// Prefix length from the netmask (e.g. 24 for 255.255.255.0).
    pub prefix_len: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interface {
    pub name: String,
    pub up: bool,
    pub running: bool,
    pub loopback: bool,
    pub addrs: Vec<IfAddr>,
}

/// What kind of address this is, for display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Loopback,
    LinkLocal,
    /// RFC 1918 / unique-local (fc00::/7).
    Private,
    /// 100.64.0.0/10 — the carrier's NAT, typical on mobile data.
    Cgnat,
    /// Globally routable.
    Global,
    /// Documentation, benchmarking, multicast, reserved…
    Special,
}

impl Scope {
    pub fn of(ip: IpAddr) -> Scope {
        match ip {
            IpAddr::V4(v4) => {
                let o = v4.octets();
                if v4.is_loopback() {
                    Scope::Loopback
                } else if v4.is_link_local() {
                    Scope::LinkLocal
                } else if v4.is_private() {
                    Scope::Private
                } else if o[0] == 100 && (o[1] & 0xc0) == 64 {
                    Scope::Cgnat
                } else if v4.is_unspecified()
                    || v4.is_broadcast()
                    || v4.is_multicast()
                    || v4.is_documentation()
                    || o[0] == 0
                    || o[0] >= 240
                    || (o[0] == 198 && (o[1] & 0xfe) == 18)
                {
                    Scope::Special
                } else {
                    Scope::Global
                }
            }
            IpAddr::V6(v6) => {
                let s = v6.segments();
                if v6.is_loopback() {
                    Scope::Loopback
                } else if (s[0] & 0xffc0) == 0xfe80 {
                    Scope::LinkLocal
                } else if (s[0] & 0xfe00) == 0xfc00 {
                    Scope::Private
                } else if (s[0] & 0xe000) == 0x2000 {
                    Scope::Global
                } else {
                    Scope::Special
                }
            }
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Scope::Loopback => "loopback",
            Scope::LinkLocal => "link-local",
            Scope::Private => "private",
            Scope::Cgnat => "carrier NAT",
            Scope::Global => "global",
            Scope::Special => "special",
        }
    }
}

/// Count of leading one bits in a netmask.
pub fn prefix_len(mask: &[u8]) -> u8 {
    let mut n = 0u8;
    for &b in mask {
        if b == 0xff {
            n += 8;
        } else {
            n += b.leading_ones() as u8;
            break;
        }
    }
    n
}

/// All interfaces that have at least one IPv4/IPv6 address, grouped by name.
/// Order: up non-loopback interfaces first (by name), then the rest.
pub fn interfaces() -> io::Result<Vec<Interface>> {
    let mut list = imp::raw()?;
    list.retain(|i| !i.addrs.is_empty());
    list.sort_by(|a, b| {
        let rank = |i: &Interface| (i.loopback, !i.up);
        rank(a).cmp(&rank(b)).then_with(|| a.name.cmp(&b.name))
    });
    for i in &mut list {
        // IPv4 first, then global before link-local.
        i.addrs
            .sort_by_key(|a| (a.ip.is_ipv6(), Scope::of(a.ip) == Scope::LinkLocal, a.ip));
    }
    Ok(list)
}

#[cfg(unix)]
mod imp {
    use super::{prefix_len, IfAddr, Interface};
    use std::ffi::CStr;
    use std::io;
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    pub fn raw() -> io::Result<Vec<Interface>> {
        let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
        // SAFETY: getifaddrs fills `head` with a list we free below.
        if unsafe { libc::getifaddrs(&mut head) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut out: Vec<Interface> = Vec::new();
        let mut cur = head;
        while !cur.is_null() {
            // SAFETY: `cur` walks the list returned by getifaddrs.
            let ifa = unsafe { &*cur };
            cur = ifa.ifa_next;

            // SAFETY: ifa_name is a valid NUL-terminated C string.
            let name = unsafe { CStr::from_ptr(ifa.ifa_name) }
                .to_string_lossy()
                .into_owned();
            let flags = ifa.ifa_flags as libc::c_int;
            let idx = match out.iter().position(|i| i.name == name) {
                Some(i) => i,
                None => {
                    out.push(Interface {
                        name,
                        up: flags & libc::IFF_UP != 0,
                        running: flags & libc::IFF_RUNNING != 0,
                        loopback: flags & libc::IFF_LOOPBACK != 0,
                        addrs: Vec::new(),
                    });
                    out.len() - 1
                }
            };
            // SAFETY: address pointers are either null or point at a sockaddr
            // whose family says how to read it.
            if let Some(addr) = unsafe { to_ifaddr(ifa.ifa_addr, ifa.ifa_netmask) } {
                if !out[idx].addrs.contains(&addr) {
                    out[idx].addrs.push(addr);
                }
            }
        }
        // SAFETY: frees exactly the list getifaddrs allocated.
        unsafe { libc::freeifaddrs(head) };
        Ok(out)
    }

    unsafe fn to_ifaddr(
        addr: *const libc::sockaddr,
        mask: *const libc::sockaddr,
    ) -> Option<IfAddr> {
        if addr.is_null() {
            return None;
        }
        match i32::from((*addr).sa_family) {
            libc::AF_INET => {
                let a = std::ptr::read_unaligned(addr as *const libc::sockaddr_in);
                let ip = Ipv4Addr::from(u32::from_be(a.sin_addr.s_addr));
                let plen = if mask.is_null() {
                    32
                } else {
                    let m = std::ptr::read_unaligned(mask as *const libc::sockaddr_in);
                    prefix_len(&m.sin_addr.s_addr.to_ne_bytes())
                };
                Some(IfAddr {
                    ip: IpAddr::V4(ip),
                    prefix_len: plen,
                })
            }
            libc::AF_INET6 => {
                let a = std::ptr::read_unaligned(addr as *const libc::sockaddr_in6);
                let ip = Ipv6Addr::from(a.sin6_addr.s6_addr);
                let plen = if mask.is_null() {
                    128
                } else {
                    let m = std::ptr::read_unaligned(mask as *const libc::sockaddr_in6);
                    prefix_len(&m.sin6_addr.s6_addr)
                };
                Some(IfAddr {
                    ip: IpAddr::V6(ip),
                    prefix_len: plen,
                })
            }
            _ => None, // AF_PACKET / AF_LINK: hardware addresses, skipped
        }
    }
}

/// Windows: `GetAdaptersAddresses` (IP Helper API).
#[cfg(windows)]
mod imp {
    use std::io;
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_SUCCESS};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_MULTICAST,
        IF_TYPE_SOFTWARE_LOOPBACK, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::Networking::WinSock::{
        AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR, SOCKADDR_IN, SOCKADDR_IN6, SOCKET_ADDRESS,
    };

    use super::{IfAddr, Interface};

    /// The adapters list, in a buffer of u64 cells (aligned for the structs).
    fn adapters() -> io::Result<Vec<u64>> {
        let mut size: u32 = 16 * 1024;
        for _ in 0..4 {
            let mut buf = vec![0u64; (size as usize).div_ceil(8)];
            // SAFETY: the buffer is `size` bytes; the call writes within it
            // or reports the size it needs.
            let rc = unsafe {
                GetAdaptersAddresses(
                    u32::from(AF_UNSPEC),
                    GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST,
                    std::ptr::null(),
                    buf.as_mut_ptr().cast(),
                    &mut size,
                )
            };
            match rc {
                ERROR_SUCCESS => return Ok(buf),
                ERROR_BUFFER_OVERFLOW => continue,
                other => return Err(io::Error::from_raw_os_error(other as i32)),
            }
        }
        Err(io::Error::other(
            "GetAdaptersAddresses: the list keeps growing",
        ))
    }

    /// The address in a SOCKET_ADDRESS.
    ///
    /// # Safety
    /// `a` comes from GetAdaptersAddresses, whose buffer is still alive.
    unsafe fn ip(a: &SOCKET_ADDRESS) -> Option<IpAddr> {
        let sa: *const SOCKADDR = a.lpSockaddr;
        if sa.is_null() {
            return None;
        }
        // SAFETY: per the function's contract; the family says which
        // sockaddr it is.
        unsafe {
            match (*sa).sa_family {
                AF_INET => {
                    let v4 = &*(sa as *const SOCKADDR_IN);
                    Some(IpAddr::V4(Ipv4Addr::from(
                        v4.sin_addr.S_un.S_addr.to_ne_bytes(),
                    )))
                }
                AF_INET6 => {
                    let v6 = &*(sa as *const SOCKADDR_IN6);
                    Some(IpAddr::V6(Ipv6Addr::from(v6.sin6_addr.u.Byte)))
                }
                _ => None,
            }
        }
    }

    fn wide(p: *const u16) -> String {
        if p.is_null() {
            return String::new();
        }
        // SAFETY: a NUL-terminated UTF-16 string from the adapters list.
        unsafe {
            let len = (0..).take_while(|&i| *p.add(i) != 0).count();
            String::from_utf16_lossy(std::slice::from_raw_parts(p, len))
        }
    }

    /// Walks the adapters with `f`.
    fn each(mut f: impl FnMut(&IP_ADAPTER_ADDRESSES_LH)) -> io::Result<()> {
        let buf = adapters()?;
        let mut cur = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !cur.is_null() {
            // SAFETY: a list node inside `buf`, which lives until we return.
            let a = unsafe { &*cur };
            f(a);
            cur = a.Next;
        }
        Ok(())
    }

    pub fn raw() -> io::Result<Vec<Interface>> {
        let mut out = Vec::new();
        each(|a| {
            let up = a.OperStatus == IfOperStatusUp;
            let mut addrs = Vec::new();
            let mut u = a.FirstUnicastAddress;
            while !u.is_null() {
                // SAFETY: a node of the unicast list in the same buffer.
                let ua = unsafe { &*u };
                // SAFETY: as above.
                if let Some(ip) = unsafe { ip(&ua.Address) } {
                    addrs.push(IfAddr {
                        ip,
                        prefix_len: ua.OnLinkPrefixLength,
                    });
                }
                u = ua.Next;
            }
            out.push(Interface {
                name: wide(a.FriendlyName),
                up,
                running: up,
                loopback: a.IfType == IF_TYPE_SOFTWARE_LOOPBACK,
                addrs,
            });
        })?;
        Ok(out)
    }

    pub fn dns_servers() -> io::Result<Vec<IpAddr>> {
        let mut out: Vec<IpAddr> = Vec::new();
        each(|a| {
            if a.OperStatus != IfOperStatusUp {
                return;
            }
            let mut d = a.FirstDnsServerAddress;
            while !d.is_null() {
                // SAFETY: a node of the DNS server list in the same buffer.
                let da = unsafe { &*d };
                // SAFETY: as above.
                if let Some(ip) = unsafe { ip(&da.Address) } {
                    if !out.contains(&ip) && !super::placeholder_dns(ip) {
                        out.push(ip);
                    }
                }
                d = da.Next;
            }
        })?;
        Ok(out)
    }
}

/// fec0:0:0:ffff::1 to ::3: the site-local DNS servers of a withdrawn draft,
/// which Windows lists on every adapter without IPv6 DNS servers of its own.
/// Nothing answers there.
#[cfg_attr(not(windows), allow(dead_code))]
fn placeholder_dns(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V6(v6) => {
            let s = v6.segments();
            s[..7] == [0xfec0, 0, 0, 0xffff, 0, 0, 0] && (1..=3).contains(&s[7])
        }
        IpAddr::V4(_) => false,
    }
}

/// The DNS servers of the connected adapters (Windows; elsewhere the system
/// resolver's are in `/etc/resolv.conf`).
#[cfg(windows)]
pub fn dns_servers() -> io::Result<Vec<IpAddr>> {
    imp::dns_servers()
}

#[cfg(not(any(unix, windows)))]
mod imp {
    pub fn raw() -> std::io::Result<Vec<super::Interface>> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "interface listing is implemented for Unix-like systems and Windows only",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix_lengths() {
        assert_eq!(prefix_len(&[255, 255, 255, 0]), 24);
        assert_eq!(prefix_len(&[255, 255, 252, 0]), 22);
        assert_eq!(prefix_len(&[255, 0, 0, 0]), 8);
        assert_eq!(prefix_len(&[0, 0, 0, 0]), 0);
        let mut v6 = [0u8; 16];
        v6[..8].fill(0xff);
        assert_eq!(prefix_len(&v6), 64);
    }

    #[test]
    fn scopes() {
        let s = |ip: &str| Scope::of(ip.parse().unwrap());
        assert_eq!(s("127.0.0.1"), Scope::Loopback);
        assert_eq!(s("169.254.10.1"), Scope::LinkLocal);
        assert_eq!(s("192.168.1.23"), Scope::Private);
        assert_eq!(s("100.72.14.9"), Scope::Cgnat);
        assert_eq!(s("1.1.1.1"), Scope::Global);
        assert_eq!(s("224.0.0.1"), Scope::Special);
        assert_eq!(s("::1"), Scope::Loopback);
        assert_eq!(s("fe80::1"), Scope::LinkLocal);
        assert_eq!(s("fd12::1"), Scope::Private);
        assert_eq!(s("2a02:6b8::1"), Scope::Global);
        assert_eq!(s("ff02::1"), Scope::Special);
    }

    #[test]
    fn windows_placeholder_dns_servers() {
        let p = |a: &str| placeholder_dns(a.parse().unwrap());
        assert!(p("fec0:0:0:ffff::1") && p("fec0:0:0:ffff::3"));
        assert!(!p("fec0:0:0:ffff::4") && !p("2606:4700:4700::1111") && !p("1.1.1.1"));
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn lists_loopback_last_with_its_address() {
        let list = interfaces().unwrap();
        let lo = list
            .iter()
            .find(|i| i.loopback)
            .expect("every Unix and Windows host has a loopback interface");
        assert!(lo
            .addrs
            .iter()
            .any(|a| a.ip == IpAddr::from([127, 0, 0, 1]) && a.prefix_len == 8));
        // Loopback sorts after every non-loopback interface.
        let lo_pos = list.iter().position(|i| i.loopback).unwrap();
        assert!(list[lo_pos..].iter().all(|i| i.loopback));
    }
}
