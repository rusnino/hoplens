//! Which protocol versions and cipher suites a server accepts.
//!
//! rustls speaks TLS 1.2 and 1.3 with a few strong suites only, so asking
//! a server what else it would take needs ClientHellos built by hand: for
//! each version, a hello offering every suite IANA lists for it (rustls'
//! copy of the registry, without PSK, SRP and Kerberos, which need a
//! secret set up beforehand), then again without the suite the server
//! chose, until it refuses. Only the ServerHello is read: the connection is
//! dropped before a key is agreed, so nothing is decrypted, and plain TCP
//! is enough, as on a phone. The versions are asked at once, one
//! connection each at a time. A server that picks the same suite from the
//! list turned round keeps an order of its own.

use std::io::{self, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::OnceLock;
use std::thread;

use ring::rand::{SecureRandom, SystemRandom};
use rustls::CipherSuite;

use crate::{starttls, IpVersion, Options, Sct};

/// A protocol version a ClientHello can ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Protocol {
    Ssl3,
    Tls10,
    Tls11,
    Tls12,
    Tls13,
}

impl Protocol {
    /// Newest first, as they are shown.
    pub const ALL: [Protocol; 5] = [
        Protocol::Tls13,
        Protocol::Tls12,
        Protocol::Tls11,
        Protocol::Tls10,
        Protocol::Ssl3,
    ];

    /// "TLS 1.2".
    pub fn name(self) -> &'static str {
        match self {
            Protocol::Ssl3 => "SSL 3.0",
            Protocol::Tls10 => "TLS 1.0",
            Protocol::Tls11 => "TLS 1.1",
            Protocol::Tls12 => "TLS 1.2",
            Protocol::Tls13 => "TLS 1.3",
        }
    }

    /// "tls1.2": the JSON's id.
    pub fn id(self) -> &'static str {
        match self {
            Protocol::Ssl3 => "ssl3",
            Protocol::Tls10 => "tls1.0",
            Protocol::Tls11 => "tls1.1",
            Protocol::Tls12 => "tls1.2",
            Protocol::Tls13 => "tls1.3",
        }
    }

    /// Broken (SSL 3.0: POODLE) or deprecated (TLS 1.0 and 1.1, RFC 8996).
    pub fn outdated(self) -> bool {
        self <= Protocol::Tls11
    }

    fn wire(self) -> u16 {
        match self {
            Protocol::Ssl3 => 0x0300,
            Protocol::Tls10 => 0x0301,
            Protocol::Tls11 => 0x0302,
            Protocol::Tls12 => 0x0303,
            Protocol::Tls13 => 0x0304,
        }
    }

    fn from_wire(v: u16) -> Option<Protocol> {
        Protocol::ALL.into_iter().find(|p| p.wire() == v)
    }
}

/// How a cipher suite stands today.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Strength {
    /// Forward secrecy and authenticated encryption (GCM, ChaCha20-Poly1305,
    /// CCM): what TLS 1.3 has and TLS 1.2 should prefer.
    Strong,
    /// Forward secrecy, with CBC and a separate MAC (or CCM's short 8-byte
    /// tag): still safe in practice, the reason TLS 1.3 dropped them.
    Legacy,
    /// The RSA key exchange or static Diffie-Hellman: a stolen server key
    /// decrypts recorded traffic.
    NoForwardSecrecy,
    /// Broken or nearly: no encryption, no authentication, export grade,
    /// RC4, DES, 3DES and other 64-bit blocks, MD5.
    Weak,
}

impl Strength {
    /// "strong", "legacy", "no_forward_secrecy", "weak".
    pub fn id(self) -> &'static str {
        match self {
            Strength::Strong => "strong",
            Strength::Legacy => "legacy",
            Strength::NoForwardSecrecy => "no_forward_secrecy",
            Strength::Weak => "weak",
        }
    }
}

/// One cipher suite a server accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suite {
    pub id: u16,
    /// IANA's name, as rustls spells it: "TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256",
    /// "TLS13_AES_256_GCM_SHA384".
    pub name: &'static str,
    pub strength: Strength,
}

impl Suite {
    fn new(id: u16) -> Option<Suite> {
        let name = CipherSuite::from(id).as_str()?;
        Some(Suite {
            id,
            name,
            strength: strength(name),
        })
    }

    /// Why it is not strong, in a few words: "3DES, 64-bit blocks", "CBC",
    /// "RSA key exchange: no forward secrecy".
    pub fn note(&self) -> Option<&'static str> {
        match self.strength {
            Strength::Strong => None,
            Strength::Legacy if self.name.ends_with("CCM_8") || self.name.contains("CCM_8_") => {
                Some("CCM_8: a short tag")
            }
            Strength::Legacy => Some("CBC"),
            Strength::NoForwardSecrecy if self.name.starts_with("TLS_RSA_") => {
                Some("RSA key exchange: no forward secrecy")
            }
            Strength::NoForwardSecrecy => Some("static Diffie-Hellman: no forward secrecy"),
            Strength::Weak => weak_reason(self.name),
        }
    }
}

/// What the server said to one version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionAnswer {
    pub protocol: Protocol,
    /// In the order the server chose them: its own order of preference when
    /// [`VersionAnswer::server_order`], else hoplens' (strongest first).
    pub suites: Vec<Suite>,
    /// The server keeps an order of its own (`true`) or takes the
    /// client's; `None` with fewer than two suites.
    pub server_order: Option<bool>,
    /// Why not ("refused: protocol_version", "answers with TLS 1.2",
    /// "closed", "no answer in 5 s"), or why the list may be incomplete
    /// ("stopped: connection refused").
    pub note: Option<String>,
}

impl VersionAnswer {
    pub fn accepted(&self) -> bool {
        !self.suites.is_empty()
    }
}

/// How the versions and suites a server accepts stand, as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grade {
    /// TLS 1.3, and TLS 1.2 at most besides, with forward secrecy only.
    Good,
    /// Something to update: TLS 1.0 or 1.1, suites without forward secrecy,
    /// or no TLS 1.3.
    Dated,
    /// SSL 3.0 or a weak suite.
    Weak,
    /// No version was accepted.
    Nothing,
}

