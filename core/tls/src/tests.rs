use std::net::{TcpListener, TcpStream};
use std::thread;

use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, DnType, IsCa, KeyPair};
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::{ServerConfig, ServerConnection};

use super::*;

/// A CA with `name` as its common name.
fn ca(name: &str) -> CertifiedIssuer<'static, KeyPair> {
    let mut p = CertificateParams::new(Vec::<String>::new()).unwrap();
    p.distinguished_name.push(DnType::CommonName, name);
    p.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    CertifiedIssuer::self_signed(p, KeyPair::generate().unwrap()).unwrap()
}

/// A server certificate for localhost and 127.0.0.1 from `issuer`.
fn leaf(
    issuer: &CertifiedIssuer<'static, KeyPair>,
    expired: bool,
) -> (CertificateDer<'static>, PrivateKeyDer<'static>) {
    let mut p =
        CertificateParams::new(vec!["localhost".to_owned(), "127.0.0.1".to_owned()]).unwrap();
    p.distinguished_name.push(DnType::CommonName, "localhost");
    if expired {
        p.not_before = rcgen::date_time_ymd(2019, 1, 1);
        p.not_after = rcgen::date_time_ymd(2020, 1, 1);
    }
    let key = KeyPair::generate().unwrap();
    let cert = p.signed_by(&key, issuer).unwrap();
    let der = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()));
    (cert.der().clone(), der)
}

fn store(certs: &[&CertificateDer<'static>]) -> Arc<RootCertStore> {
    let mut s = RootCertStore::empty();
    for c in certs {
        s.add((*c).clone()).unwrap();
    }
    Arc::new(s)
}

/// Serves one TLS connection on loopback: the handshake, then an HTTP
/// answer if a request comes.
fn serve(cert: CertificateDer<'static>, key: PrivateKeyDer<'static>) -> SocketAddr {
    serve_after(cert, key, |_| true)
}

/// Like [`serve`], after a plain-text phase: `plain` plays the server's
/// part and says whether TLS follows.
fn serve_after(
    cert: CertificateDer<'static>,
    key: PrivateKeyDer<'static>,
    plain: impl FnOnce(&mut TcpStream) -> bool + Send + 'static,
) -> SocketAddr {
    let config = ServerConfig::builder_with_provider(Arc::new(crypto_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert], key)
        .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        let (mut sock, _) = listener.accept().unwrap();
        sock.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        if !plain(&mut sock) {
            return;
        }
        let mut conn = ServerConnection::new(Arc::new(config)).unwrap();
        let mut tls = rustls::Stream::new(&mut conn, &mut sock);
        let mut buf = [0u8; 1024];
        if let Ok(n) = tls.read(&mut buf) {
            if buf[..n].starts_with(b"GET ") {
                let _ = tls.write_all(
                    b"HTTP/1.1 204 No Content\r\nServer: hoplens-test\r\nConnection: close\r\n\r\n",
                );
            }
        }
    });
    addr
}

fn run(addr: SocketAddr, opts: &Options, trust: &Trust) -> Report {
    check_addr(addr, "localhost", opts, trust).unwrap()
}

#[test]
fn a_trusted_server_with_its_http_answer() {
    let ca = ca("HopLens Test CA");
    let (cert, key) = leaf(&ca, false);
    let addr = serve(cert, key);
    let trust = Trust {
        public: store(&[ca.der()]),
        system: None,
    };
    let opts = Options {
        http: Some("/".into()),
        ..Options::default()
    };
    let r = run(addr, &opts, &trust);
    assert_eq!(r.verdict, Verdict::Ok, "{r:?}");
    assert_eq!(r.public, Some(Trusted::Yes));
    assert_eq!(r.system, None);
    assert_eq!(r.version.as_deref(), Some("TLS 1.3"));
    assert!(
        r.cipher.as_deref().is_some_and(|c| c.starts_with("TLS13_")),
        "{r:?}"
    );
    assert_eq!(r.alpn, None, "the test server offers no ALPN");
    let http = r.http.as_ref().expect("an HTTP answer");
    assert_eq!(http.status, 204);
    assert_eq!(http.server.as_deref(), Some("hoplens-test"));
    assert!(r.timings.tls.is_some() && r.timings.first_byte.is_some());
    let c = &r.chain[0];
    assert_eq!(c.subject, "localhost");
    assert_eq!(c.issuer, "HopLens Test CA");
    assert!(c.covers("localhost") && c.covers("127.0.0.1") && !c.covers("example.com"));
    assert!(c.key.starts_with("EC "), "{}", c.key);
    assert_eq!(c.sha256.len(), 64);
    assert_eq!(r.root_issuer(), Some("HopLens Test CA"));
}

