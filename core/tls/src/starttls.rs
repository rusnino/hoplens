//! STARTTLS: the plain-text exchange that upgrades a connection to TLS for
//! mail (SMTP, IMAP, POP3), LDAP, FTP, XMPP, PostgreSQL and MySQL. After the server's go
//! ahead the TLS handshake runs on the same socket, as on a TLS port.
//!
//! Only what the upgrade needs is sent: a greeting is read, capabilities are
//! asked where the protocol has them (to say why TLS is missing), then the
//! upgrade command. Nothing is logged in and no mail is sent.

use std::io::{self, Read, Write};

use crate::der::tlv;

/// A protocol that starts in plain text and upgrades the same connection to
/// TLS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartTls {
    /// `EHLO`, then `STARTTLS` (RFC 3207): ports 25, 587, 2525.
    Smtp,
    /// `CAPABILITY`, then `STARTTLS` (RFC 3501): port 143.
    Imap,
    /// `STLS` (RFC 2595): port 110.
    Pop3,
    /// The StartTLS extended operation (RFC 4511): ports 389 and 3268.
    Ldap,
    /// `AUTH TLS` (RFC 4217): port 21.
    Ftp,
    /// `SSLRequest`: port 5432.
    Postgres,
    /// `<starttls/>` in the XML stream (RFC 6120): ports 5222 (clients) and
    /// 5269 (servers).
    Xmpp,
    /// The `SSLRequest` packet after the server's handshake: port 3306
    /// (MySQL and MariaDB).
    Mysql,
}

impl StartTls {
    pub const ALL: [StartTls; 8] = [
        StartTls::Smtp,
        StartTls::Imap,
        StartTls::Pop3,
        StartTls::Ldap,
        StartTls::Ftp,
        StartTls::Postgres,
        StartTls::Xmpp,
        StartTls::Mysql,
    ];

    /// The protocol a port speaks when it upgrades with STARTTLS; `None` for
    /// a TLS port or one hoplens does not know.
    pub fn for_port(port: u16) -> Option<StartTls> {
        match port {
            25 | 587 | 2525 => Some(StartTls::Smtp),
            143 => Some(StartTls::Imap),
            110 => Some(StartTls::Pop3),
            389 | 3268 => Some(StartTls::Ldap),
            21 => Some(StartTls::Ftp),
            5432 => Some(StartTls::Postgres),
            5222 | 5269 => Some(StartTls::Xmpp),
            3306 => Some(StartTls::Mysql),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            StartTls::Smtp => "smtp",
            StartTls::Imap => "imap",
            StartTls::Pop3 => "pop3",
            StartTls::Ldap => "ldap",
            StartTls::Ftp => "ftp",
            StartTls::Postgres => "postgres",
            StartTls::Xmpp => "xmpp",
            StartTls::Mysql => "mysql",
        }
    }

    pub fn from_id(s: &str) -> Option<StartTls> {
        StartTls::ALL
            .into_iter()
            .find(|p| p.id().eq_ignore_ascii_case(s))
    }

    pub fn name(self) -> &'static str {
        match self {
            StartTls::Smtp => "SMTP",
            StartTls::Imap => "IMAP",
            StartTls::Pop3 => "POP3",
            StartTls::Ldap => "LDAP",
            StartTls::Ftp => "FTP",
            StartTls::Postgres => "PostgreSQL",
            StartTls::Xmpp => "XMPP",
            StartTls::Mysql => "MySQL",
        }
    }

    /// "an SMTP server", "a POP3 server".
    fn article(self) -> &'static str {
        match self {
            StartTls::Pop3 | StartTls::Postgres | StartTls::Mysql => "a",
            _ => "an",
        }
    }
}

/// Why the connection was not upgraded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// The server answered but offers or allows no TLS.
    Refused(String),
    /// STARTTLS was masked on the way, by a firewall's SMTP inspection.
    Stripped(String),
    /// The exchange broke off, or the server speaks another protocol.
    Failed(String),
}

