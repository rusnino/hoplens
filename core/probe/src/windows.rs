//! Windows: Echo Requests through the IP Helper API (`IcmpSendEcho2`,
//! `Icmp6SendEcho2`). Windows has no ICMP datagram ("ping") sockets, and raw
//! sockets need an administrator; this API needs neither. Windows chooses
//! the ICMP identifier and sequence number itself, and the call blocks until
//! a reply, an ICMP error or the timeout.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::ptr;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{GetLastError, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    Icmp6CreateFile, Icmp6SendEcho2, IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho2,
    ICMPV6_ECHO_REPLY_LH, ICMP_ECHO_REPLY, IP_OPTION_INFORMATION,
};
use windows_sys::Win32::Networking::WinSock::{AF_INET6, SOCKADDR_IN6};

use crate::Outcome;

// Reply status codes (ipexport.h); the IPv6 names share most numbers.
const IP_SUCCESS: u32 = 0;
const IP_DEST_NET_UNREACHABLE: u32 = 11002; // IPv6: no route
const IP_DEST_HOST_UNREACHABLE: u32 = 11003; // IPv6: address unreachable
const IP_DEST_PROT_UNREACHABLE: u32 = 11004; // IPv6: administratively prohibited
const IP_DEST_PORT_UNREACHABLE: u32 = 11005;
const IP_PACKET_TOO_BIG: u32 = 11009;
const IP_REQ_TIMED_OUT: u32 = 11010;
const IP_TTL_EXPIRED_TRANSIT: u32 = 11013; // IPv6: hop limit exceeded
const IP_TTL_EXPIRED_REASSEM: u32 = 11014;
const IP_DEST_UNREACHABLE: u32 = 11040; // IPv6, other codes
const IP_TIME_EXCEEDED: u32 = 11041; // IPv6

/// Don't Fragment (`IP_FLAG_DF`).
const IP_FLAG_DF: u8 = 0x2;

/// An ICMP handle, closed on drop.
struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: a handle from IcmpCreateFile / Icmp6CreateFile, closed once.
        unsafe {
            IcmpCloseHandle(self.0);
        }
    }
}

fn open(v6: bool) -> io::Result<Handle> {
    // SAFETY: no arguments; the result is checked.
    let h = unsafe {
        if v6 {
            Icmp6CreateFile()
        } else {
            IcmpCreateFile()
        }
    };
    if h == INVALID_HANDLE_VALUE || h.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(Handle(h))
}