#[test]
fn a_ca_only_this_system_trusts() {
    let ca = ca("Example Corp Root CA");
    let (cert, key) = leaf(&ca, false);
    let addr = serve(cert, key);
    let trust = Trust {
        public: Arc::new(RootCertStore::empty()),
        system: Some(store(&[ca.der()])),
    };
    let r = run(addr, &Options::default(), &trust);
    assert_eq!(r.public, Some(Trusted::No(Problem::UnknownIssuer)));
    assert_eq!(r.system, Some(Trusted::Yes));
    assert_eq!(
        r.verdict,
        Verdict::SystemOnly {
            issuer: "Example Corp Root CA".into()
        }
    );
}

#[test]
fn an_antivirus_root_is_interception() {
    let ca = ca("Kaspersky Anti-Virus Personal Root Certificate");
    let (cert, key) = leaf(&ca, false);
    let addr = serve(cert, key);
    // Known by name even where the system store cannot be read (phones).
    let trust = Trust {
        public: Arc::new(RootCertStore::empty()),
        system: None,
    };
    let r = run(addr, &Options::default(), &trust);
    assert_eq!(
        r.verdict,
        Verdict::Intercepted {
            by: "Kaspersky".into()
        }
    );
}

#[test]
fn an_unknown_issuer_trusted_nowhere() {
    let ca = ca("Some Portal CA");
    let (cert, key) = leaf(&ca, false);
    let addr = serve(cert, key);
    let trust = Trust {
        public: store(&[]),
        system: Some(store(&[])),
    };
    let r = run(addr, &Options::default(), &trust);
    assert_eq!(
        r.verdict,
        Verdict::Untrusted {
            issuer: "Some Portal CA".into()
        }
    );
}

#[test]
fn an_expired_certificate() {
    let ca = ca("HopLens Test CA");
    let (cert, key) = leaf(&ca, true);
    let addr = serve(cert, key);
    let trust = Trust {
        public: store(&[ca.der()]),
        system: None,
    };
    let r = run(addr, &Options::default(), &trust);
    assert_eq!(r.verdict, Verdict::Expired, "{r:?}");
    assert!(r.days_left().is_some_and(|d| d < 0));
}

#[test]
fn a_certificate_for_another_name() {
    let ca = ca("HopLens Test CA");
    let (cert, key) = leaf(&ca, false);
    let addr = serve(cert, key);
    let trust = Trust {
        public: store(&[ca.der()]),
        system: None,
    };
    let opts = Options {
        sni: Some("example.com".into()),
        ..Options::default()
    };
    let r = run(addr, &opts, &trust);
    assert_eq!(r.sni, "example.com");
    assert_eq!(r.verdict, Verdict::WrongName, "{r:?}");
}

#[test]
fn a_connection_closed_during_the_handshake() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        let (sock, _) = listener.accept().unwrap();
        drop(sock);
    });
    let trust = Trust {
        public: store(&[]),
        system: None,
    };
    let r = run(addr, &Options::default(), &trust);
    assert!(matches!(r.verdict, Verdict::HandshakeFailed(_)), "{r:?}");
    assert!(r.chain.is_empty() && r.timings.tls.is_none());
}

#[test]
fn a_plain_text_server_on_a_tls_check() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        let (mut sock, _) = listener.accept().unwrap();
        let _ = sock.write_all(b"220 mx.test ESMTP\r\n");
        thread::sleep(Duration::from_millis(300));
    });
    let trust = Trust {
        public: store(&[]),
        system: None,
    };
    let r = run(addr, &Options::default(), &trust);
    assert_eq!(
        r.verdict,
        Verdict::HandshakeFailed("the server answers in plain text, not TLS".into())
    );
}

#[test]
fn nothing_listening_is_an_error() {
    let addr = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let trust = Trust {
        public: store(&[]),
        system: None,
    };
    assert!(check_addr(addr, "localhost", &Options::default(), &trust).is_err());
}