/// What the plain-text phase gave.
#[derive(Debug)]
pub(crate) struct Exchange {
    /// The server's greeting: who answered ("mx.example.com ESMTP Postfix").
    pub banner: Option<String>,
    /// `None`: the server said go ahead, TLS comes next.
    pub refusal: Option<Refusal>,
}

/// RFC 5321's address literal for SMTP's EHLO (`[192.0.2.1]`,
/// `[IPv6:2001:db8::1]`): hoplens has no name of its own to give.
pub(crate) fn client_literal(sock: &std::net::TcpStream) -> String {
    match sock.local_addr() {
        Ok(std::net::SocketAddr::V6(a)) => format!("[IPv6:{}]", a.ip()),
        Ok(a) => format!("[{}]", a.ip()),
        Err(_) => "[127.0.0.1]".to_owned(),
    }
}

/// Who is talking: hoplens's name for itself and the server's.
pub(crate) struct Peers<'a> {
    /// The name sent in SMTP's EHLO: an address literal such as
    /// `[192.0.2.1]`, as RFC 5321 asks of a client without a name of its own.
    pub client: &'a str,
    /// The server's name (the SNI): XMPP's stream goes `to` it.
    pub server: &'a str,
    /// The server's port: XMPP's 5269 is between servers.
    pub port: u16,
}

/// Runs the plain-text phase of `proto` on `sock`.
pub(crate) fn upgrade<S: Read + Write>(proto: StartTls, sock: &mut S, peers: &Peers) -> Exchange {
    let mut c = Conn {
        sock,
        buf: Vec::new(),
        total: 0,
        banner: None,
    };
    let result = match proto {
        StartTls::Smtp => smtp(&mut c, peers.client),
        StartTls::Imap => imap(&mut c),
        StartTls::Pop3 => pop3(&mut c),
        StartTls::Ldap => ldap(&mut c),
        StartTls::Ftp => ftp(&mut c),
        StartTls::Postgres => postgres(&mut c),
        StartTls::Xmpp => xmpp(&mut c, peers.server, peers.port == 5269),
        StartTls::Mysql => mysql(&mut c),
    };
    Exchange {
        banner: c.banner,
        refusal: result.err(),
    }
}

/// More than this before the go ahead is not the protocol asked for.
const MAX_PLAIN: usize = 64 * 1024;

struct Conn<'a, S> {
    sock: &'a mut S,
    buf: Vec<u8>,
    total: usize,
    banner: Option<String>,
}

impl<S: Read + Write> Conn<'_, S> {
    fn fill(&mut self) -> io::Result<()> {
        let mut chunk = [0u8; 2048];
        let n = self.sock.read(&mut chunk)?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.total += n;
        if self.total > MAX_PLAIN {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the server sent too much",
            ));
        }
        self.buf.extend_from_slice(&chunk[..n]);
        Ok(())
    }

    /// One line, without its line end.
    fn line(&mut self) -> io::Result<String> {
        loop {
            if let Some(i) = self.buf.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = self.buf.drain(..=i).collect();
                let text = String::from_utf8_lossy(&line);
                return Ok(text.trim_end_matches(['\r', '\n']).to_owned());
            }
            self.fill()?;
        }
    }

    /// Everything up to the point where `done` holds for the text read so
    /// far (XMPP's stream has no lines to wait for).
    fn until(&mut self, done: impl Fn(&str) -> bool) -> io::Result<String> {
        loop {
            let text = String::from_utf8_lossy(&self.buf).into_owned();
            if done(&text) {
                self.buf.clear();
                return Ok(text);
            }
            self.fill()?;
        }
    }

    fn exact(&mut self, n: usize) -> io::Result<Vec<u8>> {
        while self.buf.len() < n {
            self.fill()?;
        }
        Ok(self.buf.drain(..n).collect())
    }

    fn send(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.sock.write_all(bytes)?;
        self.sock.flush()
    }

    /// A line command, mapping a failure to what was being done.
    fn command(&mut self, cmd: &str) -> Result<(), Refusal> {
        self.send(format!("{cmd}\r\n").as_bytes())
            .map_err(|e| broke(&format!("sending {cmd}"), &e))
    }

    fn greeted(&mut self, text: &str) {
        self.banner = Some(shown(text, 120));
    }
}