/// One Echo Request with `data` as its payload; `ttl` (hop limit) when
/// given, Don't Fragment on request (IPv4).
pub(crate) fn echo(
    target: IpAddr,
    ttl: Option<u32>,
    timeout: Duration,
    data: &[u8],
    dont_fragment: bool,
) -> io::Result<Outcome> {
    let size = u16::try_from(data.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "payload too large"))?;
    let opts = IP_OPTION_INFORMATION {
        Ttl: ttl.map_or(128, |t| t.clamp(1, 255) as u8),
        Tos: 0,
        Flags: if dont_fragment { IP_FLAG_DF } else { 0 },
        OptionsSize: 0,
        OptionsData: ptr::null_mut(),
    };
    // The reply struct, the echoed data, 8 bytes for an ICMP error and room
    // for the error's quoted packet; u64 cells keep the struct aligned.
    let len = std::mem::size_of::<ICMP_ECHO_REPLY>() + data.len() + 8 + 576;
    let mut buf = vec![0u64; len.div_ceil(8)];
    let buf_bytes = (buf.len() * 8) as u32;
    let ms = timeout.as_millis().clamp(1, u128::from(u32::MAX)) as u32;
    let started = Instant::now();
    let replies = match target {
        IpAddr::V4(v4) => {
            let h = open(false)?;
            // SAFETY: all pointers are valid for the call; the buffer is
            // `buf_bytes` long; no event or APC, so the call is synchronous.
            unsafe {
                IcmpSendEcho2(
                    h.0,
                    ptr::null_mut(),
                    None,
                    ptr::null(),
                    u32::from_ne_bytes(v4.octets()),
                    data.as_ptr().cast(),
                    size,
                    &opts,
                    buf.as_mut_ptr().cast(),
                    buf_bytes,
                    ms,
                )
            }
        }
        IpAddr::V6(v6) => {
            let h = open(true)?;
            // SAFETY: zeroed sockaddrs are valid; only family and address set.
            let mut source: SOCKADDR_IN6 = unsafe { std::mem::zeroed() };
            source.sin6_family = AF_INET6;
            let mut dest: SOCKADDR_IN6 = unsafe { std::mem::zeroed() };
            dest.sin6_family = AF_INET6;
            dest.sin6_addr.u.Byte = v6.octets();
            // SAFETY: as for IPv4.
            unsafe {
                Icmp6SendEcho2(
                    h.0,
                    ptr::null_mut(),
                    None,
                    ptr::null(),
                    &source,
                    &dest,
                    data.as_ptr().cast(),
                    size,
                    &opts,
                    buf.as_mut_ptr().cast(),
                    buf_bytes,
                    ms,
                )
            }
        }
    };
    let rtt = started.elapsed();
    if replies == 0 {
        // SAFETY: reads the calling thread's last error.
        let err = unsafe { GetLastError() };
        return match err {
            IP_REQ_TIMED_OUT => Ok(Outcome::Timeout),
            other => match outcome(other, target, rtt, target.is_ipv6()) {
                Some(o) => Ok(o),
                None => Err(io::Error::from_raw_os_error(other as i32)),
            },
        };
    }
    let (status, from) = match target {
        IpAddr::V4(_) => {
            // SAFETY: the API wrote at least one ICMP_ECHO_REPLY at the start
            // of the aligned buffer.
            let r: ICMP_ECHO_REPLY = unsafe { ptr::read(buf.as_ptr().cast()) };
            (
                r.Status,
                IpAddr::V4(Ipv4Addr::from(r.Address.to_ne_bytes())),
            )
        }
        IpAddr::V6(_) => {
            // SAFETY: as above, an ICMPV6_ECHO_REPLY.
            let r: ICMPV6_ECHO_REPLY_LH = unsafe { ptr::read(buf.as_ptr().cast()) };
            let mut octets = [0u8; 16];
            // A copy: the struct is packed.
            let words = r.Address.sin6_addr;
            for (i, w) in words.iter().enumerate() {
                octets[2 * i..2 * i + 2].copy_from_slice(&w.to_ne_bytes());
            }
            (r.Status, IpAddr::V6(Ipv6Addr::from(octets)))
        }
    };
    outcome(status, from, rtt, target.is_ipv6())
        .ok_or_else(|| io::Error::other(format!("ICMP status {status}")))
}

/// A reply status as an [`Outcome`]; `None` for one that is no answer at
/// all (a local failure). Unreachable codes are the ICMP ones of the family.
fn outcome(status: u32, from: IpAddr, rtt: Duration, v6: bool) -> Option<Outcome> {
    let unreachable = |code: u8| Some(Outcome::Unreachable { from, code, rtt });
    match status {
        IP_SUCCESS => Some(Outcome::EchoReply { from, rtt }),
        IP_TTL_EXPIRED_TRANSIT | IP_TTL_EXPIRED_REASSEM | IP_TIME_EXCEEDED => {
            Some(Outcome::TimeExceeded { from, rtt })
        }
        IP_REQ_TIMED_OUT => Some(Outcome::Timeout),
        IP_DEST_NET_UNREACHABLE => unreachable(0),
        IP_DEST_HOST_UNREACHABLE => unreachable(if v6 { 3 } else { 1 }),
        IP_DEST_PROT_UNREACHABLE => unreachable(if v6 { 1 } else { 2 }),
        IP_DEST_PORT_UNREACHABLE => unreachable(if v6 { 4 } else { 3 }),
        // IPv4 "fragmentation needed"; IPv6 reports Packet Too Big apart.
        IP_PACKET_TOO_BIG => unreachable(4),
        IP_DEST_UNREACHABLE => unreachable(0),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses() {
        let from: IpAddr = "192.0.2.1".parse().unwrap();
        let rtt = Duration::from_millis(3);
        assert_eq!(
            outcome(0, from, rtt, false),
            Some(Outcome::EchoReply { from, rtt })
        );
        assert_eq!(
            outcome(11013, from, rtt, false),
            Some(Outcome::TimeExceeded { from, rtt })
        );
        assert_eq!(
            outcome(11005, from, rtt, false),
            Some(Outcome::Unreachable { from, code: 3, rtt })
        );
        assert_eq!(
            outcome(11005, from, rtt, true),
            Some(Outcome::Unreachable { from, code: 4, rtt })
        );
        assert_eq!(outcome(11010, from, rtt, false), Some(Outcome::Timeout));
        assert_eq!(outcome(11050, from, rtt, false), None);
    }
}