impl Grade {
    /// "ok", "dated", "weak", "none".
    pub fn id(self) -> &'static str {
        match self {
            Grade::Good => "ok",
            Grade::Dated => "dated",
            Grade::Weak => "weak",
            Grade::Nothing => "none",
        }
    }
}

/// A key exchange group of TLS 1.3 (RFC 8446's supported_groups).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Group {
    pub id: u16,
    /// IANA's name: "x25519", "X25519MLKEM768".
    pub name: &'static str,
    /// Holds against a quantum computer (ML-KEM, alone or with a classic
    /// curve): traffic recorded today stays private later.
    pub post_quantum: bool,
}

/// The groups asked, newest kinds first: hybrid post-quantum, ML-KEM
/// alone, the curves, finite-field Diffie-Hellman, and Kyber's draft that
/// Chrome sent in 2024.
pub const GROUPS: [Group; 21] = [
    Group::pq(0x11ec, "X25519MLKEM768"),
    Group::pq(0x11eb, "SecP256r1MLKEM768"),
    Group::pq(0x11ed, "SecP384r1MLKEM1024"),
    Group::pq(0x0200, "MLKEM512"),
    Group::pq(0x0201, "MLKEM768"),
    Group::pq(0x0202, "MLKEM1024"),
    Group::pq(0x6399, "X25519Kyber768Draft00"),
    Group::classic(0x001d, "x25519"),
    Group::classic(0x0017, "secp256r1"),
    Group::classic(0x0018, "secp384r1"),
    Group::classic(0x0019, "secp521r1"),
    Group::classic(0x001e, "x448"),
    Group::classic(0x001f, "brainpoolP256r1tls13"),
    Group::classic(0x0020, "brainpoolP384r1tls13"),
    Group::classic(0x0021, "brainpoolP512r1tls13"),
    Group::classic(0x0029, "curveSM2"),
    Group::classic(0x0100, "ffdhe2048"),
    Group::classic(0x0101, "ffdhe3072"),
    Group::classic(0x0102, "ffdhe4096"),
    Group::classic(0x0103, "ffdhe6144"),
    Group::classic(0x0104, "ffdhe8192"),
];

impl Group {
    const fn pq(id: u16, name: &'static str) -> Group {
        Group {
            id,
            name,
            post_quantum: true,
        }
    }

    const fn classic(id: u16, name: &'static str) -> Group {
        Group {
            id,
            name,
            post_quantum: false,
        }
    }
}

/// The TLS 1.3 key exchange groups a server accepts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Groups {
    /// Those it accepts, in [`GROUPS`]' order.
    pub accepted: Vec<Group>,
    /// The one it takes when offered all of them: its own first choice,
    /// or the client's if it follows it.
    pub preferred: Option<Group>,
    /// Why they were not asked, or why the list may be incomplete ("TLS
    /// 1.3 is not accepted", "stopped: connection refused").
    pub note: Option<String>,
}

impl Groups {
    /// Whether one of them is post-quantum.
    pub fn post_quantum(&self) -> bool {
        self.accepted.iter().any(|g| g.post_quantum)
    }

    /// The groups in a sentence, lowercase first: "X25519MLKEM768
    /// (post-quantum, preferred), x25519 and secp256r1".
    pub fn summary(&self) -> String {
        if self.accepted.is_empty() {
            return self
                .note
                .clone()
                .unwrap_or_else(|| "no group asked was accepted".into());
        }
        let names: Vec<String> = self
            .accepted
            .iter()
            .map(|g| {
                let mut tags = Vec::new();
                if g.post_quantum {
                    tags.push("post-quantum");
                }
                if self.preferred == Some(*g) && self.accepted.len() > 1 {
                    tags.push("preferred");
                }
                if tags.is_empty() {
                    g.name.to_owned()
                } else {
                    format!("{} ({})", g.name, tags.join(", "))
                }
            })
            .collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut out = and_list(&names);
        if !self.post_quantum() {
            out.push_str(": none post-quantum");
        }
        out
    }
}

/// The versions and cipher suites one server accepts.
#[derive(Debug, Clone)]
pub struct Accepts {
    pub addr: SocketAddr,
    /// The name sent (SNI).
    pub sni: String,
    /// Newest first, all of [`Protocol::ALL`].
    pub versions: Vec<VersionAnswer>,
    /// TLS 1.3's key exchange groups.
    pub groups: Groups,
    /// ClientHellos sent: one connection each.
    pub hellos: u32,
}

impl Accepts {
    pub fn accepted(&self) -> impl Iterator<Item = &VersionAnswer> {
        self.versions.iter().filter(|v| v.accepted())
    }

    fn suites(&self) -> impl Iterator<Item = &Suite> {
        self.accepted().flat_map(|v| v.suites.iter())
    }

    pub fn grade(&self) -> Grade {
        let has = |p: Protocol| self.accepted().any(|v| v.protocol == p);
        if self.accepted().next().is_none() {
            Grade::Nothing
        } else if has(Protocol::Ssl3) || self.suites().any(|s| s.strength == Strength::Weak) {
            Grade::Weak
        } else if has(Protocol::Tls10)
            || has(Protocol::Tls11)
            || !has(Protocol::Tls13)
            || self
                .suites()
                .any(|s| s.strength == Strength::NoForwardSecrecy)
        {
            Grade::Dated
        } else {
            Grade::Good
        }
    }