/// `Failed` for an I/O error while waiting for `what`.
fn broke(what: &str, e: &io::Error) -> Refusal {
    let why = match e.kind() {
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => "timed out".to_owned(),
        io::ErrorKind::UnexpectedEof => "the server closed the connection".to_owned(),
        io::ErrorKind::ConnectionReset => "the connection was reset".to_owned(),
        _ => e.to_string(),
    };
    Refusal::Failed(format!("{what}: {why}"))
}

/// A server's words for a person: printable, at most `max` characters.
fn shown(text: &str, max: usize) -> String {
    let clean: String = text
        .trim()
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if clean.chars().count() > max {
        let cut: String = clean.chars().take(max).collect();
        format!("{cut}…")
    } else {
        clean
    }
}

/// Not the protocol asked for: what the server said instead.
fn not_proto(proto: StartTls, said: &str) -> Refusal {
    Refusal::Failed(format!(
        "not {} {} server: it said \"{}\"",
        proto.article(),
        proto.name(),
        shown(said, 60)
    ))
}

/// An SMTP or FTP reply: its code and its lines' text. A reply goes on
/// while the character after the code is `-`, up to a line that starts with
/// the code and a space; `Err` holds a first line without a code.
fn reply<S: Read + Write>(c: &mut Conn<S>) -> io::Result<Result<(u16, Vec<String>), String>> {
    let first = c.line()?;
    let Some(code) = first.get(..3).and_then(|d| d.parse::<u16>().ok()) else {
        return Ok(Err(first));
    };
    let digits = first[..3].to_owned();
    let text = |l: &str| l.get(4..).unwrap_or("").to_owned();
    let mut lines = vec![text(&first)];
    if first.as_bytes().get(3) == Some(&b'-') {
        loop {
            let l = c.line()?;
            let last = l == digits || l.strip_prefix(&digits).is_some_and(|r| r.starts_with(' '));
            // FTP lets the lines between the first and the last go without
            // the code.
            lines.push(if l.starts_with(&digits) { text(&l) } else { l });
            if last {
                break;
            }
        }
    }
    Ok(Ok((code, lines)))
}

fn smtp<S: Read + Write>(c: &mut Conn<S>, client: &str) -> Result<(), Refusal> {
    let p = StartTls::Smtp;
    let (code, lines) = reply(c)
        .map_err(|e| broke("no SMTP greeting", &e))?
        .map_err(|said| not_proto(p, &said))?;
    c.greeted(&lines[0]);
    if code != 220 {
        return Err(Refusal::Refused(format!(
            "the server refuses service: {code} {}",
            shown(&lines.join(" "), 80)
        )));
    }
    c.command(&format!("EHLO {client}"))?;
    let (code, lines) = reply(c)
        .map_err(|e| broke("no answer to EHLO", &e))?
        .map_err(|said| not_proto(p, &said))?;
    if code != 250 {
        let _ = c.command("QUIT");
        return Err(Refusal::Refused(format!(
            "the server does not speak ESMTP, so no STARTTLS (EHLO: {code} {})",
            shown(&lines.join(" "), 60)
        )));
    }
    let keywords: Vec<String> = lines
        .iter()
        .skip(1)
        .filter_map(|l| l.split_whitespace().next())
        .map(str::to_ascii_uppercase)
        .collect();
    let offered = keywords.iter().any(|k| k == "STARTTLS");
    let masked = keywords.iter().find(|k| is_masked(k)).cloned();
    // Like `openssl s_client`, ask even when it is not offered: the answer
    // says more than its absence.
    c.command("STARTTLS")?;
    let (code, lines) = reply(c)
        .map_err(|e| broke("no answer to STARTTLS", &e))?
        .map_err(|said| not_proto(p, &said))?;
    if code == 220 {
        return Ok(());
    }
    let _ = c.command("QUIT");
    let said = format!("{code} {}", shown(&lines.join(" "), 60));
    Err(match (masked, offered) {
        (Some(m), false) => Refusal::Stripped(format!(
            "the EHLO answer lists {m} where STARTTLS should be, and STARTTLS gets {said}"
        )),
        (None, false) => Refusal::Refused(format!("the server does not offer STARTTLS ({said})")),
        (_, true) => Refusal::Refused(format!("STARTTLS refused: {said}")),
    })
}

