//! End-to-end tests against tiny in-process DNS and WHOIS servers on
//! loopback — no internet needed.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, UdpSocket};
use std::str::FromStr;
use std::thread;
use std::time::Duration;

use hickory_proto::op::{Message, MessageType, ResponseCode};
use hickory_proto::rr::rdata::{A, MX, TXT};
use hickory_proto::rr::{Name, RData, Record as HRecord, RecordType as HType};
use hoplens_lookup::myip::{public_ip_from, Family, Method, Source};
use hoplens_lookup::{asn_for_ip, ptr, query, whois_from, DnsConfig, RecordType};

/// Answers every query from a fixed zone. With `truncate_udp`, UDP replies
/// carry the TC bit and no answers, so the client must retry over TCP.
fn spawn_dns(truncate_udp: bool) -> SocketAddr {
    // One port for both. Windows reserves ranges of TCP ports (Hyper-V,
    // WinNAT) that a free UDP port can fall into: take the TCP port first
    // and try again when UDP has it.
    let (udp, tcp) = (0..50)
        .find_map(|_| {
            let tcp = TcpListener::bind("127.0.0.1:0").ok()?;
            let udp = UdpSocket::bind(tcp.local_addr().ok()?).ok()?;
            Some((udp, tcp))
        })
        .expect("a loopback port free for UDP and TCP");
    let addr = udp.local_addr().unwrap();

    thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok((n, peer)) = udp.recv_from(&mut buf) {
            let q = Message::from_vec(&buf[..n]).unwrap();
            let mut r = respond(&q);
            if truncate_udp {
                r.answers.clear();
                r.metadata.truncation = true;
            }
            udp.send_to(&r.to_vec().unwrap(), peer).unwrap();
        }
    });
    thread::spawn(move || {
        for mut s in tcp.incoming().flatten() {
            let mut len = [0u8; 2];
            s.read_exact(&mut len).unwrap();
            let mut body = vec![0u8; u16::from_be_bytes(len).into()];
            s.read_exact(&mut body).unwrap();
            let r = respond(&Message::from_vec(&body).unwrap())
                .to_vec()
                .unwrap();
            s.write_all(&(r.len() as u16).to_be_bytes()).unwrap();
            s.write_all(&r).unwrap();
        }
    });
    addr
}

fn respond(q: &Message) -> Message {
    let mut r = Message::new(q.metadata.id, MessageType::Response, q.metadata.op_code);
    r.metadata.recursion_desired = q.metadata.recursion_desired;
    r.metadata.recursion_available = true;
    let question = q.queries[0].clone();
    let name = question.name().clone();
    let qname = name.to_ascii().to_lowercase();
    let rdata: Vec<RData> = match (qname.as_str(), question.query_type()) {
        ("example.test.", HType::A) => vec![RData::A(A(Ipv4Addr::new(192, 0, 2, 10)))],
        ("example.test.", HType::MX) => vec![RData::MX(MX::new(
            10,
            Name::from_str("mail.example.test.").unwrap(),
        ))],
        ("10.2.0.192.in-addr.arpa.", HType::PTR) => vec![RData::PTR(
            hickory_proto::rr::rdata::PTR(Name::from_str("host.example.test.").unwrap()),
        )],
        ("1.1.1.1.origin.asn.cymru.com.", HType::TXT) => {
            vec![RData::TXT(txt(
                "13335 | 1.1.1.0/24 | AU | apnic | 2011-08-11",
            ))]
        }
        // Like ns1.google.com: report the querier's address (loopback here).
        ("o-o.myaddr.l.google.com.", HType::TXT) => vec![RData::TXT(txt("127.0.0.1"))],
        ("myip.opendns.com.", HType::A) => vec![RData::A(A(Ipv4Addr::LOCALHOST))],
        ("as13335.asn.cymru.com.", HType::TXT) => {
            vec![RData::TXT(txt(
                "13335 | US | arin | 2010-07-14 | CLOUDFLARENET, US",
            ))]
        }
        _ => {
            r.metadata.response_code = ResponseCode::NXDomain;
            vec![]
        }
    };
    r.add_query(question);
    for d in rdata {
        r.answers.push(HRecord::from_rdata(name.clone(), 300, d));
    }
    r
}

fn txt(s: &str) -> TXT {
    TXT::try_new(std::iter::once(s.as_bytes().to_vec().into_boxed_slice())).unwrap()
}

fn cfg(server: SocketAddr) -> DnsConfig {
    DnsConfig {
        servers: vec![server],
        timeout: Duration::from_secs(2),
    }
}