#[test]
fn http_heads() {
    let a = parse_head("HTTP/1.1 301 Moved Permanently\r\nServer: nginx\r\nDate: Thu, 17 Dec 2026 10:00:00 GMT\r\nLocation: https://www.example.com/\r\n\r\n")
        .unwrap();
    assert_eq!(a.status, 301);
    assert_eq!(a.server.as_deref(), Some("nginx"));
    assert_eq!(a.location.as_deref(), Some("https://www.example.com/"));
    assert_eq!(a.date.as_deref(), Some("Thu, 17 Dec 2026 10:00:00 GMT"));
    assert!(parse_head("SSH-2.0-OpenSSH_9.6\r\n").is_none());
}

#[test]
fn interceptors_by_name() {
    assert_eq!(interceptor("Fortinet CA, FortiGate"), Some("Fortinet"));
    assert_eq!(
        interceptor("Zscaler Intermediate Root CA (zscaler.net)"),
        Some("Zscaler")
    );
    assert_eq!(interceptor("DO_NOT_TRUST_FiddlerRoot"), Some("Fiddler"));
    assert_eq!(interceptor("Let's Encrypt R11"), None);
    assert_eq!(
        interceptor("DigiCert Global G2 TLS RSA SHA256 2020 CA1"),
        None
    );
}

#[test]
fn dates() {
    assert_eq!(date(0), "1970-01-01");
    assert_eq!(date(951_782_400), "2000-02-29");
    assert_eq!(date(1_798_070_400), "2026-12-24");
}

/// One line from a client, byte by byte so that none of the TLS after it
/// is read.
fn read_line(sock: &mut TcpStream) -> String {
    let mut line = Vec::new();
    let mut b = [0u8; 1];
    while matches!(sock.read(&mut b), Ok(1)) && b[0] != b'\n' {
        line.push(b[0]);
    }
    String::from_utf8_lossy(&line).trim_end().to_owned()
}

/// A line protocol's server: the greeting, then for each command expected
/// its answer. TLS follows when the client sends every command.
fn chat(
    greeting: &'static str,
    script: &'static [(&'static str, &'static str)],
) -> impl FnOnce(&mut TcpStream) -> bool + Send + 'static {
    move |sock| {
        sock.write_all(greeting.as_bytes()).unwrap();
        for (expect, answer) in script {
            let line = read_line(sock);
            assert!(
                line.starts_with(expect),
                "expected {expect:?}, got {line:?}"
            );
            sock.write_all(answer.as_bytes()).unwrap();
        }
        true
    }
}

/// A trusted server behind `plain`, checked with `protocol`.
fn starttls(
    protocol: StartTls,
    plain: impl FnOnce(&mut TcpStream) -> bool + Send + 'static,
) -> Report {
    let ca = ca("HopLens Test CA");
    let (cert, key) = leaf(&ca, false);
    let addr = serve_after(cert, key, plain);
    let trust = Trust {
        public: store(&[ca.der()]),
        system: None,
    };
    let opts = Options {
        starttls: Some(protocol),
        timeout: Duration::from_secs(2),
        // Never sent after STARTTLS.
        http: Some("/".into()),
        ..Options::default()
    };
    run(addr, &opts, &trust)
}

fn banner(r: &Report) -> Option<&str> {
    r.starttls.as_ref()?.banner.as_deref()
}

#[test]
fn smtp_starttls() {
    let r = starttls(
        StartTls::Smtp,
        chat(
            "220-mx.test ESMTP Postfix\r\n220 no UCE\r\n",
            &[
                (
                    "EHLO [127.0.0.1]",
                    "250-mx.test\r\n250-PIPELINING\r\n250-SIZE 10240000\r\n250 STARTTLS\r\n",
                ),
                ("STARTTLS", "220 2.0.0 Ready to start TLS\r\n"),
            ],
        ),
    );
    assert_eq!(r.verdict, Verdict::Ok, "{r:?}");
    assert_eq!(r.starttls.as_ref().unwrap().protocol, StartTls::Smtp);
    assert_eq!(banner(&r), Some("mx.test ESMTP Postfix"));
    assert_eq!(r.version.as_deref(), Some("TLS 1.3"));
    assert!(r.timings.starttls.is_some() && r.timings.tls.is_some());
    assert!(r.http.is_none() && r.alpn.is_none(), "{r:?}");
}