/// A capability overwritten with X's: what Cisco ASA and FTD's ESMTP
/// inspection does to commands its policy does not allow ("XXXXXXXA" for
/// STARTTLS).
fn is_masked(keyword: &str) -> bool {
    keyword.len() >= 4
        && keyword.starts_with("XXX")
        && keyword.bytes().all(|b| b == b'X' || b == b'A')
}

/// Drops an IMAP response code (`[CAPABILITY …]`) from a greeting's text.
fn without_code(text: &str) -> &str {
    match text.strip_prefix('[').and_then(|t| t.split_once(']')) {
        Some((_, rest)) => rest.trim_start(),
        None => text,
    }
}

/// Lines up to the tagged answer for `tag`: the untagged ones and the
/// tagged one.
fn imap_answer<S: Read + Write>(c: &mut Conn<S>, tag: &str) -> io::Result<(Vec<String>, String)> {
    let mut untagged = Vec::new();
    loop {
        let l = c.line()?;
        if let Some(rest) = l.strip_prefix(tag).and_then(|r| r.strip_prefix(' ')) {
            return Ok((untagged, rest.to_owned()));
        }
        untagged.push(l);
        if untagged.len() > 200 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "too many lines"));
        }
    }
}

fn imap<S: Read + Write>(c: &mut Conn<S>) -> Result<(), Refusal> {
    let p = StartTls::Imap;
    let greeting = c.line().map_err(|e| broke("no IMAP greeting", &e))?;
    // Upper case keeps the byte offsets, so `rest` maps back to `greeting`.
    let upper = greeting.to_ascii_uppercase();
    let mut caps = String::new();
    let ok = upper
        .strip_prefix("* OK")
        .or_else(|| upper.strip_prefix("* PREAUTH"))
        .map(str::trim_start);
    if let Some(rest) = ok {
        if rest.starts_with("[CAPABILITY ") {
            caps = rest.to_owned();
        }
        let text = &greeting[greeting.len() - rest.len()..];
        c.greeted(without_code(text));
    } else if upper.starts_with("* BYE") {
        c.greeted(greeting.get(6..).unwrap_or(""));
        return Err(Refusal::Refused(format!(
            "the server refuses service: {}",
            shown(&greeting, 80)
        )));
    } else {
        return Err(not_proto(p, &greeting));
    }
    if caps.is_empty() {
        c.command("a1 CAPABILITY")?;
        let (untagged, _) =
            imap_answer(c, "a1").map_err(|e| broke("no answer to CAPABILITY", &e))?;
        caps = untagged
            .iter()
            .find(|l| l.to_ascii_uppercase().starts_with("* CAPABILITY "))
            .map(|l| l.to_ascii_uppercase())
            .unwrap_or_default();
    }
    let offered = caps
        .split_whitespace()
        .any(|w| w.trim_end_matches(']') == "STARTTLS");
    c.command("a2 STARTTLS")?;
    let (_, answer) = imap_answer(c, "a2").map_err(|e| broke("no answer to STARTTLS", &e))?;
    if answer.to_ascii_uppercase().starts_with("OK") {
        return Ok(());
    }
    let _ = c.command("a3 LOGOUT");
    let said = shown(&answer, 60);
    Err(Refusal::Refused(if offered {
        format!("STARTTLS refused: {said}")
    } else {
        format!("the server does not offer STARTTLS ({said})")
    }))
}