    /// The versions and what to look at in a sentence, lowercase first:
    /// "accepts TLS 1.2 and TLS 1.3, with 9 cipher suites, all with forward
    /// secrecy".
    pub fn summary(&self) -> String {
        let mut versions: Vec<Protocol> = self.accepted().map(|v| v.protocol).collect();
        if versions.is_empty() {
            let why = self
                .versions
                .iter()
                .find(|v| v.protocol == Protocol::Tls12)
                .and_then(|v| v.note.clone())
                .unwrap_or_else(|| "refused".into());
            return format!("accepts none of SSL 3.0 to TLS 1.3 ({why})");
        }
        versions.sort();
        let names: Vec<&str> = versions.iter().map(|p| p.name()).collect();
        let mut out = format!("accepts {}", and_list(&names));
        let mut issues = Vec::new();
        if versions.contains(&Protocol::Ssl3) {
            issues.push("SSL 3.0 is broken (POODLE)".to_owned());
        }
        let deprecated: Vec<&str> = versions
            .iter()
            .filter(|p| matches!(p, Protocol::Tls10 | Protocol::Tls11))
            .map(|p| p.name())
            .collect();
        if !deprecated.is_empty() {
            issues.push(format!(
                "{} {} deprecated (RFC 8996)",
                and_list(&deprecated),
                if deprecated.len() == 1 { "is" } else { "are" }
            ));
        }
        let mut weak: Vec<&str> = self
            .suites()
            .filter_map(|s| match s.strength {
                Strength::Weak => weak_family(s.name),
                _ => None,
            })
            .collect();
        weak.sort();
        weak.dedup();
        if !weak.is_empty() {
            issues.push(format!("weak ciphers: {}", weak.join(", ")));
        }
        let no_fs = self
            .suites()
            .filter(|s| s.strength == Strength::NoForwardSecrecy)
            .map(|s| s.id)
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        if no_fs > 0 {
            issues.push(format!(
                "{no_fs} cipher suite{} without forward secrecy",
                if no_fs == 1 { "" } else { "s" }
            ));
        }
        if !versions.contains(&Protocol::Tls13) {
            issues.push("no TLS 1.3".to_owned());
        }
        if issues.is_empty() {
            let n = self
                .suites()
                .map(|s| s.id)
                .collect::<std::collections::BTreeSet<_>>()
                .len();
            out.push_str(&format!(
                ", with {n} cipher suite{}, all with forward secrecy",
                if n == 1 { "" } else { "s" }
            ));
        } else {
            out.push_str("; ");
            out.push_str(&issues.join("; "));
        }
        out
    }
}

/// "A", "A and B", "A, B and C".
fn and_list(items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Resolves `host` with the system resolver and asks the first address of
/// the IP version wanted ([`accepts_addr`]).
pub fn accepts(host: &str, port: u16, opts: &Options) -> io::Result<Accepts> {
    let bare = host.trim().trim_start_matches('[').trim_end_matches(']');
    let addr = match bare.parse::<IpAddr>() {
        Ok(ip) => SocketAddr::new(ip, port),
        Err(_) => (bare, port)
            .to_socket_addrs()?
            .find(|a| match opts.ip {
                IpVersion::Any => true,
                IpVersion::V4 => a.is_ipv4(),
                IpVersion::V6 => a.is_ipv6(),
            })
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("{bare} has no address of that IP version"),
                )
            })?,
    };
    accepts_addr(addr, bare, opts)
}

/// Asks the server at `addr` each version of [`Protocol::ALL`] with every
/// suite it may choose, `opts.sni` (else `host`) as the name and
/// `opts.starttls` first on each connection. Fails when TCP does not
/// connect or STARTTLS is refused; a version the server refuses is a
/// [`VersionAnswer`] without suites.
pub fn accepts_addr(addr: SocketAddr, host: &str, opts: &Options) -> io::Result<Accepts> {
    let sni = opts.sni.clone().unwrap_or_else(|| host.to_owned());
    let asker = &Asker {
        addr,
        sni: &sni,
        opts,
    };
    let (answers, (groups, group_hellos)) = thread::scope(|s| {
        let asked: Vec<_> = Protocol::ALL
            .into_iter()
            .map(|p| (p, s.spawn(move || asker.ask(p))))
            .collect();
        let groups = s.spawn(move || asker.ask_groups());
        let answers: Vec<(Protocol, io::Result<VersionAnswer>, u32)> = asked
            .into_iter()
            .map(|(p, h)| match h.join() {
                Ok((answer, hellos)) => (p, answer, hellos),
                Err(_) => (p, Err(io::Error::other("the check stopped")), 0),
            })
            .collect();
        let groups = groups.join().unwrap_or_else(|_| {
            let stopped = Groups {
                accepted: Vec::new(),
                preferred: None,
                note: Some("the check stopped".into()),
            };
            (stopped, 0)
        });
        (answers, groups)
    });
    let hellos = answers.iter().map(|(_, _, n)| n).sum::<u32>() + group_hellos;
    // Every version failed to connect: say why, as the TLS check does.
    if answers.iter().all(|(_, a, _)| a.is_err()) {
        let (_, first, _) = answers
            .into_iter()
            .next()
            .expect("five versions were asked");
        return Err(first.expect_err("all failed"));
    }
    let versions = answers
        .into_iter()
        .map(|(protocol, answer, _)| {
            answer.unwrap_or_else(|e| VersionAnswer {
                protocol,
                suites: Vec::new(),
                server_order: None,
                note: Some(format!("no connection: {e}")),
            })
        })
        .collect();
    Ok(Accepts {
        addr,
        sni,
        versions,
        groups,
        hellos,
    })
}

/// The suites offered for TLS 1.3.
const TLS13: [u16; 5] = [0x1301, 0x1302, 0x1303, 0x1304, 0x1305];

/// At most this many suites in one hello: some servers refuse longer
/// lists, so the rest goes in another.
const CHUNK: usize = 128;

/// Every suite of IANA's registry rustls names that a server can choose
/// without a secret set up beforehand, for SSL 3.0 to TLS 1.2: strongest
/// first, then in the registry's order.
fn legacy_suites() -> &'static [u16] {
    static SUITES: OnceLock<Vec<u16>> = OnceLock::new();
    SUITES.get_or_init(|| {
        const LEFT_OUT: [&str; 13] = [
            "PSK",
            "SRP",
            "KRB5",
            "FORTEZZA",
            "ECCPWD",
            "SCSV",
            "GOST",
            "ECMQV",
            "ECNRA",
            "draft",
            "NULL_WITH_NULL",
            "SHA256_SHA256",
            "SHA384_SHA384",
        ];
        let mut suites: Vec<Suite> = (0..=u16::MAX)
            .filter(|id| id >> 8 != 0x13)
            .filter_map(Suite::new)
            .filter(|s| s.name.starts_with("TLS_") && !LEFT_OUT.iter().any(|x| s.name.contains(x)))
            .collect();
        suites.sort_by_key(|s| s.strength);
        suites.into_iter().map(|s| s.id).collect()
    })
}

