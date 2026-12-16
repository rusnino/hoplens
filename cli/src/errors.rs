//! Socket errors in plain language, with what to do about them on a desktop.

use std::io::{self, ErrorKind};
use std::net::IpAddr;

use anyhow::anyhow;

/// An error from opening or using an ICMP socket toward `target`.
pub fn probe_error(target: IpAddr, e: io::Error) -> anyhow::Error {
    let family = if target.is_ipv6() { "IPv6" } else { "IPv4" };
    let other = if target.is_ipv6() { "IPv4" } else { "IPv6" };
    match e.kind() {
        // Linux allows ICMP datagram ("ping") sockets only to the groups in
        // net.ipv4.ping_group_range (docs/probing.md); most distributions
        // allow everyone, some leave it closed.
        ErrorKind::PermissionDenied if cfg!(target_os = "linux") => anyhow!(
            "this system does not let your user open ICMP (ping) sockets. Allow them for all \
             groups: sudo sysctl -w net.ipv4.ping_group_range=\"0 2147483647\" \
             (add it to /etc/sysctl.d/ to keep it)"
        ),
        ErrorKind::NetworkUnreachable => {
            anyhow!("this network has no {family} route. Try a host name or an {other} address.")
        }
        // macOS Local Network privacy refuses packets to local devices with
        // EHOSTUNREACH. Terminal and SSH sessions are exempt; other apps that
        // start hoplens (an IDE, a launch agent) need the permission.
        ErrorKind::HostUnreachable
            if cfg!(target_os = "macos") && hoplens_probe::is_local_network(target) =>
        {
            anyhow!(
                "macOS blocked probes to {target}: allow Local Network access for the app that \
                 runs hoplens in System Settings › Privacy & Security › Local Network"
            )
        }
        // Windows, for the probes that still need ICMP sockets: the core's
        // own message says what works there.
        ErrorKind::Unsupported => anyhow!("{e}"),
        _ if e.raw_os_error() == Some(eafnosupport()) => {
            anyhow!("{family} is not available on this system")
        }
        _ => anyhow::Error::new(e).context("cannot send ICMP probes"),
    }
}

// EAFNOSUPPORT differs between Linux and Darwin.
#[cfg(target_os = "macos")]
const fn eafnosupport() -> i32 {
    47
}
#[cfg(windows)]
const fn eafnosupport() -> i32 {
    10047 // WSAEAFNOSUPPORT
}
#[cfg(not(any(target_os = "macos", windows)))]
const fn eafnosupport() -> i32 {
    97
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreachable_networks_suggest_the_other_version() {
        let ip: IpAddr = "2001:db8::1".parse().unwrap();
        let e = probe_error(ip, io::Error::from(ErrorKind::NetworkUnreachable));
        assert_eq!(
            e.to_string(),
            "this network has no IPv6 route. Try a host name or an IPv4 address."
        );
    }

    #[test]
    fn other_errors_keep_their_cause() {
        let ip: IpAddr = "192.0.2.1".parse().unwrap();
        let e = probe_error(ip, io::Error::other("boom"));
        assert_eq!(format!("{e:#}"), "cannot send ICMP probes: boom");
    }
}
