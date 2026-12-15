//! Linux / Android: ICMP errors for ping sockets arrive on the socket error
//! queue, not through `recvfrom`. Enable `IP_RECVERR` (`IPV6_RECVERR` for
//! ICMPv6), wait for `POLLERR`, then read with `recvmsg(MSG_ERRQUEUE)`.
//!
//! The queued message carries:
//! - a `sock_extended_err` control message with the ICMP type/code and the
//!   address of the router that sent it (`SO_EE_OFFENDER`);
//! - as data, what the router quoted of our probe: the Echo Request for a
//!   ping socket, the payload after the UDP header for a UDP socket — used
//!   to match the sequence number.

use std::io;
use std::mem::{size_of, zeroed};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::os::fd::RawFd;
use std::time::Duration;

/// An ICMP error matched from the error queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueuedIcmpError {
    pub icmp_type: u8,
    pub icmp_code: u8,
    pub offender: Option<IpAddr>,
    /// Sequence number of the probe that triggered the error (ping sockets:
    /// the quoted Echo Request's).
    pub seq: Option<u16>,
    /// The first bytes of the quoted data, `head_len` of them.
    pub head: [u8; 8],
    pub head_len: usize,
    /// `ee_info`: the next-hop MTU for "Fragmentation Needed" and
    /// "Packet Too Big".
    pub info: u32,
}

pub fn enable(fd: RawFd, v6: bool) -> io::Result<()> {
    let on: libc::c_int = 1;
    let (level, name) = if v6 {
        (libc::IPPROTO_IPV6, libc::IPV6_RECVERR)
    } else {
        (libc::IPPROTO_IP, libc::IP_RECVERR)
    };
    // SAFETY: valid fd, pointer and length describe a live c_int.
    let rc = unsafe {
        libc::setsockopt(
            fd,
            level,
            name,
            (&on as *const libc::c_int).cast(),
            size_of::<libc::c_int>() as libc::socklen_t,
        )
    };
    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Readiness of the socket after [`wait`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ready {
    pub readable: bool,
    pub error: bool,
}

/// Wait until data or a queued error is available, or the timeout expires.
pub fn wait(fd: RawFd, timeout: Duration) -> io::Result<Ready> {
    let mut pfd = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    let ms = timeout.as_millis().clamp(1, i32::MAX as u128) as libc::c_int;
    // SAFETY: one valid pollfd.
    let rc = unsafe { libc::poll(&mut pfd, 1, ms) };
    if rc < 0 {
        let e = io::Error::last_os_error();
        if e.kind() == io::ErrorKind::Interrupted {
            return Ok(Ready {
                readable: false,
                error: false,
            });
        }
        return Err(e);
    }
    Ok(Ready {
        readable: pfd.revents & libc::POLLIN != 0,
        error: pfd.revents & libc::POLLERR != 0,
    })
}

/// Read one entry from the error queue. `Ok(None)` when the queue is empty
/// or the entry is not an ICMP error.
pub fn recv(fd: RawFd) -> io::Result<Option<QueuedIcmpError>> {
    let mut data = [0u8; 576];
    let mut control = [0u64; 64]; // u64 for cmsghdr alignment
    let mut iov = libc::iovec {
        iov_base: data.as_mut_ptr().cast(),
        iov_len: data.len(),
    };
    // SAFETY: msghdr is plain data; zero is a valid initial state.
    let mut msg: libc::msghdr = unsafe { zeroed() };
    msg.msg_iov = &mut iov;
    msg.msg_iovlen = 1;
    msg.msg_control = control.as_mut_ptr().cast();
    msg.msg_controllen = size_of::<[u64; 64]>() as _;

    // SAFETY: msg points at live buffers for the duration of the call.
    let n = unsafe { libc::recvmsg(fd, &mut msg, libc::MSG_ERRQUEUE | libc::MSG_DONTWAIT) };
    if n < 0 {
        let e = io::Error::last_os_error();
        return if e.kind() == io::ErrorKind::WouldBlock {
            Ok(None)
        } else {
            Err(e)
        };
    }
    let payload = &data[..n as usize];
    let seq = (payload.len() >= 8).then(|| u16::from_be_bytes([payload[6], payload[7]]));
    let head_len = payload.len().min(8);
    let mut head = [0u8; 8];
    head[..head_len].copy_from_slice(&payload[..head_len]);

    // SAFETY: walking the control buffer the kernel just filled, via the
    // libc CMSG helpers that bound every step by msg_controllen.
    unsafe {
        let mut cmsg = libc::CMSG_FIRSTHDR(&msg);
        while !cmsg.is_null() {
            let c = &*cmsg;
            let v4 = c.cmsg_level == libc::IPPROTO_IP && c.cmsg_type == libc::IP_RECVERR;
            let v6 = c.cmsg_level == libc::IPPROTO_IPV6 && c.cmsg_type == libc::IPV6_RECVERR;
            if v4 || v6 {
                let ee = libc::CMSG_DATA(cmsg) as *const libc::sock_extended_err;
                let ee_val = std::ptr::read_unaligned(ee);
                let icmp = if v6 {
                    libc::SO_EE_ORIGIN_ICMP6
                } else {
                    libc::SO_EE_ORIGIN_ICMP
                };
                if ee_val.ee_origin != icmp {
                    return Ok(None);
                }
                let offender = offender(libc::SO_EE_OFFENDER(ee));
                return Ok(Some(QueuedIcmpError {
                    icmp_type: ee_val.ee_type,
                    icmp_code: ee_val.ee_code,
                    offender,
                    seq,
                    head,
                    head_len,
                    info: ee_val.ee_info,
                }));
            }
            cmsg = libc::CMSG_NXTHDR(&msg, cmsg);
        }
    }
    Ok(None)
}

/// The router that sent the ICMP error (`SO_EE_OFFENDER`), IPv4 or IPv6.
///
/// # Safety
/// `sa` must point into a control message the kernel filled (it is followed
/// by a full `sockaddr_in6`-sized area for IPv6 errors).
unsafe fn offender(sa: *const libc::sockaddr) -> Option<IpAddr> {
    let family = std::ptr::read_unaligned(sa).sa_family;
    if family == libc::AF_INET as libc::sa_family_t {
        let v4 = std::ptr::read_unaligned(sa as *const libc::sockaddr_in);
        Some(IpAddr::V4(Ipv4Addr::from(u32::from_be(v4.sin_addr.s_addr))))
    } else if family == libc::AF_INET6 as libc::sa_family_t {
        let v6 = std::ptr::read_unaligned(sa as *const libc::sockaddr_in6);
        Some(IpAddr::V6(Ipv6Addr::from(v6.sin6_addr.s6_addr)))
    } else {
        None
    }
}