fn strength(name: &str) -> Strength {
    if weak_reason(name).is_some() {
        Strength::Weak
    } else if name.starts_with("TLS13_") {
        if name.contains("CCM_8") {
            Strength::Legacy
        } else {
            Strength::Strong
        }
    } else if !(name.starts_with("TLS_ECDHE_") || name.starts_with("TLS_DHE_")) {
        Strength::NoForwardSecrecy
    } else if (name.contains("_GCM_")
        || name.contains("CHACHA20_POLY1305")
        || name.contains("_CCM"))
        && !name.contains("CCM_8")
    {
        Strength::Strong
    } else {
        Strength::Legacy
    }
}

/// Why a suite is weak, if it is.
fn weak_reason(name: &str) -> Option<&'static str> {
    Some(if name.contains("_anon_") {
        "anonymous: no certificate, anyone in between can answer"
    } else if name.contains("WITH_NULL") || name.ends_with("_NULL_SHA") {
        "no encryption"
    } else if name.contains("EXPORT") {
        "export grade"
    } else if name.contains("RC4") {
        "RC4"
    } else if name.contains("3DES") {
        "3DES, 64-bit blocks"
    } else if name.contains("_DES_") || name.contains("DES40") {
        "DES"
    } else if name.contains("RC2") {
        "RC2"
    } else if name.contains("IDEA") {
        "IDEA, 64-bit blocks"
    } else if name.ends_with("_MD5") {
        "MD5"
    } else {
        return None;
    })
}

/// The family a weak suite is named by in the summary: "RC4", "3DES".
fn weak_family(name: &str) -> Option<&'static str> {
    Some(match weak_reason(name)? {
        r if r.starts_with("anonymous") => "anonymous",
        r if r.starts_with("3DES") => "3DES",
        r if r.starts_with("IDEA") => "IDEA",
        r => r,
    })
}

/// What a server answered one ClientHello.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Answer {
    /// A ServerHello (or TLS 1.3's HelloRetryRequest): the suite and
    /// version chosen.
    Chose { suite: u16, version: u16 },
    /// An alert: its description.
    Alert(u8),
    /// Closed or reset without an answer.
    Closed,
    /// No answer in time.
    Silent,
    /// Not a TLS answer.
    Garbled(String),
}

struct Asker<'a> {
    addr: SocketAddr,
    sni: &'a str,
    opts: &'a Options,
}

