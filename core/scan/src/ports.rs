//! Port lists: the common set with service names, and user-written lists.

use std::fmt;

/// Most ports one scan may cover (a deliberate limit: scans stay short and
/// gentle on the target).
pub const MAX_PORTS: usize = 4096;

/// Well-known TCP services worth checking first, with a short name each
/// (from the IANA registry and common practice, including network gear:
/// MikroTik Winbox and API, Cisco Smart Install, NETCONF, BGP).
pub const COMMON: &[(u16, &str)] = &[
    (21, "FTP"),
    (22, "SSH"),
    (23, "Telnet"),
    (25, "SMTP"),
    (53, "DNS"),
    (80, "HTTP"),
    (81, "HTTP"),
    (88, "Kerberos"),
    (110, "POP3"),
    (111, "RPC portmapper"),
    (113, "Ident"),
    (119, "NNTP"),
    (135, "Microsoft RPC"),
    (139, "NetBIOS"),
    (143, "IMAP"),
    (179, "BGP"),
    (389, "LDAP"),
    (427, "SLP"),
    (443, "HTTPS"),
    (445, "SMB file sharing"),
    (465, "SMTP over TLS"),
    (513, "rlogin"),
    (514, "rsh"),
    (515, "LPD printing"),
    (548, "AFP file sharing"),
    (554, "RTSP"),
    (587, "SMTP submission"),
    (631, "IPP printing"),
    (636, "LDAP over TLS"),
    (646, "LDP"),
    (830, "NETCONF"),
    (853, "DNS over TLS"),
    (873, "rsync"),
    (902, "VMware ESXi"),
    (990, "FTP over TLS"),
    (993, "IMAP over TLS"),
    (995, "POP3 over TLS"),
    (1080, "SOCKS proxy"),
    (1194, "OpenVPN"),
    (1433, "Microsoft SQL Server"),
    (1521, "Oracle Database"),
    (1723, "PPTP VPN"),
    (1883, "MQTT"),
    (2000, "Cisco SCCP / MikroTik bandwidth test"),
    (2049, "NFS"),
    (2082, "cPanel"),
    (2083, "cPanel over TLS"),
    (2222, "SSH (alternate)"),
    (2375, "Docker API"),
    (2376, "Docker API over TLS"),
    (2379, "etcd"),
    (3000, "Web app (Grafana, dev servers)"),
    (3128, "HTTP proxy"),
    (3306, "MySQL / MariaDB"),
    (3389, "Remote Desktop"),
    (3478, "STUN / TURN"),
    (4443, "HTTPS (alternate)"),
    (4786, "Cisco Smart Install"),
    (5000, "Web app / UPnP / Synology"),
    (5001, "Synology over TLS"),
    (5060, "SIP"),
    (5061, "SIP over TLS"),
    (5222, "XMPP"),
    (5432, "PostgreSQL"),
    (5555, "Android Debug Bridge"),
    (5672, "AMQP"),
    (5900, "VNC"),
    (5938, "TeamViewer"),
    (5985, "WinRM"),
    (5986, "WinRM over TLS"),
    (6379, "Redis"),
    (6443, "Kubernetes API"),
    (7000, "AirPlay"),
    (7547, "TR-069 (ISP management)"),
    (8000, "HTTP (alternate)"),
    (8008, "HTTP / Google Cast"),
    (8009, "Google Cast / AJP"),
    (8080, "HTTP (alternate)"),
    (8081, "HTTP (alternate)"),
    (8088, "HTTP (alternate)"),
    (8123, "Home Assistant"),
    (8291, "MikroTik Winbox"),
    (8443, "HTTPS (alternate)"),
    (8728, "MikroTik API"),
    (8729, "MikroTik API over TLS"),
    (8883, "MQTT over TLS"),
    (8888, "HTTP (alternate)"),
    (9000, "Web app (Portainer and others)"),
    (9090, "Prometheus / Cockpit"),
    (9100, "Printer (raw)"),
    (9200, "Elasticsearch"),
    (9443, "HTTPS (alternate)"),
    (10000, "Webmin"),
    (11211, "Memcached"),
    (15672, "RabbitMQ management"),
    (25565, "Minecraft"),
    (27017, "MongoDB"),
    (32400, "Plex"),
    (49152, "UPnP"),
    (62078, "iPhone / iPad sync"),
];

/// The common set's ports, ascending.
pub fn common_ports() -> Vec<u16> {
    COMMON.iter().map(|&(p, _)| p).collect()
}

/// Short name of the service usually on `port`.
pub fn service_name(port: u16) -> Option<&'static str> {
    COMMON
        .binary_search_by_key(&port, |&(p, _)| p)
        .ok()
        .map(|i| COMMON[i].1)
}

