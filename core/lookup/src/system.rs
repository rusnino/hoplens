//! Names from the system resolver.
//!
//! Private addresses have no public reverse DNS; their names live in the
//! network's own DNS server (a router that knows its DHCP leases) or, on
//! Apple platforms, in multicast DNS. `getnameinfo` asks exactly those, the
//! way the platform itself would.

use std::net::IpAddr;
#[cfg(any(unix, windows))]
use std::net::SocketAddr;

/// The system resolver's name for `ip`, without a trailing dot. Blocking:
/// run it on a worker thread with a timeout of your own.
pub fn system_name(ip: IpAddr) -> Option<String> {
    #[cfg(unix)]
    {
        let addr = socket2::SockAddr::from(SocketAddr::new(ip, 0));
        let mut host = [0 as libc::c_char; 1025];
        // SAFETY: `addr` is a valid sockaddr of `addr.len()` bytes; `host` is
        // a writable buffer of the given length; no service buffer.
        let rc = unsafe {
            libc::getnameinfo(
                addr.as_ptr().cast(),
                addr.len(),
                host.as_mut_ptr(),
                host.len() as _,
                std::ptr::null_mut(),
                0,
                libc::NI_NAMEREQD,
            )
        };
        if rc != 0 {
            return None;
        }
        // SAFETY: on success getnameinfo wrote a NUL-terminated string.
        let name = unsafe { std::ffi::CStr::from_ptr(host.as_ptr()) };
        let name = name.to_str().ok()?.trim_end_matches('.');
        (!name.is_empty() && name.parse::<IpAddr>().is_err()).then(|| name.to_owned())
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Networking::WinSock::{
            GetNameInfoW, WSAStartup, NI_NAMEREQD, WSADATA,
        };
        static WINSOCK: std::sync::Once = std::sync::Once::new();
        // SAFETY: WSAStartup fills `data`; Winsock stays loaded for the
        // process (std's own sockets do the same).
        WINSOCK.call_once(|| unsafe {
            let mut data: WSADATA = std::mem::zeroed();
            WSAStartup(0x0202, &mut data);
        });
        let addr = socket2::SockAddr::from(SocketAddr::new(ip, 0));
        let mut host = [0u16; 1025];
        // SAFETY: as getnameinfo above, with a UTF-16 buffer.
        let rc = unsafe {
            GetNameInfoW(
                addr.as_ptr().cast(),
                addr.len(),
                host.as_mut_ptr(),
                host.len() as u32,
                std::ptr::null_mut(),
                0,
                NI_NAMEREQD as i32,
            )
        };
        if rc != 0 {
            return None;
        }
        let end = host.iter().position(|&c| c == 0).unwrap_or(host.len());
        let name = String::from_utf16(&host[..end]).ok()?;
        let name = name.trim_end_matches('.');
        (!name.is_empty() && name.parse::<IpAddr>().is_err()).then(|| name.to_owned())
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = ip;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_has_a_name() {
        // /etc/hosts (or the platform's equivalent) names 127.0.0.1.
        let name = system_name("127.0.0.1".parse().unwrap());
        assert!(name.is_some_and(|n| !n.is_empty()));
    }
}
