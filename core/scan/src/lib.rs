//! LAN and TCP port scans for HopLens, without raw sockets or root: ICMP
//! datagram sockets for the ping sweep, plain `connect()` for ports, and the
//! system resolver for names, so everything runs inside an iOS/Android app.
//! See docs/scanning.md.

mod lan;
mod lan6;
pub mod netbios;
mod ports;
mod tcp;
mod web;
mod wol;

pub use lan::{
    interface_kind, lan_candidates, parse_cidr, scan_lan, scan_targets, LanCandidate, LanEvent,
    LanHost, LanOptions, LanPhase, LIVENESS_PORTS, MAX_SCAN_PREFIX, SERVICE_PORTS,
    WIDE_SCAN_PREFIX,
};
pub use lan6::{eui64_mac, ipv6_neighbours, match_ipv4, Lan6Options, Neighbour6};
pub use netbios::NetbiosNames;
pub use ports::{
    common_ports, device_hint, parse_ports, service_name, PortSpecError, COMMON, MAX_PORTS,
};
pub use tcp::{clean_banner, scan_ports, PortResult, PortState, ScanOptions};
pub use web::{
    web_answer, web_answers, web_answers_trusting, web_kind, WebAnswer, WebKind, WEB_TIMEOUT,
};
pub use wol::{
    broadcast_addrs, directed_broadcast, format_mac, magic_packet, parse_mac, wake, WOL_PORT,
    WOL_REPEAT,
};

/// A random 16-bit value (transaction ids), from std's per-instance keys.
pub(crate) fn random_u16() -> u16 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u8(0);
    h.finish() as u16
}

/// Raise the soft open-file limit toward the hard one (iOS starts apps at
/// 256), so a scan's sockets fit next to the app's own. Best effort.
pub(crate) fn raise_fd_limit() {
    #[cfg(unix)]
    {
        const WANT: libc::rlim_t = 4096;
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: both calls get a valid pointer to a live rlimit.
        unsafe {
            if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) == 0 && limit.rlim_cur < WANT {
                limit.rlim_cur = WANT.min(limit.rlim_max);
                libc::setrlimit(libc::RLIMIT_NOFILE, &limit);
            }
        }
    }
}