fn pop3<S: Read + Write>(c: &mut Conn<S>) -> Result<(), Refusal> {
    let p = StartTls::Pop3;
    let greeting = c.line().map_err(|e| broke("no POP3 greeting", &e))?;
    if let Some(rest) = greeting.strip_prefix("+OK") {
        c.greeted(rest);
    } else if greeting.starts_with("-ERR") {
        return Err(Refusal::Refused(format!(
            "the server refuses service: {}",
            shown(&greeting, 80)
        )));
    } else {
        return Err(not_proto(p, &greeting));
    }
    c.command("STLS")?;
    let answer = c.line().map_err(|e| broke("no answer to STLS", &e))?;
    if answer.starts_with("+OK") {
        return Ok(());
    }
    let _ = c.command("QUIT");
    Err(Refusal::Refused(format!(
        "STLS refused: {}",
        shown(&answer, 60)
    )))
}

fn ftp<S: Read + Write>(c: &mut Conn<S>) -> Result<(), Refusal> {
    let p = StartTls::Ftp;
    let (code, lines) = reply(c)
        .map_err(|e| broke("no FTP greeting", &e))?
        .map_err(|said| not_proto(p, &said))?;
    c.greeted(&lines[0]);
    if code != 220 {
        return Err(Refusal::Refused(format!(
            "the server refuses service: {code} {}",
            shown(&lines.join(" "), 80)
        )));
    }
    c.command("AUTH TLS")?;
    let (code, lines) = reply(c)
        .map_err(|e| broke("no answer to AUTH TLS", &e))?
        .map_err(|said| not_proto(p, &said))?;
    if code == 234 {
        return Ok(());
    }
    let _ = c.command("QUIT");
    Err(Refusal::Refused(format!(
        "AUTH TLS refused: {code} {}",
        shown(&lines.join(" "), 60)
    )))
}

/// The StartTLS extended request: message 1, request name
/// 1.3.6.1.4.1.1466.20037.
pub(crate) const LDAP_STARTTLS: &[u8] =
    b"\x30\x1d\x02\x01\x01\x77\x18\x80\x161.3.6.1.4.1.1466.20037";

fn ldap<S: Read + Write>(c: &mut Conn<S>) -> Result<(), Refusal> {
    c.send(LDAP_STARTTLS)
        .map_err(|e| broke("sending StartTLS", &e))?;
    let (tag, body) = ber(c).map_err(|e| broke("no answer to StartTLS", &e))?;
    let Some((id, code, diagnostic)) = (tag == 0x30).then(|| ldap_result(&body)).flatten() else {
        return Err(Refusal::Failed(
            "not an LDAP server: its answer is not an LDAP message".into(),
        ));
    };
    if id == 1 && code == 0 {
        return Ok(());
    }
    let mut said = format!("result {code}, {}", ldap_code(code));
    if !diagnostic.is_empty() {
        said.push_str(&format!(": {}", shown(&diagnostic, 60)));
    }
    Err(Refusal::Refused(match (id, code) {
        // A notice of disconnection.
        (0, _) => format!("the server disconnects ({said})"),
        // What a server without StartTLS answers.
        (_, 2) => format!("the server does not support StartTLS ({said})"),
        _ => format!("StartTLS refused ({said})"),
    }))
}

fn ldap_code(code: u32) -> &'static str {
    match code {
        1 => "operationsError",
        2 => "protocolError",
        12 => "unavailableCriticalExtension",
        51 => "busy",
        52 => "unavailable",
        53 => "unwillingToPerform",
        80 => "other",
        _ => "error",
    }
}

/// One BER element from the socket: its tag and its contents.
fn ber<S: Read + Write>(c: &mut Conn<S>) -> io::Result<(u8, Vec<u8>)> {
    let head = c.exact(2)?;
    let len = match head[1] {
        n if n < 0x80 => usize::from(n),
        n @ 0x81..=0x83 => c
            .exact(usize::from(n & 0x7f))?
            .iter()
            .fold(0usize, |a, &b| a << 8 | usize::from(b)),
        _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "not BER")),
    };
    if len > MAX_PLAIN {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "too long"));
    }
    Ok((head[0], c.exact(len)?))
}

