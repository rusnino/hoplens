//! `hoplens netinfo`: the computer's interfaces and addresses (core/netinfo).

use std::net::IpAddr;
use std::process::ExitCode;

use anyhow::Context;
use hoplens_netinfo::{self as netinfo, Scope};
use serde::Serialize;

#[derive(Serialize)]
struct Address {
    ip: IpAddr,
    prefix_len: u8,
    /// global, private, carrier NAT, link-local, loopback or special.
    scope: &'static str,
}

#[derive(Serialize)]
struct Interface {
    name: String,
    up: bool,
    running: bool,
    loopback: bool,
    addresses: Vec<Address>,
}

pub fn run(json: bool) -> anyhow::Result<ExitCode> {
    let list: Vec<Interface> = netinfo::interfaces()
        .context("cannot list network interfaces")?
        .into_iter()
        .map(|i| Interface {
            name: i.name,
            up: i.up,
            running: i.running,
            loopback: i.loopback,
            addresses: i
                .addrs
                .into_iter()
                .map(|a| Address {
                    ip: a.ip,
                    prefix_len: a.prefix_len,
                    scope: Scope::of(a.ip).label(),
                })
                .collect(),
        })
        .collect();
    if json {
        crate::print_json(&serde_json::json!({
            "format": "hoplens-netinfo/1",
            "interfaces": list,
        }))?;
    } else {
        for (n, i) in list.iter().enumerate() {
            if n > 0 {
                println!();
            }
            println!("{}  {}", i.name, state(i));
            for a in &i.addresses {
                let cidr = format!("{}/{}", a.ip, a.prefix_len);
                println!("  {cidr:<44}  {}", a.scope);
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn state(i: &Interface) -> &'static str {
    match (i.up, i.running, i.loopback) {
        (_, _, true) => "loopback",
        (true, true, _) => "up",
        (true, false, _) => "up, no link",
        (false, _, _) => "down",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states() {
        let i = |up, running, loopback| Interface {
            name: "en0".into(),
            up,
            running,
            loopback,
            addresses: vec![],
        };
        assert_eq!(state(&i(true, true, false)), "up");
        assert_eq!(state(&i(true, false, false)), "up, no link");
        assert_eq!(state(&i(false, false, false)), "down");
        assert_eq!(state(&i(true, true, true)), "loopback");
    }
}