impl Asker<'_> {
    /// One version: every suite, then without the chosen ones, a chunk at a
    /// time; then the order. With the hellos sent.
    fn ask(&self, protocol: Protocol) -> (io::Result<VersionAnswer>, u32) {
        let rng = SystemRandom::new();
        let offered: &[u16] = if protocol == Protocol::Tls13 {
            &TLS13
        } else {
            legacy_suites()
        };
        let mut hellos = 0;
        let mut found: Vec<u16> = Vec::new();
        let mut refusal: Option<String> = None;
        let mut stopped: Option<String> = None;
        'chunks: for chunk in offered.chunks(CHUNK) {
            let mut left = chunk.to_vec();
            while !left.is_empty() {
                hellos += 1;
                let answer = match self.hello(protocol, &left, &rng) {
                    Ok(a) => a,
                    // The first connection says whether there is a server.
                    Err(e) if hellos == 1 => return (Err(e), hellos),
                    Err(e) => {
                        stopped = Some(format!("stopped: {e}"));
                        break 'chunks;
                    }
                };
                match answer {
                    Answer::Chose { suite, version } if version == protocol.wire() => {
                        if !left.contains(&suite) {
                            stopped = Some(format!("chose {suite:#06x}, which was not offered"));
                            break 'chunks;
                        }
                        found.push(suite);
                        left.retain(|s| *s != suite);
                    }
                    Answer::Chose { version, .. } => {
                        refusal = Some(match Protocol::from_wire(version) {
                            Some(p) => format!("answers with {}", p.name()),
                            None => format!("answers with version {version:#06x}"),
                        });
                        break 'chunks;
                    }
                    // The version itself is refused: no other suite helps.
                    Answer::Alert(70) => {
                        refusal = Some(format!("refused: {}", alert_name(70)));
                        break 'chunks;
                    }
                    Answer::Alert(d) => {
                        refusal = Some(format!("refused: {}", alert_name(d)));
                        break;
                    }
                    Answer::Closed => {
                        refusal = Some("closed".into());
                        break;
                    }
                    Answer::Silent => {
                        let s = self.opts.timeout.as_secs_f64();
                        refusal = Some(format!("no answer in {s} s"));
                        break 'chunks;
                    }
                    Answer::Garbled(why) => {
                        stopped = Some(why);
                        break 'chunks;
                    }
                }
            }
        }
        // Its own order: the same first choice from the list turned round.
        let server_order = if found.len() >= 2 {
            hellos += 1;
            let turned: Vec<u16> = found.iter().rev().copied().collect();
            match self.hello(protocol, &turned, &rng) {
                Ok(Answer::Chose { suite, version }) if version == protocol.wire() => {
                    Some(suite == found[0])
                }
                _ => None,
            }
        } else {
            None
        };
        let note = if found.is_empty() {
            refusal.or(stopped)
        } else {
            stopped
        };
        let answer = VersionAnswer {
            protocol,
            suites: found.into_iter().filter_map(Suite::new).collect(),
            server_order,
            note,
        };
        (Ok(answer), hellos)
    }

    /// One connection, STARTTLS first if asked, one ClientHello and the
    /// server's first answer. Fails when TCP does not connect or STARTTLS
    /// does not go ahead.
    fn hello(&self, protocol: Protocol, suites: &[u16], rng: &SystemRandom) -> io::Result<Answer> {
        let mut sock = self.connect()?;
        let name = self.sni.parse::<IpAddr>().is_err().then_some(self.sni);
        sock.write_all(&client_hello(protocol, suites, name, rng))?;
        Ok(read_answer(&mut sock))
    }

    /// TLS 1.3's groups: one hello for each, naming it alone and sending no
    /// key share, so the server names it in a HelloRetryRequest if it takes
    /// it (no key is agreed, nothing computed); then all at once, for the
    /// one it prefers. With the hellos sent.
    fn ask_groups(&self) -> (Groups, u32) {
        let rng = SystemRandom::new();
        let mut hellos = 0;
        let mut accepted = Vec::new();
        let mut note = None;
        for group in GROUPS {
            hellos += 1;
            match self.group_hello(&[group.id], &rng) {
                Ok(Ok(chosen)) if chosen == group.id => accepted.push(group),
                Ok(Err(Answer::Alert(70))) => {
                    note = Some("TLS 1.3 is not accepted".into());
                    break;
                }
                // Another group, or none: not this one.
                Ok(Ok(_)) | Ok(Err(Answer::Alert(_))) | Ok(Err(Answer::Closed)) => {}
                Ok(Err(Answer::Chose { version, .. })) => {
                    note = Some(match Protocol::from_wire(version) {
                        Some(p) => format!("TLS 1.3 is not accepted (answers with {})", p.name()),
                        None => "TLS 1.3 is not accepted".to_owned(),
                    });
                    break;
                }
                Ok(Err(Answer::Silent)) => {
                    let secs = self.opts.timeout.as_secs_f64();
                    note = Some(format!("stopped: no answer in {secs} s"));
                    break;
                }
                Ok(Err(Answer::Garbled(why))) => {
                    note = Some(format!("stopped: {why}"));
                    break;
                }
                Err(e) => {
                    note = Some(format!("stopped: {e}"));
                    break;
                }
            }
        }
        if accepted.is_empty() && note.is_none() {
            note = Some("TLS 1.3 is not accepted".into());
        }
        let preferred = if accepted.len() > 1 {
            hellos += 1;
            let all: Vec<u16> = GROUPS.iter().map(|g| g.id).collect();
            match self.group_hello(&all, &rng) {
                Ok(Ok(chosen)) => accepted.iter().copied().find(|g| g.id == chosen),
                _ => None,
            }
        } else {
            accepted.first().copied()
        };
        let groups = Groups {
            accepted,
            preferred,
            note,
        };
        (groups, hellos)
    }

    /// A TLS 1.3 hello offering `groups` without a key share: the group the
    /// server names (in its HelloRetryRequest), or what it answered instead.
    fn group_hello(&self, groups: &[u16], rng: &SystemRandom) -> io::Result<Result<u16, Answer>> {
        let mut sock = self.connect()?;
        let name = self.sni.parse::<IpAddr>().is_err().then_some(self.sni);
        sock.write_all(&client_hello_with(
            Protocol::Tls13,
            &TLS13,
            name,
            rng,
            false,
            Some(groups),
        ))?;
        let body = match read_server_hello(&mut sock) {
            Ok(body) => body,
            Err(answer) => return Ok(Err(answer)),
        };
        match server_hello(&body) {
            Some(Answer::Chose {
                version: 0x0304, ..
            }) => {}
            Some(other) => return Ok(Err(other)),
            None => return Ok(Err(Answer::Garbled("a ServerHello cut short".into()))),
        }
        Ok(hello_extension(&body, 0x0033)
            .and_then(|k| Some(u16::from_be_bytes([*k.first()?, *k.get(1)?])))
            .ok_or_else(|| Answer::Garbled("a HelloRetryRequest without a group".into())))
    }

    /// A connection ready for a ClientHello: STARTTLS done if asked.
    fn connect(&self) -> io::Result<TcpStream> {
        let timeout = self.opts.timeout;
        let mut sock = TcpStream::connect_timeout(&self.addr, timeout)?;
        sock.set_read_timeout(Some(timeout))?;
        sock.set_write_timeout(Some(timeout))?;
        let _ = sock.set_nodelay(true);
        if let Some(protocol) = self.opts.starttls {
            let client = starttls::client_literal(&sock);
            let peers = starttls::Peers {
                client: &client,
                server: self.sni,
                port: self.addr.port(),
            };
            if let Some(refusal) = starttls::upgrade(protocol, &mut sock, &peers).refusal {
                let why = match refusal {
                    starttls::Refusal::Refused(s) => format!("refused: {s}"),
                    starttls::Refusal::Stripped(s) => format!("stripped: {s}"),
                    starttls::Refusal::Failed(s) => s,
                };
                return Err(io::Error::other(format!("STARTTLS {why}")));
            }
        }
        Ok(sock)
    }
}

/// A ClientHello record for `protocol` offering `suites`, with `sni`.
fn client_hello(
    protocol: Protocol,
    suites: &[u16],
    sni: Option<&str>,
    rng: &SystemRandom,
) -> Vec<u8> {
    client_hello_with(protocol, suites, sni, rng, false, None)
}

/// [client_hello], asking for the Certificate Transparency timestamps if
/// `scts`, and with TLS 1.3 only for `groups` if given ([extensions]).
fn client_hello_with(
    protocol: Protocol,
    suites: &[u16],
    sni: Option<&str>,
    rng: &SystemRandom,
    scts: bool,
    groups: Option<&[u16]>,
) -> Vec<u8> {
    let random = |n: usize| {
        let mut b = vec![0u8; n];
        // A failing system RNG leaves zeros: still a valid hello.
        let _ = rng.fill(&mut b);
        b
    };
    let mut body = Vec::new();
    // TLS 1.3 says 1.2 here and its version in supported_versions.
    body.extend(protocol.wire().min(0x0303).to_be_bytes());
    body.extend(random(32));
    if protocol == Protocol::Tls13 {
        // A session ID, as browsers send for middleboxes (RFC 8446 D.4).
        body.push(32);
        body.extend(random(32));
    } else {
        body.push(0);
    }
    let mut list = suites.to_vec();
    if protocol == Protocol::Ssl3 {
        // SSL 3.0 hellos carry no extensions: the SCSV says the same as
        // renegotiation_info.
        list.push(0x00ff);
    }
    body.extend(u16_len(list.len() * 2));
    for s in list {
        body.extend(s.to_be_bytes());
    }
    body.extend([1, 0]); // null compression only
    if protocol != Protocol::Ssl3 {
        let mut ext = extensions(protocol, sni, &random(32), groups);
        if scts {
            ext.extend([0x00, 0x12, 0x00, 0x00]); // signed_certificate_timestamp
        }
        // RFC 7685: a hello of 256 to 511 bytes hangs some load balancers.
        let len = 4 + body.len() + 2 + ext.len();
        if (0x100..0x200).contains(&len) {
            let pad = (0x200 - len).saturating_sub(4).max(1);
            ext.extend([0x00, 0x15]);
            ext.extend(u16_len(pad));
            ext.extend(vec![0u8; pad]);
        }
        body.extend(u16_len(ext.len()));
        body.extend(ext);
    }
    let mut handshake = vec![1];
    handshake.extend(&(body.len() as u32).to_be_bytes()[1..]);
    handshake.extend(body);
    let record_version: u16 = if protocol == Protocol::Ssl3 {
        0x0300
    } else {
        0x0301
    };
    let mut record = vec![22];
    record.extend(record_version.to_be_bytes());
    record.extend(u16_len(handshake.len()));
    record.extend(handshake);
    record
}