/// An ExtendedResponse's message id, result code and diagnostic message.
fn ldap_result(message: &[u8]) -> Option<(u32, u32, String)> {
    let mut m = message;
    let (tag, id) = tlv(&mut m)?;
    if tag != 0x02 || id.len() > 4 {
        return None;
    }
    let id = id.iter().fold(0u32, |a, &b| a << 8 | u32::from(b));
    let (tag, mut response) = tlv(&mut m)?;
    if tag != 0x78 {
        return None;
    }
    let (tag, code) = tlv(&mut response)?;
    if tag != 0x0a || code.is_empty() || code.len() > 4 {
        return None;
    }
    let code = code.iter().fold(0u32, |a, &b| a << 8 | u32::from(b));
    let _matched = tlv(&mut response)?;
    let diagnostic = tlv(&mut response)
        .filter(|(t, _)| *t == 0x04)
        .map(|(_, d)| String::from_utf8_lossy(d).into_owned())
        .unwrap_or_default();
    Some((id, code, diagnostic))
}

/// PostgreSQL's SSLRequest: length 8, code 80877103.
pub(crate) const PG_SSL_REQUEST: [u8; 8] = [0, 0, 0, 8, 0x04, 0xd2, 0x16, 0x2f];

fn postgres<S: Read + Write>(c: &mut Conn<S>) -> Result<(), Refusal> {
    c.send(&PG_SSL_REQUEST)
        .map_err(|e| broke("sending SSLRequest", &e))?;
    let answer = c
        .exact(1)
        .map_err(|e| broke("no answer to SSLRequest", &e))?;
    match answer[0] {
        b'S' => Ok(()),
        b'N' => Err(Refusal::Refused(
            "the server does not accept TLS (it answers N to SSLRequest: ssl is off)".into(),
        )),
        b'E' => Err(Refusal::Refused(
            "the server answers SSLRequest with an error (a server too old for it)".into(),
        )),
        other => Err(Refusal::Failed(format!(
            "not a PostgreSQL server: it answered byte {other:#04x}"
        ))),
    }
}

const XMPP_TLS: &str = "urn:ietf:params:xml:ns:xmpp-tls";

/// An XML attribute value for `'…'`.
fn xml_text(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('\'', "&apos;")
        .replace('<', "&lt;")
}

/// The element inside `<stream:error>`: "host-unknown", "policy-violation".
fn stream_error(text: &str) -> String {
    text.split_once("<stream:error")
        .and_then(|(_, rest)| rest.split_once('>'))
        .and_then(|(_, rest)| rest.trim_start().strip_prefix('<'))
        .map(|rest| {
            rest.chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
                .collect()
        })
        .filter(|e: &String| !e.is_empty())
        .unwrap_or_else(|| "an error".to_owned())
}

