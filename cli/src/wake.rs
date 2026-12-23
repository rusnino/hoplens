//! `hoplens wake`: Wake-on-LAN, as the app's (core/scan, docs/scanning.md):
//! the magic packet over UDP to the broadcast addresses of the networks
//! this computer is on, or to the one address given. No privileges.

use std::net::SocketAddr;
use std::process::ExitCode;

use anyhow::anyhow;
use clap::Args;
use hoplens_scan as scan;
use serde::Serialize;

#[derive(Args, Debug)]
pub struct WakeArgs {
    /// The sleeping computer's MAC address: 00:1a:2b:3c:4d:5e,
    /// 00-1A-2B-3C-4D-5E, 001a.2b3c.4d5e or 001a2b3c4d5e.
    pub mac: String,
    /// Send it only here: a directed broadcast (192.168.1.255), or a host
    /// whose router forwards the port to its network's broadcast. By
    /// default the broadcast address of each network this computer is on,
    /// and 255.255.255.255.
    #[arg(long, value_hint = clap::ValueHint::Hostname)]
    pub to: Option<String>,
    /// The UDP port: 9 by custom, 7 (echo) the other one in use.
    #[arg(short = 'p', long, default_value_t = scan::WOL_PORT)]
    pub port: u16,
    /// The SecureOn password some adapters ask for, written as a MAC
    /// address.
    #[arg(long)]
    pub password: Option<String>,
}

#[derive(Serialize)]
struct Report {
    format: &'static str,
    /// Normalised: 00:1a:2b:3c:4d:5e.
    mac: String,
    port: u16,
    /// Each got the packet [`scan::WOL_REPEAT`] times.
    sent_to: Vec<SocketAddr>,
}

pub fn run(args: &WakeArgs, json: bool) -> anyhow::Result<ExitCode> {
    let mac = scan::parse_mac(&args.mac).map_err(|e| anyhow!("{}: {e}", args.mac))?;
    let password = args.password.as_deref().map(password).transpose()?;
    let targets = match args.to.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        None => scan::broadcast_addrs(args.port),
        Some(host) => {
            let ip = hoplens_probe::resolve_with(host, hoplens_probe::Family::Auto)
                .map_err(|e| anyhow!(e))?;
            vec![SocketAddr::new(ip, args.port)]
        }
    };
    let sent = scan::wake(&mac, password.as_ref(), &targets)
        .map_err(|e| anyhow!("could not send the magic packet: {e}"))?;
    let report = Report {
        format: "hoplens-wake/1",
        mac: scan::format_mac(&mac),
        port: args.port,
        sent_to: sent,
    };
    if json {
        crate::print_json(&report)?;
    } else {
        print_text(&report);
    }
    Ok(ExitCode::SUCCESS)
}

/// Six bytes written as a MAC address is (any byte goes: it is not one).
fn password(s: &str) -> anyhow::Result<[u8; 6]> {
    let hex: String = s
        .chars()
        .filter(|c| !matches!(c, ':' | '-' | '.' | ' '))
        .collect();
    if hex.len() != 12 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        anyhow::bail!("the password {s}: six bytes in hex, as 01:02:03:04:05:06");
    }
    let mut out = [0u8; 6];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)?;
    }
    Ok(out)
}

fn print_text(r: &Report) {
    let to: Vec<String> = r.sent_to.iter().map(|a| a.ip().to_string()).collect();
    println!(
        "Magic packet for {} sent {} times to {} (UDP port {}).",
        r.mac,
        scan::WOL_REPEAT,
        to.join(", "),
        r.port
    );
    println!(
        "Nothing answers it: the computer wakes in a few seconds if its adapter has Wake-on-LAN on \
         (BIOS / UEFI and the driver's power settings) and it is asleep, not off at the switch."
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_as_json() {
        let r = Report {
            format: "hoplens-wake/1",
            mac: "00:1a:2b:3c:4d:5e".into(),
            port: 9,
            sent_to: vec!["192.168.1.255:9".parse().unwrap()],
        };
        let j = serde_json::to_value(&r).unwrap();
        assert_eq!(j["sent_to"][0], "192.168.1.255:9");
        assert_eq!(j["mac"], "00:1a:2b:3c:4d:5e");
    }

    #[test]
    fn a_bad_mac_is_refused_before_sending() {
        let args = WakeArgs {
            mac: "00:1a:2b".into(),
            to: Some("127.0.0.1".into()),
            port: 9,
            password: None,
        };
        let err = run(&args, true).unwrap_err().to_string();
        assert!(err.starts_with("00:1a:2b: "), "{err}");
    }

    #[test]
    fn passwords() {
        assert_eq!(
            password("01-02-03-04-05-ff").unwrap(),
            [1, 2, 3, 4, 5, 0xff]
        );
        assert_eq!(password("010203040506").unwrap(), [1, 2, 3, 4, 5, 6]);
        assert!(password("01:02:03").is_err());
        assert!(password("zz:02:03:04:05:06").is_err());
    }

    #[test]
    fn to_one_address() {
        // Loopback: nothing listens, nothing is woken; the packet goes out.
        let args = WakeArgs {
            mac: "001a2b3c4d5e".into(),
            to: Some("127.0.0.1".into()),
            port: 40009,
            password: Some("01-02-03-04-05-06".into()),
        };
        assert_eq!(run(&args, true).unwrap(), ExitCode::SUCCESS);
    }
}