/// The hello's extensions; for TLS 1.3 with `groups`, only those in
/// supported_groups and no key share, so the server names the one it takes
/// in a HelloRetryRequest.
fn extensions(
    protocol: Protocol,
    sni: Option<&str>,
    key: &[u8],
    groups_only: Option<&[u16]>,
) -> Vec<u8> {
    let mut out = Vec::new();
    let mut add = |kind: u16, data: &[u8]| {
        out.extend(kind.to_be_bytes());
        out.extend(u16_len(data.len()));
        out.extend(data);
    };
    if let Some(name) = sni.filter(|n| !n.is_empty() && n.len() < 256) {
        let mut d = u16_len(name.len() + 3).to_vec();
        d.push(0); // host_name
        d.extend(u16_len(name.len()));
        d.extend(name.as_bytes());
        add(0x0000, &d);
    }
    // x25519, the NIST curves, x448, brainpool, secp256k1 and the binary
    // curves old servers may want for ECDHE. FFDHE groups only for TLS 1.3:
    // offered in TLS 1.2, a server with DH parameters of its own must not
    // choose DHE (RFC 7919).
    let mut groups: Vec<u16> = vec![
        0x001d, 0x0017, 0x0018, 0x0019, 0x001e, 0x001a, 0x001b, 0x001c, 0x0016, 0x0015, 0x000e,
        0x000d, 0x000b, 0x000c, 0x0009, 0x000a,
    ];
    if protocol == Protocol::Tls13 {
        groups.extend([0x0100, 0x0101, 0x0102, 0x0103, 0x0104]);
    }
    if let Some(only) = groups_only {
        groups = only.to_vec();
    }
    add(0x000a, &list16(&groups));
    // ECDSA, RSA-PSS, EdDSA, RSA PKCS#1 and DSA, SHA-1 to SHA-512.
    let schemes: [u16; 21] = [
        0x0403, 0x0503, 0x0603, 0x0807, 0x0808, 0x0804, 0x0805, 0x0806, 0x0809, 0x080a, 0x080b,
        0x0401, 0x0501, 0x0601, 0x0303, 0x0301, 0x0302, 0x0402, 0x0203, 0x0201, 0x0202,
    ];
    add(0x000d, &list16(&schemes));
    if protocol == Protocol::Tls13 {
        add(0x002b, &[2, 0x03, 0x04]); // supported_versions: TLS 1.3
        add(0x002d, &[1, 1]); // psk_key_exchange_modes: psk_dhe_ke
        if groups_only.is_some() {
            // key_share: none, for a HelloRetryRequest naming the group.
            add(0x0033, &[0, 0]);
        } else {
            // key_share: x25519 with any 32 bytes; another group gets a
            // HelloRetryRequest, which names the suite too.
            let mut share = u16_len(key.len() + 4).to_vec();
            share.extend([0x00, 0x1d]);
            share.extend(u16_len(key.len()));
            share.extend(key);
            add(0x0033, &share);
        }
    } else {
        add(0x000b, &[1, 0]); // ec_point_formats: uncompressed
        add(0x0017, &[]); // extended_master_secret
        add(0xff01, &[0]); // renegotiation_info
    }
    out
}

/// A list of 16-bit values with its length in bytes before it.
fn list16(values: &[u16]) -> Vec<u8> {
    let mut d = u16_len(values.len() * 2).to_vec();
    for v in values {
        d.extend(v.to_be_bytes());
    }
    d
}

fn u16_len(n: usize) -> [u8; 2] {
    (n.min(u16::MAX as usize) as u16).to_be_bytes()
}

/// The server's first answer: its ServerHello's suite and version, or an
/// alert.
fn read_answer(sock: &mut impl Read) -> Answer {
    match read_server_hello(sock) {
        Ok(body) => {
            server_hello(&body).unwrap_or_else(|| Answer::Garbled("a ServerHello cut short".into()))
        }
        Err(answer) => answer,
    }
}

/// The ServerHello's body, or what came instead.
fn read_server_hello(sock: &mut impl Read) -> Result<Vec<u8>, Answer> {
    let mut handshake = Vec::new();
    for _ in 0..16 {
        let mut head = [0u8; 5];
        if let Err(e) = sock.read_exact(&mut head) {
            return Err(lost(&e, handshake.is_empty()));
        }
        let len = u16::from_be_bytes([head[3], head[4]]) as usize;
        if head[1] != 3 || len > 0x4800 {
            return Err(Answer::Garbled(not_tls(&head)));
        }
        let mut body = vec![0u8; len];
        if let Err(e) = sock.read_exact(&mut body) {
            return Err(lost(&e, false));
        }
        match head[0] {
            21 if len >= 2 => return Err(Answer::Alert(body[1])),
            22 => handshake.extend(body),
            _ => return Err(Answer::Garbled(not_tls(&head))),
        }
        if handshake.len() >= 4 {
            let need =
                4 + u32::from_be_bytes([0, handshake[1], handshake[2], handshake[3]]) as usize;
            if handshake[0] != 2 {
                return Err(Answer::Garbled(format!(
                    "handshake message {} first, not ServerHello",
                    handshake[0]
                )));
            }
            if handshake.len() >= need {
                handshake.truncate(need);
                return Ok(handshake.split_off(4));
            }
            if need > 0x10000 {
                return Err(Answer::Garbled("a ServerHello too long".into()));
            }
        }
    }
    Err(Answer::Garbled("no ServerHello in 16 records".into()))
}