fn xmpp<S: Read + Write>(
    c: &mut Conn<S>,
    domain: &str,
    between_servers: bool,
) -> Result<(), Refusal> {
    let ns = if between_servers {
        "jabber:server"
    } else {
        "jabber:client"
    };
    let open = format!(
        "<?xml version='1.0'?><stream:stream to='{}' version='1.0' xmlns='{ns}' xmlns:stream='http://etherx.jabber.org/streams'>",
        xml_text(domain)
    );
    c.send(open.as_bytes())
        .map_err(|e| broke("opening the XMPP stream", &e))?;
    let ended = |t: &str| {
        t.contains("</stream:features>")
            || t.contains("<stream:features/>")
            || t.contains("</stream:error>")
            || t.contains("</stream:stream>")
            // Not XML at all: an HTTP or SSH answer, a mail greeting.
            || (t.len() >= 4 && !t.trim_start().starts_with('<'))
    };
    let features = c
        .until(ended)
        .map_err(|e| broke("no XMPP stream features", &e))?;
    if !features.contains("stream:stream") {
        let first = features.lines().next().unwrap_or("");
        return Err(not_proto(StartTls::Xmpp, first));
    }
    if features.contains("<stream:error") {
        return Err(Refusal::Refused(format!(
            "the server ends the stream for {} with {}",
            domain,
            stream_error(&features)
        )));
    }
    let offered = features.contains(XMPP_TLS);
    c.send(format!("<starttls xmlns='{XMPP_TLS}'/>").as_bytes())
        .map_err(|e| broke("sending starttls", &e))?;
    let answer = c
        .until(|t| {
            t.contains("<proceed") || t.contains("<failure") || t.contains("</stream:stream>")
        })
        .map_err(|e| broke("no answer to starttls", &e))?;
    if answer.contains("<proceed") {
        return Ok(());
    }
    let _ = c.send(b"</stream:stream>");
    Err(Refusal::Refused(if offered {
        "starttls refused: the server answers <failure/>".to_owned()
    } else {
        "the server does not offer STARTTLS (no starttls among its stream features)".to_owned()
    }))
}

/// MySQL's capability flags (the protocol's client/server capabilities).
const MYSQL_LONG_PASSWORD: u32 = 0x1;
const MYSQL_PROTOCOL_41: u32 = 0x200;
const MYSQL_SSL: u32 = 0x800;
const MYSQL_SECURE_CONNECTION: u32 = 0x8000;
const MYSQL_PLUGIN_AUTH: u32 = 0x8_0000;

/// One MySQL packet: its sequence number and payload.
fn mysql_packet<S: Read + Write>(c: &mut Conn<S>) -> io::Result<(u8, Vec<u8>)> {
    let head = c.exact(4)?;
    let len = usize::from(head[0]) | usize::from(head[1]) << 8 | usize::from(head[2]) << 16;
    if len > MAX_PLAIN {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "too long"));
    }
    Ok((head[3], c.exact(len)?))
}

/// An ERR packet's text: "1130 Host 'x' is not allowed to connect".
fn mysql_error(payload: &[u8]) -> String {
    let code = payload
        .get(1..3)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .unwrap_or(0);
    let mut message = payload.get(3..).unwrap_or(&[]);
    if message.first() == Some(&b'#') {
        message = message.get(6..).unwrap_or(&[]);
    }
    format!("{code} {}", shown(&String::from_utf8_lossy(message), 80))
}