#[test]
fn smtp_starttls_masked_by_a_firewall() {
    let r = starttls(
        StartTls::Smtp,
        chat(
            "220 ****************************\r\n",
            &[
                ("EHLO", "250-mx.test\r\n250-8BITMIME\r\n250 XXXXXXXA\r\n"),
                ("STARTTLS", "500 5.5.1 command not recognized\r\n"),
            ],
        ),
    );
    assert_eq!(
        r.verdict,
        Verdict::StartTlsStripped(
            "the EHLO answer lists XXXXXXXA where STARTTLS should be, and STARTTLS gets 500 5.5.1 command not recognized".into()
        )
    );
    assert!(r.summary().contains("inspect esmtp"), "{}", r.summary());
    assert!(r.chain.is_empty() && r.timings.tls.is_none());
}

#[test]
fn smtp_without_starttls() {
    let r = starttls(
        StartTls::Smtp,
        chat(
            "220 mx.test ESMTP\r\n",
            &[
                ("EHLO", "250-mx.test\r\n250 8BITMIME\r\n"),
                ("STARTTLS", "502 5.5.1 unrecognized command\r\n"),
            ],
        ),
    );
    assert_eq!(
        r.verdict,
        Verdict::StartTlsRefused(
            "the server does not offer STARTTLS (502 5.5.1 unrecognized command)".into()
        )
    );
    assert_eq!(
        r.summary(),
        "SMTP without TLS: the server does not offer STARTTLS (502 5.5.1 unrecognized command)"
    );
    assert_eq!(r.verdict.id(), "starttls_refused");
}

#[test]
fn imap_starttls() {
    let r = starttls(
        StartTls::Imap,
        chat(
            "* OK [CAPABILITY IMAP4rev1 STARTTLS LOGINDISABLED] Dovecot ready.\r\n",
            &[("a2 STARTTLS", "a2 OK Begin TLS negotiation now.\r\n")],
        ),
    );
    assert_eq!(r.verdict, Verdict::Ok, "{r:?}");
    assert_eq!(banner(&r), Some("Dovecot ready."));
}

#[test]
fn imap_without_starttls() {
    let r = starttls(
        StartTls::Imap,
        chat(
            "* OK IMAP server ready\r\n",
            &[
                (
                    "a1 CAPABILITY",
                    "* CAPABILITY IMAP4rev1 AUTH=PLAIN\r\na1 OK done\r\n",
                ),
                ("a2 STARTTLS", "a2 BAD unknown command\r\n"),
            ],
        ),
    );
    assert_eq!(
        r.verdict,
        Verdict::StartTlsRefused("the server does not offer STARTTLS (BAD unknown command)".into())
    );
    assert_eq!(banner(&r), Some("IMAP server ready"));
}

#[test]
fn pop3_and_ftp_starttls() {
    let pop = starttls(
        StartTls::Pop3,
        chat("+OK POP3 ready\r\n", &[("STLS", "+OK Begin TLS\r\n")]),
    );
    assert_eq!(pop.verdict, Verdict::Ok, "{pop:?}");
    assert_eq!(banner(&pop), Some("POP3 ready"));
    let ftp = starttls(
        StartTls::Ftp,
        chat(
            "220-Welcome to the test FTP\r\n more text\r\n220 (vsFTPd 3.0.5)\r\n",
            &[("AUTH TLS", "234 Proceed with negotiation.\r\n")],
        ),
    );
    assert_eq!(ftp.verdict, Verdict::Ok, "{ftp:?}");
    assert_eq!(banner(&ftp), Some("Welcome to the test FTP"));
}

