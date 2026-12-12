//! WHOIS over TCP/43: ask IANA, then follow `refer:` style referrals to the
//! registry (and, for thin gTLD registries, to the registrar).

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use crate::{LookupError, Result};

const MAX_HOPS: usize = 3;
const MAX_REPLY: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WhoisResponse {
    /// `host` or `host:port` that produced this text.
    pub server: String,
    pub text: String,
}

/// WHOIS for a domain, IP address or AS number ("AS13335"), starting at IANA.
/// Returns every server's reply in referral order; the last one is the most
/// specific.
pub fn whois(query: &str, timeout: Duration) -> Result<Vec<WhoisResponse>> {
    whois_from("whois.iana.org", 43, query, timeout)
}

/// Like [`whois`] but starting at a given server (used by tests).
pub fn whois_from(
    host: &str,
    port: u16,
    query: &str,
    timeout: Duration,
) -> Result<Vec<WhoisResponse>> {
    let query = query.trim();
    if query.is_empty() || query.contains(['\r', '\n']) {
        return Err(LookupError::InvalidName(query.into()));
    }
    let mut chain: Vec<WhoisResponse> = Vec::new();
    let mut next = Some((host.to_string(), port));
    while let Some((host, port)) = next.take() {
        let server = if port == 43 {
            host.clone()
        } else {
            format!("{host}:{port}")
        };
        // The root server only knows TLDs: ask it for "com", the registry
        // for "example.com". IPs and AS numbers go through unchanged.
        let asked = if chain.is_empty() {
            root_query(query)
        } else {
            query.to_string()
        };
        let text = match ask(&host, port, &asked, timeout) {
            Ok(t) => t,
            // A failing referral still leaves the earlier, less specific answer.
            Err(e) if !chain.is_empty() => {
                chain.push(WhoisResponse {
                    server,
                    text: format!("% referral failed: {e}"),
                });
                break;
            }
            Err(e) => return Err(e),
        };
        next = referral(&text).filter(|(h, p)| {
            chain.len() + 1 < MAX_HOPS
                && !chain
                    .iter()
                    .any(|r| r.server == *h || r.server == format!("{h}:{p}"))
                && !(h.eq_ignore_ascii_case(&host) && *p == port)
        });
        chain.push(WhoisResponse { server, text });
    }
    Ok(chain)
}

/// What to ask the root (IANA) server: the TLD for domain names, the query
/// itself for IP addresses, prefixes and AS numbers.
pub fn root_query(query: &str) -> String {
    let q = query.trim().trim_end_matches('.');
    let is_ip = q
        .split('/')
        .next()
        .is_some_and(|a| a.parse::<std::net::IpAddr>().is_ok());
    let is_asn = q.len() > 2
        && q[..2].eq_ignore_ascii_case("as")
        && q[2..].bytes().all(|b| b.is_ascii_digit());
    if is_ip || is_asn || !q.contains('.') {
        return q.to_string();
    }
    q.rsplit('.').next().unwrap_or(q).to_string()
}

fn ask(host: &str, port: u16, query: &str, timeout: Duration) -> Result<String> {
    let server = format!("{host}:{port}");
    let io = |source| LookupError::Io {
        server: server.clone(),
        source,
    };
    let addrs: Vec<_> = (host, port).to_socket_addrs().map_err(io)?.collect();
    let mut last = None;
    let mut stream = None;
    for a in addrs {
        match TcpStream::connect_timeout(&a, timeout) {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(e) => last = Some(e),
        }
    }
    let mut s = match stream {
        Some(s) => s,
        None => {
            return Err(match last {
                Some(e) if e.kind() == std::io::ErrorKind::TimedOut => {
                    LookupError::Timeout { server }
                }
                Some(e) => io(e),
                None => io(std::io::Error::other("no addresses")),
            })
        }
    };
    s.set_read_timeout(Some(timeout)).map_err(io)?;
    s.set_write_timeout(Some(timeout)).map_err(io)?;
    s.write_all(format!("{query}\r\n").as_bytes()).map_err(io)?;

    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match s.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                out.extend_from_slice(&buf[..n]);
                if out.len() >= MAX_REPLY {
                    break;
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                if out.is_empty() {
                    return Err(LookupError::Timeout { server });
                }
                break; // some servers keep the connection open
            }
            Err(e) => return Err(io(e)),
        }
    }
    Ok(String::from_utf8_lossy(&out).replace("\r\n", "\n"))
}