fn mysql<S: Read + Write>(c: &mut Conn<S>) -> Result<(), Refusal> {
    let p = StartTls::Mysql;
    let (seq, greeting) = mysql_packet(c).map_err(|e| broke("no MySQL greeting", &e))?;
    match greeting.first() {
        Some(0x0a) => {}
        Some(0xff) => {
            return Err(Refusal::Refused(format!(
                "the server refuses the connection: {}",
                mysql_error(&greeting)
            )))
        }
        _ => {
            return Err(Refusal::Failed(format!(
                "not {} {} server: its greeting is no MySQL handshake",
                p.article(),
                p.name()
            )))
        }
    }
    // Protocol 10: the server's version (NUL-terminated), the connection id
    // (4), auth data (8), a filler (1), the capabilities' low half (2), the
    // character set (1), status (2), the capabilities' high half (2).
    let rest = &greeting[1..];
    let nul = rest
        .iter()
        .position(|&b| b == 0)
        .ok_or_else(|| Refusal::Failed("not a MySQL server: its greeting has no version".into()))?;
    c.greeted(&String::from_utf8_lossy(&rest[..nul]));
    let after = &rest[nul + 1..];
    let half = |i: usize| {
        after
            .get(i..i + 2)
            .map_or(0, |b| u32::from(u16::from_le_bytes([b[0], b[1]])))
    };
    if after.len() < 15 {
        return Err(Refusal::Failed(
            "not a MySQL server: its greeting is cut short".into(),
        ));
    }
    let caps = half(13) | half(18) << 16;
    if caps & MYSQL_SSL == 0 {
        return Err(Refusal::Refused(
            "the server does not accept TLS (its capabilities have no SSL: TLS is off)".into(),
        ));
    }
    // SSLRequest: our capabilities, the largest packet, utf8, 23 zero bytes;
    // TLS follows at once.
    let flags = MYSQL_LONG_PASSWORD
        | MYSQL_PROTOCOL_41
        | MYSQL_SSL
        | MYSQL_SECURE_CONNECTION
        | MYSQL_PLUGIN_AUTH;
    let mut packet = vec![32, 0, 0, seq.wrapping_add(1)];
    packet.extend_from_slice(&flags.to_le_bytes());
    packet.extend_from_slice(&(16u32 << 20).to_le_bytes());
    packet.push(0x21);
    packet.extend_from_slice(&[0; 23]);
    c.send(&packet)
        .map_err(|e| broke("sending the SSL request", &e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports_and_names() {
        assert_eq!(StartTls::for_port(587), Some(StartTls::Smtp));
        assert_eq!(StartTls::for_port(3268), Some(StartTls::Ldap));
        assert_eq!(
            StartTls::for_port(993),
            None,
            "IMAP over TLS from the start"
        );
        for p in StartTls::ALL {
            assert_eq!(StartTls::from_id(p.id()), Some(p));
        }
        assert_eq!(StartTls::from_id("SMTP"), Some(StartTls::Smtp));
        assert_eq!(StartTls::for_port(5269), Some(StartTls::Xmpp));
        assert_eq!(StartTls::for_port(3306), Some(StartTls::Mysql));
        assert_eq!(StartTls::from_id("smtps"), None);
    }

    #[test]
    fn the_ldap_request_is_well_formed() {
        let mut d = LDAP_STARTTLS;
        let (tag, mut message) = tlv(&mut d).unwrap();
        assert!(d.is_empty() && tag == 0x30);
        assert_eq!(tlv(&mut message), Some((0x02, &[1u8][..])));
        let (tag, mut request) = tlv(&mut message).unwrap();
        assert!(message.is_empty() && tag == 0x77);
        assert_eq!(
            tlv(&mut request),
            Some((0x80, &b"1.3.6.1.4.1.1466.20037"[..]))
        );
    }

    #[test]
    fn ldap_results() {
        // Success, with the response name as OpenLDAP sends it.
        let ok = b"\x02\x01\x01\x78\x1f\x0a\x01\x00\x04\x00\x04\x00\x8a\x161.3.6.1.4.1.1466.20037";
        assert_eq!(ldap_result(ok), Some((1, 0, String::new())));
        let refused = b"\x02\x01\x01\x78\x0e\x0a\x01\x02\x04\x00\x04\x07no TLS!";
        assert_eq!(ldap_result(refused), Some((1, 2, "no TLS!".into())));
        assert_eq!(ldap_result(b"\x02\x01\x01\x63\x00"), None);
    }

    #[test]
    fn masked_capabilities() {
        assert!(is_masked("XXXXXXXA"));
        assert!(is_masked("XXXXXXXX"));
        assert!(!is_masked("8BITMIME"));
        assert!(!is_masked("XA"));
    }

    #[test]
    fn server_words() {
        assert_eq!(shown(" a\tb\x07c ", 10), "a b c");
        assert_eq!(shown("abcdef", 3), "abc…");
        assert_eq!(
            without_code("[CAPABILITY IMAP4rev1 STARTTLS] Dovecot ready."),
            "Dovecot ready."
        );
        assert_eq!(
            not_proto(StartTls::Postgres, "x"),
            Refusal::Failed("not a PostgreSQL server: it said \"x\"".into())
        );
        assert_eq!(
            not_proto(StartTls::Smtp, "SSH-2.0-OpenSSH_9.6"),
            Refusal::Failed("not an SMTP server: it said \"SSH-2.0-OpenSSH_9.6\"".into())
        );
    }
}