#[test]
fn a_and_mx_over_udp() {
    let c = cfg(spawn_dns(false));
    let a = query("example.test", RecordType::A, &c).unwrap();
    assert_eq!(a.rcode, "No Error");
    assert!(!a.via_tcp);
    assert_eq!(a.records.len(), 1);
    assert_eq!(a.records[0].name, "example.test");
    assert_eq!(a.records[0].rtype, "A");
    assert_eq!(a.records[0].ttl, 300);
    assert_eq!(a.records[0].data, "192.0.2.10");

    let mx = query("example.test.", RecordType::Mx, &c).unwrap();
    assert_eq!(mx.records[0].data, "10 mail.example.test");
}

#[test]
fn truncated_udp_falls_back_to_tcp() {
    let c = cfg(spawn_dns(true));
    let a = query("example.test", RecordType::A, &c).unwrap();
    assert!(a.via_tcp);
    assert_eq!(a.records[0].data, "192.0.2.10");
}

#[test]
fn nxdomain_is_an_answer_not_an_error() {
    let c = cfg(spawn_dns(false));
    let a = query("missing.example.test", RecordType::A, &c).unwrap();
    assert_eq!(a.rcode, "Non-Existent Domain");
    assert!(a.records.is_empty());
}

#[test]
fn dead_server_falls_through_to_next() {
    let dead = UdpSocket::bind("127.0.0.1:0").unwrap(); // never answers
    let c = DnsConfig {
        servers: vec![dead.local_addr().unwrap(), spawn_dns(false)],
        timeout: Duration::from_millis(300),
    };
    let a = query("example.test", RecordType::A, &c).unwrap();
    assert_eq!(a.records[0].data, "192.0.2.10");
}

#[test]
fn reverse_lookup() {
    let c = cfg(spawn_dns(false));
    let name = ptr(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 10)), &c).unwrap();
    assert_eq!(name.as_deref(), Some("host.example.test"));
}

#[test]
fn asn_via_cymru_format() {
    let c = cfg(spawn_dns(false));
    let info = asn_for_ip("1.1.1.1".parse().unwrap(), &c).unwrap().unwrap();
    assert_eq!(info.asn, 13335);
    assert_eq!(info.prefix, "1.1.1.0/24");
    assert_eq!(info.as_name.as_deref(), Some("CLOUDFLARENET, US"));
    // Private addresses are not looked up at all.
    assert_eq!(
        asn_for_ip("192.168.1.1".parse().unwrap(), &c).unwrap(),
        None
    );
}

/// One-shot WHOIS server: checks the query, replies with `body`, closes.
fn spawn_whois(expect: &'static str, body: String) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let mut q = [0u8; 256];
        let n = s.read(&mut q).unwrap();
        assert_eq!(&q[..n], format!("{expect}\r\n").as_bytes());
        s.write_all(body.as_bytes()).unwrap();
    });
    port
}

#[test]
fn whois_follows_referral() {
    let registry = spawn_whois(
        "example.test",
        "Domain Name: EXAMPLE.TEST\r\nStatus: ok\r\n".into(),
    );
    // The root server is asked for the TLD only, the registry for the domain.
    let iana = spawn_whois(
        "test",
        format!("domain: TEST\nwhois:  127.0.0.1:{registry}\n"),
    );
    let chain = whois_from("127.0.0.1", iana, "example.test", Duration::from_secs(2)).unwrap();
    assert_eq!(chain.len(), 2);
    assert_eq!(chain[0].server, format!("127.0.0.1:{iana}"));
    assert_eq!(chain[1].server, format!("127.0.0.1:{registry}"));
    assert!(chain[1]
        .text
        .contains("Domain Name: EXAMPLE.TEST\nStatus: ok"));
}

#[test]
fn whois_keeps_partial_chain_when_referral_fails() {
    let closed = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let iana = spawn_whois("test", format!("refer: 127.0.0.1:{closed}\n"));
    let chain = whois_from("127.0.0.1", iana, "example.test", Duration::from_secs(2)).unwrap();
    assert_eq!(chain.len(), 2);
    assert!(chain[1].text.starts_with("% referral failed"));
}

#[test]
fn public_ip_via_google_txt_and_opendns_fallback() {
    let server = spawn_dns(false);
    let dead = UdpSocket::bind("127.0.0.1:0").unwrap();
    let t = Duration::from_millis(300);

    let google = Source {
        server,
        method: Method::GoogleTxt,
    };
    assert_eq!(
        public_ip_from(&[google], Family::V4, t).unwrap(),
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    );

    // First source dead → OpenDNS-style A query answers.
    let sources = [
        Source {
            server: dead.local_addr().unwrap(),
            method: Method::GoogleTxt,
        },
        Source {
            server,
            method: Method::OpenDns,
        },
    ];
    assert_eq!(
        public_ip_from(&sources, Family::V4, t).unwrap(),
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    );

    // Asking for IPv6 when only an IPv4 address comes back is an error.
    assert!(public_ip_from(&[google], Family::V6, t).is_err());
}