fn lost(e: &io::Error, nothing_yet: bool) -> Answer {
    match e.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock if nothing_yet => Answer::Silent,
        io::ErrorKind::UnexpectedEof
        | io::ErrorKind::ConnectionReset
        | io::ErrorKind::ConnectionAborted
        | io::ErrorKind::BrokenPipe => Answer::Closed,
        _ => Answer::Garbled(e.to_string()),
    }
}

/// "not TLS: it said "HTTP/""…
fn not_tls(head: &[u8]) -> String {
    let text: String = head
        .iter()
        .map(|&b| {
            if (0x20..0x7f).contains(&b) {
                b as char
            } else {
                '.'
            }
        })
        .collect();
    format!("not a TLS answer: it began {text:?}")
}

/// The data of the ServerHello extension `kind`, if sent.
fn hello_extension(b: &[u8], kind: u16) -> Option<&[u8]> {
    let mut p = 2 + 32;
    p += 1 + *b.get(p)? as usize;
    p += 3; // the suite and the compression method
    let end = (p + 2 + u16::from_be_bytes([*b.get(p)?, *b.get(p + 1)?]) as usize).min(b.len());
    p += 2;
    while p + 4 <= end {
        let k = u16::from_be_bytes([b[p], b[p + 1]]);
        let len = u16::from_be_bytes([b[p + 2], b[p + 3]]) as usize;
        if k == kind {
            return b.get(p + 4..p + 4 + len);
        }
        p += 4 + len;
    }
    None
}

/// The Certificate Transparency timestamps a TLS 1.2 server sends in its
/// ServerHello (the signed_certificate_timestamp extension, RFC 6962): the
/// way to log a certificate without reissuing it. TLS 1.3 sends them
/// encrypted, with the certificate, out of reach of a hello read in plain
/// text. `None` when the server does not take TLS 1.2; their signatures are
/// not checked ([handshake_sct_list] and [crate::transparency] do).
pub fn handshake_scts(
    addr: SocketAddr,
    host: &str,
    opts: &Options,
) -> io::Result<Option<Vec<Sct>>> {
    Ok(handshake_sct_list(addr, host, opts)?.map(|data| sct_list(&data)))
}

/// [handshake_scts] as sent: the extension's data, a
/// SignedCertificateTimestampList (empty when the server sent none), for
/// [crate::transparency].
pub fn handshake_sct_list(
    addr: SocketAddr,
    host: &str,
    opts: &Options,
) -> io::Result<Option<Vec<u8>>> {
    let sni = opts.sni.clone().unwrap_or_else(|| host.to_owned());
    let asker = Asker {
        addr,
        sni: &sni,
        opts,
    };
    let rng = SystemRandom::new();
    let suites = &legacy_suites()[..CHUNK];
    let mut sock = asker.connect()?;
    let name = sni.parse::<IpAddr>().is_err().then_some(sni.as_str());
    sock.write_all(&client_hello_with(
        Protocol::Tls12,
        suites,
        name,
        &rng,
        true,
        None,
    ))?;
    let Ok(body) = read_server_hello(&mut sock) else {
        return Ok(None);
    };
    if !matches!(
        server_hello(&body),
        Some(Answer::Chose {
            version: 0x0303,
            ..
        })
    ) {
        return Ok(None);
    }
    Ok(Some(
        hello_extension(&body, 18)
            .map(<[u8]>::to_vec)
            .unwrap_or_default(),
    ))
}

/// A SignedCertificateTimestampList: each log's ID and time.
fn sct_list(d: &[u8]) -> Vec<Sct> {
    let mut out = Vec::new();
    let Some(list) = d.get(2..) else {
        return out;
    };
    let mut p = 0;
    while p + 2 <= list.len() {
        let len = u16::from_be_bytes([list[p], list[p + 1]]) as usize;
        let Some(sct) = list.get(p + 2..p + 2 + len) else {
            break;
        };
        // version (v1 = 0), the log's ID, the time in milliseconds.
        if sct.len() >= 41 && sct[0] == 0 {
            let mut ms = [0u8; 8];
            ms.copy_from_slice(&sct[33..41]);
            out.push(Sct {
                log_id: crate::der::base64(&sct[1..33]),
                timestamp: i64::try_from(u64::from_be_bytes(ms) / 1000).unwrap_or(i64::MAX),
            });
        }
        p += 2 + len;
    }
    out
}

/// The suite and version of a ServerHello's body.
fn server_hello(b: &[u8]) -> Option<Answer> {
    let legacy = u16::from_be_bytes([*b.first()?, *b.get(1)?]);
    let mut p = 2 + 32;
    let sid = *b.get(p)? as usize;
    p += 1 + sid;
    let suite = u16::from_be_bytes([*b.get(p)?, *b.get(p + 1)?]);
    p += 3; // the suite and the compression method
    let mut version = legacy;
    if let (Some(&hi), Some(&lo)) = (b.get(p), b.get(p + 1)) {
        let end = (p + 2 + u16::from_be_bytes([hi, lo]) as usize).min(b.len());
        p += 2;
        while p + 4 <= end {
            let kind = u16::from_be_bytes([b[p], b[p + 1]]);
            let len = u16::from_be_bytes([b[p + 2], b[p + 3]]) as usize;
            if kind == 0x002b && len == 2 && p + 6 <= end {
                version = u16::from_be_bytes([b[p + 4], b[p + 5]]);
            }
            p += 4 + len;
        }
    }
    Some(Answer::Chose { suite, version })
}

