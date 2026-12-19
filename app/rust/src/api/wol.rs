//! Wake-on-LAN for Dart — an adapter over `hoplens_scan::wake`.

use std::net::SocketAddr;

use anyhow::anyhow;
use hoplens_scan as scan;

/// Where the magic packets went.
pub struct WakeResult {
    /// The MAC address, normalised: `00:1a:2b:3c:4d:5e`.
    pub mac: String,
    /// `255.255.255.255:9`, `192.168.1.255:9`…
    pub sent_to: Vec<String>,
}

/// A MAC address in any common spelling, normalised, or why it is not one.
#[flutter_rust_bridge::frb(sync)]
pub fn normalize_mac(mac: String) -> anyhow::Result<String> {
    scan::parse_mac(&mac)
        .map(|m| scan::format_mac(&m))
        .map_err(|e| anyhow!(e))
}

/// Sends the magic packet for `mac` to `port` (9 by default in the UI).
/// `to` empty: the broadcast addresses of the networks this device is on;
/// a host or an IP address: only there (a router that forwards the port to
/// its LAN's broadcast, or a directed broadcast typed by hand).
pub fn wake_on_lan(mac: String, to: Option<String>, port: u16) -> anyhow::Result<WakeResult> {
    let m = scan::parse_mac(&mac).map_err(|e| anyhow!(e))?;
    let targets = match to.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        None => scan::broadcast_addrs(port),
        Some(host) => {
            let ip = hoplens_probe::resolve_with(host, hoplens_probe::Family::Auto)?;
            vec![SocketAddr::new(ip, port)]
        }
    };
    let sent = scan::wake(&m, None, &targets)
        .map_err(|e| anyhow!("could not send the magic packet: {e}"))?;
    Ok(WakeResult {
        mac: scan::format_mac(&m),
        sent_to: sent.iter().map(ToString::to_string).collect(),
    })
}
