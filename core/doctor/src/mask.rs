//! The device's own public addresses hidden in a ticket report ("hide
//! addresses"). Only those identify someone: private, link-local and
//! carrier-NAT addresses help the reader and stay, and so do the servers'
//! addresses (1.1.1.1, the host that was checked).

use std::net::IpAddr;

use hoplens_netinfo::Scope;

/// `ip` with its host part hidden: `37.99.x.x`, `2a11:6c7:1104::x`.
pub fn mask_ip(ip: IpAddr) -> String {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            format!("{}.{}.x.x", o[0], o[1])
        }
        IpAddr::V6(v6) => {
            let s = v6.segments();
            format!("{:x}:{:x}:{:x}::x", s[0], s[1], s[2])
        }
    }
}

/// Whether `ip` is one of `own` (public ones only), or an IPv6 address in
/// the same /64 as one of them (the other addresses of this device).
fn is_own(ip: IpAddr, own: &[IpAddr]) -> bool {
    if Scope::of(ip) != Scope::Global {
        return false;
    }
    own.iter().any(|&o| match (ip, o) {
        (IpAddr::V6(a), IpAddr::V6(b)) => a.segments()[..4] == b.segments()[..4],
        _ => ip == o,
    })
}

/// `text` with the addresses of `own` (and their IPv6 /64) masked; an IPv4
/// address keeps its `:port`.
pub fn mask_text(text: &str, own: &[IpAddr]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run = String::new();
    for c in text.chars() {
        if c.is_ascii_hexdigit() || c == '.' || c == ':' {
            run.push(c);
        } else {
            out.push_str(&mask_token(&run, own));
            run.clear();
            out.push(c);
        }
    }
    out.push_str(&mask_token(&run, own));
    out
}

/// One run of address characters, masked if it is (or holds) an own address.
fn mask_token(token: &str, own: &[IpAddr]) -> String {
    // As it stands first: an IPv6 network ends in "::".
    if let Ok(ip) = token.parse::<IpAddr>() {
        return if is_own(ip, own) {
            mask_ip(ip)
        } else {
            token.to_owned()
        };
    }
    // Sentence punctuation after an address ("…from 1.2.3.4.").
    let core = token.trim_end_matches(['.', ':']);
    let tail = &token[core.len()..];
    if let Ok(ip) = core.parse::<IpAddr>() {
        return if is_own(ip, own) {
            mask_ip(ip) + tail
        } else {
            token.to_owned()
        };
    }
    // IPv4 with a port.
    if let Some((host, port)) = core.rsplit_once(':') {
        if let Ok(ip @ IpAddr::V4(_)) = host.parse::<IpAddr>() {
            if is_own(ip, own) {
                return format!("{}:{port}{tail}", mask_ip(ip));
            }
        }
    }
    token.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own() -> Vec<IpAddr> {
        vec![
            "37.99.66.90".parse().unwrap(),
            "2a11:6c7:1104:8900::1".parse().unwrap(),
            "192.168.212.5".parse().unwrap(),
        ]
    }

    #[test]
    fn own_public_addresses_are_hidden() {
        let text = "IPv4 37.99.66.90 (AS21299), from 37.99.66.90:51000, gateway 192.168.212.1, \
                    IPv6 2a11:6c7:1104:8900:5c3c:4781:9cb4:a736/64, link fe80::1, carrier 100.64.1.2.";
        assert_eq!(
            mask_text(text, &own()),
            "IPv4 37.99.x.x (AS21299), from 37.99.x.x:51000, gateway 192.168.212.1, \
             IPv6 2a11:6c7:1104::x/64, link fe80::1, carrier 100.64.1.2."
        );
    }

    #[test]
    fn a_grouped_prefix_is_hidden_too() {
        assert_eq!(
            mask_text(
                "en0 192.168.212.153/24, 2a11:6c7:1104:8900::/64 (9 addresses)",
                &own()
            ),
            "en0 192.168.212.153/24, 2a11:6c7:1104::x/64 (9 addresses)"
        );
    }

    #[test]
    fn servers_words_and_numbers_stay() {
        let text = "TCP 443 to 1.1.1.1:443, [2606:4700:4700::1111]:443 and 2a11:6c7:1104:9999::5; \
                    added 3 cafe routes in 12.5 ms at 14:05:33 to comp35-16.2day.kz, 37.99.66.91";
        assert_eq!(mask_text(text, &own()), text);
    }
}
