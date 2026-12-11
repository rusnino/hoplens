//! Linux / Android: ICMP errors for ping sockets arrive on the socket error
//! queue, not through `recvfrom`. Enable `IP_RECVERR`, wait for `POLLERR`,
//! then read with `recvmsg(MSG_ERRQUEUE)`.
//!
//! The queued message carries:
//! - a `sock_extended_err` control message with the ICMP type/code and the
//!   address of the router that sent it (`SO_EE_OFFENDER`);
//! - as data, our original Echo Request — used to match the sequence number.

use std::io;
use std::mem::{size_of, zeroed};
use std::net::Ipv4Addr;
use std::os::fd::RawFd;
use std::time::Duration;

/// An ICMP error matched from the error queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueuedIcmpError {
    pub icmp_type: u8,
    pub icmp_code: u8,
    pub offender: Option<Ipv4Addr>,
    /// Sequence number of the probe that triggered the error.
    pub seq: Option<u16>,
}

pub fn enable(fd: RawFd) -> io::Result<()> {
    let on: libc::c_int = 1;
    // SAFETY: valid fd, pointer and length describe a live c_int.
    let rc = unsafe {
        libc::setsockopt(
            fd,
            libc::IPPROTO_IP,
            libc::IP_RECVERR,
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

    // SAFETY: walking the control buffer the kernel just filled, via the
    // libc CMSG helpers that bound every step by msg_controllen.
    unsafe {
        let mut cmsg = libc::CMSG_FIRSTHDR(&msg);
        while !cmsg.is_null() {
            let c = &*cmsg;
            if c.cmsg_level == libc::IPPROTO_IP && c.cmsg_type == libc::IP_RECVERR {
                let ee = libc::CMSG_DATA(cmsg) as *const libc::sock_extended_err;
                let ee_val = std::ptr::read_unaligned(ee);
                if ee_val.ee_origin != libc::SO_EE_ORIGIN_ICMP {
                    return Ok(None);
                }
                let sa = libc::SO_EE_OFFENDER(ee) as *const libc::sockaddr_in;
                let sa_val = std::ptr::read_unaligned(sa);
                let offender = (sa_val.sin_family == libc::AF_INET as libc::sa_family_t)
                    .then(|| Ipv4Addr::from(u32::from_be(sa_val.sin_addr.s_addr)));
                return Ok(Some(QueuedIcmpError {
                    icmp_type: ee_val.ee_type,
                    icmp_code: ee_val.ee_code,
                    offender,
                    seq,
                }));
            }
            cmsg = libc::CMSG_NXTHDR(&msg, cmsg);
        }
    }
    Ok(None)
}
