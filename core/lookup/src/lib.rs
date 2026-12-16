//! DNS, ASN and WHOIS lookups for HopLens.
//!
//! Everything is blocking and runtime-free so it can run on a plain worker
//! thread inside an iOS/Android app:
//! - [`dns`]: a small stub resolver (UDP, TCP fallback on truncation) that
//!   talks to an explicit server. Mobile platforms have no `/etc/resolv.conf`
//!   and the system resolver only answers A/AAAA, so we pick the server.
//! - [`asn`]: origin AS, prefix and AS name via Team Cymru's DNS interface.
//! - [`whois`]: WHOIS over TCP/43 starting at IANA and following referrals.
//! - [`myip`]: the public IPv4/IPv6 address, asked over DNS.
//! - [`system_name`]: a name from the system resolver (private addresses).
//! - [`hosts`]: the hosts file, parsed and classified (desktop tools).

use std::fmt;
use std::io;

// Linked for its std `critical-section` implementation (see Cargo.toml).
use critical_section as _;

pub mod asn;
pub mod dns;
pub mod hosts;
pub mod myip;
mod system;
pub mod whois;

pub use asn::{asn_for_ip, is_public, AsnInfo};
pub use dns::{ptr, query, reverse_name, DnsAnswer, DnsConfig, Record, RecordType};
pub use myip::{public_ip, Family};
pub use system::system_name;
pub use whois::{whois, whois_from, WhoisResponse};

#[derive(Debug)]
pub enum LookupError {
    /// The input is not a valid domain name or address.
    InvalidName(String),
    /// Network error talking to a server.
    Io { server: String, source: io::Error },
    /// No server answered in time.
    Timeout { server: String },
    /// The server's reply could not be decoded.
    Malformed { server: String, detail: String },
}

impl fmt::Display for LookupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LookupError::InvalidName(n) => write!(f, "invalid name: {n}"),
            LookupError::Io { server, source } => write!(f, "{server}: {source}"),
            LookupError::Timeout { server } => write!(f, "{server}: no answer (timeout)"),
            LookupError::Malformed { server, detail } => {
                write!(f, "{server}: malformed reply ({detail})")
            }
        }
    }
}

impl std::error::Error for LookupError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            LookupError::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

pub type Result<T> = std::result::Result<T, LookupError>;
