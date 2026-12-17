//! The host a command probes, and the time values on its command line.

use std::net::IpAddr;
use std::time::Duration;

use anyhow::anyhow;
use clap::Args;
use hoplens_probe::Family;

#[derive(Args, Debug)]
pub struct TargetArgs {
    /// Host name or IP address.
    #[arg(value_hint = clap::ValueHint::Hostname)]
    pub host: String,
    /// IPv4 only.
    #[arg(short = '4', long, conflicts_with = "ipv6")]
    pub ipv4: bool,
    /// IPv6 only (an IPv4-only host through the network's NAT64).
    #[arg(short = '6', long)]
    pub ipv6: bool,
}

impl TargetArgs {
    pub fn family(&self) -> Family {
        match (self.ipv4, self.ipv6) {
            (true, _) => Family::V4,
            (_, true) => Family::V6,
            _ => Family::Auto,
        }
    }

    /// The address to probe: the system resolver's first routable address
    /// of the chosen IP version (core `resolve_with`).
    pub fn resolve(&self) -> anyhow::Result<IpAddr> {
        hoplens_probe::resolve_with(&self.host, self.family()).map_err(|e| match self.family() {
            Family::Auto => anyhow!(e),
            _ => anyhow!("{e} (try without -4/-6)"),
        })
    }

    /// "example.com (93.184.215.14)", or just the address when it was typed.
    pub fn label(&self, ip: IpAddr) -> String {
        let host = self.host.trim();
        if host.trim_start_matches('[').trim_end_matches(']') == ip.to_string() {
            ip.to_string()
        } else {
            format!("{host} ({ip})")
        }
    }
}

/// Seconds from the command line ("1", "0.5"), at least `min`.
pub fn seconds(value: f64, min: f64, what: &str) -> anyhow::Result<Duration> {
    if !value.is_finite() || value < min {
        anyhow::bail!("{what} must be at least {min} s");
    }
    Ok(Duration::from_secs_f64(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(host: &str) -> TargetArgs {
        TargetArgs {
            host: host.into(),
            ipv4: false,
            ipv6: false,
        }
    }

    #[test]
    fn labels_name_the_address_once() {
        let ip: IpAddr = "192.0.2.1".parse().unwrap();
        assert_eq!(target("192.0.2.1").label(ip), "192.0.2.1");
        assert_eq!(target("example.com").label(ip), "example.com (192.0.2.1)");
        let v6: IpAddr = "2001:db8::1".parse().unwrap();
        assert_eq!(target("[2001:db8::1]").label(v6), "2001:db8::1");
    }

    #[test]
    fn literals_resolve_offline() {
        assert_eq!(
            target("127.0.0.1").resolve().unwrap(),
            "127.0.0.1".parse::<IpAddr>().unwrap()
        );
        let v4_only = TargetArgs {
            ipv4: true,
            ..target("2001:db8::1")
        };
        let e = v4_only.resolve().unwrap_err().to_string();
        assert!(e.contains("IPv6 address"), "{e}");
    }

    #[test]
    fn seconds_have_a_floor() {
        assert_eq!(seconds(0.5, 0.1, "x").unwrap(), Duration::from_millis(500));
        assert!(seconds(0.05, 0.1, "interval").is_err());
        assert!(seconds(f64::NAN, 0.1, "x").is_err());
    }
}
