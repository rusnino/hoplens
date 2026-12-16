//! The TCP stack's own view of a connection: smoothed RTT and the segments
//! it retransmitted (`TCP_INFO`, Linux and Android). iOS has no public
//! equivalent, so there the iperf3 client keeps the connection time as RTT
//! and the server's retransmit count.

// Elsewhere only the tests parse a `tcp_info`.
#![cfg_attr(not(any(target_os = "linux", target_os = "android")), allow(dead_code))]

use std::time::Duration;

/// What `TCP_INFO` says about one connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct TcpInfo {
    /// Smoothed round-trip time (`tcpi_rtt`).
    pub rtt: Duration,
    /// Segments retransmitted over the connection's life
    /// (`tcpi_total_retrans`).
    pub total_retrans: u32,
}

/// `struct tcp_info` up to `tcpi_total_retrans`: eight one-byte fields,
/// then 32-bit ones. The layout is kernel ABI and has only grown at its end
/// since Linux 2.6.
const RTT_OFFSET: usize = 68;
const TOTAL_RETRANS_OFFSET: usize = 100;
const LEN: usize = TOTAL_RETRANS_OFFSET + 4;

/// Parse the bytes `getsockopt(TCP_INFO)` filled (native byte order).
pub(crate) fn parse(buf: &[u8]) -> Option<TcpInfo> {
    let u32_at = |at: usize| -> Option<u32> {
        Some(u32::from_ne_bytes(buf.get(at..at + 4)?.try_into().ok()?))
    };
    Some(TcpInfo {
        rtt: Duration::from_micros(u32_at(RTT_OFFSET)?.into()),
        total_retrans: u32_at(TOTAL_RETRANS_OFFSET)?,
    })
}

/// A duplicate of a data connection's socket, kept to read its TCP state
/// while a task owns the stream. Windows has no `TCP_INFO` to read, so
/// nothing is kept there.
#[cfg(unix)]
pub(crate) type Dup = std::os::fd::OwnedFd;
#[cfg(not(unix))]
pub(crate) struct Dup;

/// Duplicates `sock` for [`read`].
#[cfg(unix)]
pub(crate) fn dup(sock: &tokio::net::TcpStream) -> Option<Dup> {
    std::os::fd::AsFd::as_fd(sock).try_clone_to_owned().ok()
}

#[cfg(not(unix))]
pub(crate) fn dup(_sock: &tokio::net::TcpStream) -> Option<Dup> {
    None
}

/// `TCP_INFO` of the socket `fd`.
#[cfg(any(target_os = "linux", target_os = "android"))]
pub(crate) fn read(fd: &Dup) -> Option<TcpInfo> {
    use std::os::fd::AsRawFd;
    let mut buf = [0u8; LEN];
    let mut len = LEN as libc::socklen_t;
    // SAFETY: valid fd; the pointer and length describe `buf`, which the
    // kernel fills with at most `len` bytes.
    let rc = unsafe {
        libc::getsockopt(
            fd.as_raw_fd(),
            libc::IPPROTO_TCP,
            libc::TCP_INFO,
            buf.as_mut_ptr().cast(),
            &mut len,
        )
    };
    (rc == 0).then(|| parse(&buf[..len as usize])).flatten()
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "android"))))]
pub(crate) fn read(_fd: &Dup) -> Option<TcpInfo> {
    None
}

#[cfg(not(unix))]
pub(crate) fn read(_fd: &Dup) -> Option<TcpInfo> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rtt_and_retransmits() {
        let mut buf = [0u8; LEN];
        buf[RTT_OFFSET..RTT_OFFSET + 4].copy_from_slice(&23_456u32.to_ne_bytes());
        buf[TOTAL_RETRANS_OFFSET..LEN].copy_from_slice(&7u32.to_ne_bytes());
        let info = parse(&buf).unwrap();
        assert_eq!(info.rtt, Duration::from_micros(23_456));
        assert_eq!(info.total_retrans, 7);
        // A kernel older than the field: nothing.
        assert_eq!(parse(&buf[..100]), None);
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    #[test]
    fn reads_a_loopback_connection() {
        use std::io::{Read, Write};
        use std::os::fd::AsFd;
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut client = std::net::TcpStream::connect(server.local_addr().unwrap()).unwrap();
        let (mut peer, _) = server.accept().unwrap();
        client.write_all(b"ping").unwrap();
        let mut got = [0u8; 4];
        peer.read_exact(&mut got).unwrap();
        let info = read(&client.as_fd().try_clone_to_owned().unwrap()).expect("TCP_INFO");
        assert!(info.rtt < Duration::from_secs(1), "{info:?}");
        assert_eq!(info.total_retrans, 0);
    }
}
