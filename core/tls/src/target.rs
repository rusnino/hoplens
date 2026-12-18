//! What to check, as a person types it — `hoplens tls`, the app's TLS check
//! and its port scan read it the same way: `host`, `host:port`,
//! `[v6]:port`, a bare IPv6 address, or a URL whose scheme says how to
//! connect (`https://`, `smtp://`, `ldaps://`, `postgres://`…).

use std::time::Duration;

use crate::{is_https_port, IpVersion, Options, StartTls};

/// Where, and, from a URL, how.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub host: String,
    pub port: u16,
    /// `None`: by the port (STARTTLS on mail, LDAP… ports; HTTP on HTTPS
    /// ports).
    pub mode: Option<Mode>,
}

/// How a URL's scheme connects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    /// `https://`: TLS, then a GET of this path.
    Web(String),
    /// `smtps://`, `imaps://`, `ldaps://`…: TLS from the first byte.
    Direct,
    /// `smtp://`, `imap://`, `ldap://`…: STARTTLS first.
    StartTls(StartTls),
}

/// The URL schemes besides https: their port, and STARTTLS or TLS from the
/// first byte.
pub const SCHEMES: &[(&str, u16, Option<StartTls>)] = &[
    ("smtp", 25, Some(StartTls::Smtp)),
    ("smtps", 465, None),
    ("imap", 143, Some(StartTls::Imap)),
    ("imaps", 993, None),
    ("pop3", 110, Some(StartTls::Pop3)),
    ("pop3s", 995, None),
    ("ldap", 389, Some(StartTls::Ldap)),
    ("ldaps", 636, None),
    ("ftp", 21, Some(StartTls::Ftp)),
    ("ftps", 990, None),
    ("postgres", 5432, Some(StartTls::Postgres)),
    ("postgresql", 5432, Some(StartTls::Postgres)),
    ("mysql", 3306, Some(StartTls::Mysql)),
];

impl Target {
    /// `host[:port]` (port 443 unless given) or a URL. `http://` is refused:
    /// there is no TLS there. Credentials in a URL (`ldap://user:pw@dc1`)
    /// are dropped, never kept.
    pub fn parse(s: &str) -> Result<Target, String> {
        let s = s.trim();
        if s.is_empty() {
            return Err("Enter a host name or an address".into());
        }
        let Some((scheme, rest)) = s.split_once("://") else {
            let (host, port) = host_port(s, 443)?;
            return Ok(Target {
                host,
                port,
                mode: None,
            });
        };
        let scheme = scheme.to_ascii_lowercase();
        let (authority, path) = match rest.find(['/', '?', '#']) {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, ""),
        };
        let authority = authority.rsplit_once('@').map_or(authority, |(_, a)| a);
        let (default, mode) = match scheme.as_str() {
            "http" => {
                return Err(format!(
                    "{s}: plain HTTP has no TLS; use https:// or a host name"
                ))
            }
            "https" => {
                let path = if path.is_empty() || path.starts_with('#') {
                    "/".to_owned()
                } else if path.starts_with('?') {
                    format!("/{path}")
                } else {
                    path.split('#').next().unwrap_or("/").to_owned()
                };
                (443, Mode::Web(path))
            }
            _ => match SCHEMES.iter().find(|(name, ..)| *name == scheme) {
                Some((_, port, Some(p))) => (*port, Mode::StartTls(*p)),
                Some((_, port, None)) => (*port, Mode::Direct),
                None => {
                    return Err(format!(
                        "{scheme}://: not a scheme hoplens checks (https, {})",
                        SCHEMES
                            .iter()
                            .map(|(n, ..)| *n)
                            .collect::<Vec<_>>()
                            .join(", ")
                    ))
                }
            },
        };
        let (host, port) = host_port(authority, default)?;
        Ok(Target {
            host,
            port,
            mode: Some(mode),
        })
    }

    /// The check the target asks for: a URL's scheme decides; otherwise
    /// STARTTLS by the port and an HTTP request on HTTPS ports.
    pub fn options(&self, timeout: Duration, ip: IpVersion) -> Options {
        let (starttls, http) = match &self.mode {
            Some(Mode::Web(path)) => (None, Some(path.clone())),
            Some(Mode::Direct) => (None, None),
            Some(Mode::StartTls(p)) => (Some(*p), None),
            None => match StartTls::for_port(self.port) {
                Some(p) => (Some(p), None),
                None => (None, is_https_port(self.port).then(|| "/".to_owned())),
            },
        };
        Options {
            timeout,
            sni: None,
            http,
            ip,
            starttls,
        }
    }
}

/// `host`, `host:port`, `[v6]:port`, `[v6]` or a bare IPv6 address; the
/// port is `default` unless given.
fn host_port(s: &str, default: u16) -> Result<(String, u16), String> {
    let (host, port) = if let Some(rest) = s.strip_prefix('[') {
        let (h, after) = rest
            .split_once(']')
            .ok_or_else(|| format!("\"{s}\": missing ']'"))?;
        (h, after.strip_prefix(':'))
    } else if s.matches(':').count() == 1 {
        let (h, p) = s.split_once(':').expect("one colon");
        (h, Some(p))
    } else {
        (s, None)
    };
    if host.is_empty() {
        return Err(format!("\"{s}\": no host"));
    }
    let port = match port {
        Some(p) => p
            .parse::<u16>()
            .ok()
            .filter(|&p| p > 0)
            .ok_or_else(|| format!("\"{p}\" is not a port"))?,
        None => default,
    };
    Ok((host.to_owned(), port))
}