/// Find the next server to ask. Understands IANA (`refer:` / `whois:`),
/// gTLD registries (`Registrar WHOIS Server:`) and ARIN (`ReferralServer:`).
pub fn referral(text: &str) -> Option<(String, u16)> {
    const KEYS: [&str; 4] = [
        "refer:",
        "whois:",
        "registrar whois server:",
        "referralserver:",
    ];
    for line in text.lines() {
        let l = line.trim();
        let lower = l.to_ascii_lowercase();
        for key in KEYS {
            if let Some(rest) = lower.strip_prefix(key) {
                let value = l[l.len() - rest.len()..].trim();
                if let Some(target) = parse_server(value) {
                    return Some(target);
                }
            }
        }
    }
    None
}

/// `whois.ripe.net`, `whois://whois.ripe.net:43`, `127.0.0.1:4343` → (host, port).
/// `rwhois://` and URLs with paths are not WHOIS/43 and are ignored.
fn parse_server(value: &str) -> Option<(String, u16)> {
    let v = value.trim().trim_end_matches('/');
    if v.is_empty() || v.starts_with("rwhois://") || v.starts_with("http") {
        return None;
    }
    let v = v.strip_prefix("whois://").unwrap_or(v);
    if v.contains('/') || v.contains(' ') {
        return None;
    }
    let (host, port) = match v.rsplit_once(':') {
        Some((h, p)) => (h, p.parse().ok()?),
        None => (v, 43),
    };
    (!host.is_empty()).then(|| (host.to_ascii_lowercase(), port))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iana_refer() {
        let t =
            "% IANA WHOIS server\n\ndomain:       COM\n\nwhois:        whois.verisign-grs.com\n";
        assert_eq!(referral(t), Some(("whois.verisign-grs.com".into(), 43)));
        let t = "inetnum:      1.0.0.0 - 1.255.255.255\nrefer:        whois.apnic.net\n";
        assert_eq!(referral(t), Some(("whois.apnic.net".into(), 43)));
    }

    #[test]
    fn registrar_and_arin_referrals() {
        let t = "   Domain Name: EXAMPLE.COM\n   Registrar WHOIS Server: whois.iana.org\n";
        assert_eq!(referral(t), Some(("whois.iana.org".into(), 43)));
        let t = "NetRange: 8.0.0.0\nReferralServer:  whois://whois.ripe.net:43\n";
        assert_eq!(referral(t), Some(("whois.ripe.net".into(), 43)));
        let t = "ReferralServer:  rwhois://rwhois.example.net:4321\n";
        assert_eq!(referral(t), None);
    }

    #[test]
    fn no_referral() {
        assert_eq!(referral("domain: EXAMPLE.COM\nstatus: ok\n"), None);
        assert_eq!(referral("refer:\n"), None);
    }

    #[test]
    fn root_query_uses_tld_for_domains() {
        assert_eq!(root_query("example.com"), "com");
        assert_eq!(root_query("www.example.co.uk."), "uk");
        assert_eq!(root_query("1.1.1.1"), "1.1.1.1");
        assert_eq!(root_query("1.1.1.0/24"), "1.1.1.0/24");
        assert_eq!(root_query("2606:4700::1111"), "2606:4700::1111");
        assert_eq!(root_query("AS13335"), "AS13335");
        assert_eq!(root_query("com"), "com");
    }

    #[test]
    fn rejects_injection() {
        assert!(whois_from("127.0.0.1", 9, "a\r\nb", Duration::from_millis(10)).is_err());
    }
}