/// Why a port list was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortSpecError {
    Empty,
    /// Not a number, a range "a-b" or within 1–65535.
    Invalid(String),
    TooMany(usize),
}

impl fmt::Display for PortSpecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PortSpecError::Empty => write!(f, "no ports given"),
            PortSpecError::Invalid(t) => {
                write!(f, "\"{t}\" is not a port (1–65535) or range (8000-8100)")
            }
            PortSpecError::TooMany(n) => {
                write!(f, "{n} ports; one scan covers at most {MAX_PORTS}")
            }
        }
    }
}

impl std::error::Error for PortSpecError {}

/// Parse "22, 80, 443, 8000-8100" (commas or spaces) into sorted, distinct
/// ports, at most [`MAX_PORTS`].
pub fn parse_ports(spec: &str) -> Result<Vec<u16>, PortSpecError> {
    let mut ports: Vec<u16> = Vec::new();
    for token in spec
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|t| !t.is_empty())
    {
        let bad = || PortSpecError::Invalid(token.to_owned());
        let port = |s: &str| s.trim().parse::<u16>().ok().filter(|&p| p > 0);
        let (lo, hi) = match token.split_once('-') {
            Some((a, b)) => (port(a).ok_or_else(bad)?, port(b).ok_or_else(bad)?),
            None => {
                let p = port(token).ok_or_else(bad)?;
                (p, p)
            }
        };
        if lo > hi {
            return Err(bad());
        }
        let count = usize::from(hi - lo) + 1;
        if ports.len() + count > MAX_PORTS * 2 {
            // Duplicates aside, this is too many already.
            return Err(PortSpecError::TooMany(ports.len() + count));
        }
        ports.extend(lo..=hi);
    }
    ports.sort_unstable();
    ports.dedup();
    match ports.len() {
        0 => Err(PortSpecError::Empty),
        n if n > MAX_PORTS => Err(PortSpecError::TooMany(n)),
        _ => Ok(ports),
    }
}

/// What a device probably is, from its open ports (shown as a hint only).
pub fn device_hint(open: &[u16]) -> Option<&'static str> {
    let has = |p: u16| open.contains(&p);
    Some(if has(62078) {
        "iPhone or iPad"
    } else if has(8291) || has(8728) || has(8729) {
        "MikroTik router"
    } else if has(8123) {
        "Home Assistant"
    } else if has(9100) || has(631) || has(515) {
        "Printer"
    } else if has(554) {
        "Camera or media device"
    } else if has(7000) {
        "AirPlay receiver"
    } else if has(8008) || has(8009) {
        "Google Cast device"
    } else if has(3389) {
        "Windows computer"
    } else if has(445) || has(139) || has(548) {
        "Computer or NAS (file sharing)"
    } else if has(53) && (has(80) || has(443)) {
        "Router"
    } else {
        return None;
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_list_is_sorted_and_distinct() {
        assert!(COMMON.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(COMMON.len() >= 90 && COMMON.len() <= 120);
        assert_eq!(service_name(22), Some("SSH"));
        assert_eq!(service_name(8291), Some("MikroTik Winbox"));
        assert_eq!(service_name(4), None);
    }

    #[test]
    fn parses_lists_and_ranges() {
        assert_eq!(
            parse_ports("443, 22 80,8000-8002 22").unwrap(),
            vec![22, 80, 443, 8000, 8001, 8002]
        );
        assert_eq!(parse_ports("1-1024").unwrap().len(), 1024);
        assert_eq!(parse_ports("  "), Err(PortSpecError::Empty));
        assert_eq!(parse_ports("0"), Err(PortSpecError::Invalid("0".into())));
        assert_eq!(
            parse_ports("80-22"),
            Err(PortSpecError::Invalid("80-22".into()))
        );
        assert_eq!(
            parse_ports("ssh"),
            Err(PortSpecError::Invalid("ssh".into()))
        );
        assert_eq!(parse_ports("1-5000"), Err(PortSpecError::TooMany(5000)));
        assert_eq!(
            parse_ports("1-65535").map(|_| ()).unwrap_err().to_string(),
            "65535 ports; one scan covers at most 4096"
        );
    }

    #[test]
    fn hints_need_a_clear_signature() {
        assert_eq!(device_hint(&[62078]), Some("iPhone or iPad"));
        assert_eq!(device_hint(&[22, 53, 80]), Some("Router"));
        assert_eq!(device_hint(&[80, 9100]), Some("Printer"));
        assert_eq!(device_hint(&[22, 80, 443]), None);
    }
}