fn alert_name(d: u8) -> String {
    match d {
        10 => "unexpected_message".into(),
        40 => "handshake_failure".into(),
        47 => "illegal_parameter".into(),
        50 => "decode_error".into(),
        70 => "protocol_version".into(),
        71 => "insufficient_security".into(),
        80 => "internal_error".into(),
        86 => "inappropriate_fallback".into(),
        109 => "missing_extension".into(),
        112 => "unrecognized_name".into(),
        d => format!("alert {d}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_suites_offered() {
        let all = legacy_suites();
        assert!(all.len() > 150 && all.len() < 260, "{}", all.len());
        let names: Vec<&str> = all
            .iter()
            .filter_map(|&id| Suite::new(id))
            .map(|s| s.name)
            .collect();
        assert!(!names
            .iter()
            .any(|n| n.contains("PSK") || n.starts_with("TLS13_")));
        // Strongest first.
        assert_eq!(Suite::new(all[0]).unwrap().strength, Strength::Strong);
        assert_eq!(
            Suite::new(*all.last().unwrap()).unwrap().strength,
            Strength::Weak
        );
        assert!(names.contains(&"TLS_RSA_WITH_3DES_EDE_CBC_SHA"));
    }

    #[test]
    fn strengths() {
        let s = |n: &str| strength(n);
        assert_eq!(s("TLS13_AES_256_GCM_SHA384"), Strength::Strong);
        assert_eq!(s("TLS13_AES_128_CCM_8_SHA256"), Strength::Legacy);
        assert_eq!(s("TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256"), Strength::Strong);
        assert_eq!(
            s("TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256"),
            Strength::Strong
        );
        assert_eq!(s("TLS_DHE_RSA_WITH_AES_256_CCM"), Strength::Strong);
        assert_eq!(s("TLS_DHE_RSA_WITH_AES_256_CCM_8"), Strength::Legacy);
        assert_eq!(s("TLS_ECDHE_RSA_WITH_AES_128_CBC_SHA"), Strength::Legacy);
        assert_eq!(
            s("TLS_RSA_WITH_AES_128_GCM_SHA256"),
            Strength::NoForwardSecrecy
        );
        assert_eq!(
            s("TLS_ECDH_RSA_WITH_AES_128_GCM_SHA256"),
            Strength::NoForwardSecrecy
        );
        for weak in [
            "TLS_RSA_WITH_3DES_EDE_CBC_SHA",
            "TLS_ECDHE_RSA_WITH_RC4_128_SHA",
            "TLS_RSA_WITH_DES_CBC_SHA",
            "TLS_RSA_EXPORT_WITH_RC4_40_MD5",
            "TLS_DH_anon_WITH_AES_128_GCM_SHA256",
            "TLS_RSA_WITH_NULL_SHA256",
            "TLS_ECDHE_RSA_WITH_NULL_SHA",
            "TLS_RSA_WITH_IDEA_CBC_SHA",
        ] {
            assert_eq!(s(weak), Strength::Weak, "{weak}");
        }
        assert_eq!(weak_family("TLS_RSA_WITH_3DES_EDE_CBC_SHA"), Some("3DES"));
        assert_eq!(
            weak_family("TLS_ECDH_anon_WITH_AES_128_CBC_SHA"),
            Some("anonymous")
        );
    }

    #[test]
    fn a_hello_and_its_padding() {
        let rng = SystemRandom::new();
        for p in Protocol::ALL {
            let suites = if p == Protocol::Tls13 {
                &TLS13[..]
            } else {
                &legacy_suites()[..CHUNK]
            };
            let h = client_hello(p, suites, Some("example.com"), &rng);
            assert_eq!(h[0], 22);
            assert_eq!(u16::from_be_bytes([h[3], h[4]]) as usize, h.len() - 5);
            assert_eq!(h[5], 1, "ClientHello");
            let len = h.len() - 5;
            // SSL 3.0's has no extensions to pad with.
            if p != Protocol::Ssl3 {
                assert!(!(0x100..0x200).contains(&len), "{p:?}: {len} bytes");
            }
        }
        // One of 256 to 511 bytes is padded to 512.
        let h = client_hello(
            Protocol::Tls12,
            &legacy_suites()[..60],
            Some("a.example"),
            &rng,
        );
        assert_eq!(h.len() - 5, 0x200);
        let h = client_hello(Protocol::Tls12, &legacy_suites()[..2], None, &rng);
        assert!(h.len() - 5 < 0x100);
    }

    #[test]
    fn server_answers_read() {
        // A TLS 1.2 ServerHello: version, random, empty session, suite,
        // compression, renegotiation_info.
        let mut b = vec![0x03, 0x03];
        b.extend([7u8; 32]);
        b.extend([0, 0xc0, 0x2f, 0, 0, 5, 0xff, 0x01, 0, 1, 0]);
        let mut rec = vec![22, 3, 3];
        let mut hs = vec![2, 0, 0, b.len() as u8];
        hs.extend(&b);
        rec.extend((hs.len() as u16).to_be_bytes());
        rec.extend(&hs);
        assert_eq!(
            read_answer(&mut &rec[..]),
            Answer::Chose {
                suite: 0xc02f,
                version: 0x0303
            }
        );
        // TLS 1.3: supported_versions says so; split over two records.
        let mut b = vec![0x03, 0x03];
        b.extend([7u8; 32]);
        b.extend([32]);
        b.extend([1u8; 32]);
        b.extend([0x13, 0x02, 0, 0, 6, 0, 0x2b, 0, 2, 3, 4]);
        let mut hs = vec![2, 0, 0, b.len() as u8];
        hs.extend(&b);
        let (one, two) = hs.split_at(10);
        let mut rec = vec![22, 3, 3];
        rec.extend((one.len() as u16).to_be_bytes());
        rec.extend(one);
        rec.extend([22, 3, 3]);
        rec.extend((two.len() as u16).to_be_bytes());
        rec.extend(two);
        assert_eq!(
            read_answer(&mut &rec[..]),
            Answer::Chose {
                suite: 0x1302,
                version: 0x0304
            }
        );
        assert_eq!(
            read_answer(&mut &[21u8, 3, 1, 0, 2, 2, 70][..]),
            Answer::Alert(70)
        );
        assert_eq!(read_answer(&mut &[][..]), Answer::Closed);
        assert!(matches!(
            read_answer(&mut &b"HTTP/1.1 400 Bad Request\r\n"[..]),
            Answer::Garbled(s) if s.contains("HTTP/")
        ));
    }

    #[test]
    fn lists() {
        assert_eq!(and_list(&["TLS 1.2"]), "TLS 1.2");
        assert_eq!(and_list(&["TLS 1.2", "TLS 1.3"]), "TLS 1.2 and TLS 1.3");
        assert_eq!(and_list(&["A", "B", "C"]), "A, B and C");
    }
}