/// An LDAP server: the StartTLS request, then `answer`.
fn ldap_server(answer: &'static [u8]) -> impl FnOnce(&mut TcpStream) -> bool + Send + 'static {
    move |sock| {
        let mut request = vec![0u8; starttls::LDAP_STARTTLS.len()];
        sock.read_exact(&mut request).unwrap();
        assert_eq!(request, starttls::LDAP_STARTTLS);
        sock.write_all(answer).unwrap();
        true
    }
}

#[test]
fn ldap_starttls() {
    let ok = starttls(
        StartTls::Ldap,
        ldap_server(b"\x30\x0c\x02\x01\x01\x78\x07\x0a\x01\x00\x04\x00\x04\x00"),
    );
    assert_eq!(ok.verdict, Verdict::Ok, "{ok:?}");
    assert_eq!(banner(&ok), None);
    let refused = starttls(
        StartTls::Ldap,
        ldap_server(b"\x30\x13\x02\x01\x01\x78\x0e\x0a\x01\x02\x04\x00\x04\x07no TLS!"),
    );
    assert_eq!(
        refused.verdict,
        Verdict::StartTlsRefused(
            "the server does not support StartTLS (result 2, protocolError: no TLS!)".into()
        )
    );
}

#[test]
fn postgres_starttls() {
    let server = |answer: u8| {
        move |sock: &mut TcpStream| {
            let mut request = [0u8; 8];
            sock.read_exact(&mut request).unwrap();
            assert_eq!(request, starttls::PG_SSL_REQUEST);
            sock.write_all(&[answer]).unwrap();
            answer == b'S'
        }
    };
    let ok = starttls(StartTls::Postgres, server(b'S'));
    assert_eq!(ok.verdict, Verdict::Ok, "{ok:?}");
    let off = starttls(StartTls::Postgres, server(b'N'));
    assert!(
        matches!(off.verdict, Verdict::StartTlsRefused(_)),
        "{off:?}"
    );
    assert!(off.summary().starts_with("PostgreSQL without TLS: "));
}

#[test]
fn starttls_to_another_protocol() {
    let ssh = starttls(StartTls::Smtp, |sock: &mut TcpStream| {
        sock.write_all(b"SSH-2.0-OpenSSH_9.6\r\n").unwrap();
        false
    });
    assert_eq!(
        ssh.verdict,
        Verdict::StartTlsFailed("not an SMTP server: it said \"SSH-2.0-OpenSSH_9.6\"".into())
    );
    assert_eq!(
        ssh.summary(),
        "STARTTLS failed: not an SMTP server: it said \"SSH-2.0-OpenSSH_9.6\""
    );
}

#[test]
fn a_silent_server_times_out() {
    let ca = ca("HopLens Test CA");
    let (cert, key) = leaf(&ca, false);
    let addr = serve_after(cert, key, |_| {
        thread::sleep(Duration::from_millis(800));
        false
    });
    let trust = Trust {
        public: store(&[ca.der()]),
        system: None,
    };
    let opts = Options {
        starttls: Some(StartTls::Smtp),
        timeout: Duration::from_millis(200),
        ..Options::default()
    };
    let r = run(addr, &opts, &trust);
    assert_eq!(
        r.verdict,
        Verdict::StartTlsFailed("no SMTP greeting: timed out".into())
    );
}

/// A real site: publicly trusted, with an HTTP answer.
#[test]
fn live_example_com() {
    if std::env::var("HOPLENS_LIVE").as_deref() != Ok("1") {
        eprintln!("skipping: set HOPLENS_LIVE=1 to query the real internet");
        return;
    }
    let opts = Options {
        http: Some("/".into()),
        ..Options::default()
    };
    let r = check("example.com", 443, &opts).unwrap();
    assert_eq!(r.public, Some(Trusted::Yes), "{r:?}");
    assert!(
        matches!(r.verdict, Verdict::Ok | Verdict::ExpiresSoon { .. }),
        "{r:?}"
    );
    assert!(r.timings.dns.is_some() && r.http.is_some(), "{r:?}");
}

/// A real mail server's submission port: STARTTLS, then a public
/// certificate.
#[test]
fn live_smtp_starttls() {
    if std::env::var("HOPLENS_LIVE").as_deref() != Ok("1") {
        eprintln!("skipping: set HOPLENS_LIVE=1 to query the real internet");
        return;
    }
    let opts = Options {
        starttls: Some(StartTls::Smtp),
        ..Options::default()
    };
    let r = check("smtp.gmail.com", 587, &opts).unwrap();
    assert!(
        matches!(r.verdict, Verdict::Ok | Verdict::ExpiresSoon { .. }),
        "{r:?}"
    );
    assert!(banner(&r).is_some_and(|b| b.contains("ESMTP")), "{r:?}");
}
