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
    serve_stapled(cert, key, Vec::new(), plain)
}

/// Like [`serve_after`], stapling `ocsp` to the handshake when not empty.
fn serve_stapled(
    cert: CertificateDer<'static>,
    key: PrivateKeyDer<'static>,
    ocsp: Vec<u8>,
    plain: impl FnOnce(&mut TcpStream) -> bool + Send + 'static,
) -> SocketAddr {
    let config = ServerConfig::builder_with_provider(Arc::new(crypto_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert_with_ocsp(vec![cert], key, ocsp)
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
        device: None,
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
        device: None,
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

/// A phone's own verifier (the app passes the platform's) stands in for
/// this system's store: a CA it knows reads as trusted by this device only,
/// one it does not as not trusted, and its answer wins over the store's.
#[test]
fn the_device_own_verifier() {
    let other = ca("Some Other Root CA");
    let ca = ca("Example Corp Root CA");
    let (cert, key) = leaf(&ca, false);
    let addr = serve(cert, key);
    let device = |roots: &[&CertificateDer<'static>]| -> Arc<dyn ServerCertVerifier> {
        rustls::client::WebPkiServerVerifier::builder_with_provider(
            store(roots),
            Arc::new(crate::crypto_provider()),
        )
        .build()
        .unwrap()
    };
    let knows = Trust {
        public: Arc::new(RootCertStore::empty()),
        system: None,
        device: Some(device(&[ca.der()])),
    };
    let r = run(addr, &Options::default(), &knows);
    assert_eq!(r.system, Some(Trusted::Yes));
    assert_eq!(
        r.verdict,
        Verdict::SystemOnly {
            issuer: "Example Corp Root CA".into()
        }
    );
    let (cert, key) = leaf(&ca, false);
    let addr = serve(cert, key);
    let unknown = Trust {
        public: Arc::new(RootCertStore::empty()),
        // The store would trust it; the device's verifier is asked instead.
        system: Some(store(&[ca.der()])),
        device: Some(device(&[other.der()])),
    };
    let r = run(addr, &Options::default(), &unknown);
    assert_eq!(r.system, Some(Trusted::No(Problem::UnknownIssuer)));
    assert!(matches!(r.verdict, Verdict::Untrusted { .. }), "{r:?}");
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
        device: None,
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
        device: None,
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
        device: None,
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
        device: None,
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
        device: None,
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
        device: None,
    };
    let r = run(addr, &Options::default(), &trust);
    assert_eq!(
        r.verdict,
        Verdict::HandshakeFailed("the server answers in plain text, not TLS".into())
    );
}

#[test]
fn plain_text_is_told_apart() {
    assert!(Verdict::HandshakeFailed(PLAIN_TEXT.into()).is_plain_text());
    assert!(!Verdict::HandshakeFailed("no answer to the handshake".into()).is_plain_text());
    assert!(!Verdict::Ok.is_plain_text());
}

#[test]
fn targets_and_urls() {
    let t = |s: &str| Target::parse(s);
    let at = |host: &str, port, mode| {
        Ok(Target {
            host: host.into(),
            port,
            mode,
        })
    };
    assert_eq!(t("example.com"), at("example.com", 443, None));
    assert_eq!(
        t(" mail.example.com:993 "),
        at("mail.example.com", 993, None)
    );
    assert_eq!(t("[2001:db8::1]:8443"), at("2001:db8::1", 8443, None));
    assert_eq!(t("2001:db8::1"), at("2001:db8::1", 443, None));
    assert_eq!(
        t("https://example.com/a/b?c=1#frag"),
        at("example.com", 443, Some(Mode::Web("/a/b?c=1".into())))
    );
    assert_eq!(
        t("https://example.com:8443"),
        at("example.com", 8443, Some(Mode::Web("/".into())))
    );
    assert_eq!(
        t("SMTP://mx.example.com:587"),
        at("mx.example.com", 587, Some(Mode::StartTls(StartTls::Smtp)))
    );
    assert_eq!(
        t("ldap://cn=admin:secret@dc1/dc=corp,dc=example"),
        at("dc1", 389, Some(Mode::StartTls(StartTls::Ldap))),
        "the credentials are dropped"
    );
    assert_eq!(
        t("postgresql://app:pw@[2001:db8::5]/orders?sslmode=require"),
        at(
            "2001:db8::5",
            5432,
            Some(Mode::StartTls(StartTls::Postgres))
        )
    );
    assert_eq!(
        t("imaps://[2001:db8::1]"),
        at("2001:db8::1", 993, Some(Mode::Direct))
    );
    let e = t("gopher://example.com").unwrap_err();
    assert!(
        e.starts_with("gopher://: not a scheme hoplens checks (https, smtp, smtps"),
        "{e}"
    );
    assert!(t("http://example.com").is_err());
    assert!(t("example.com:0").is_err());
    assert!(t("example.com:https").is_err());
    assert_eq!(t(""), Err("Enter a host name or an address".into()));
    // A bare IPv6 address takes the scheme's port; brackets with one keep it.
    assert_eq!(
        t("ldaps://2001:db8::7"),
        at("2001:db8::7", 636, Some(Mode::Direct))
    );
    assert_eq!(
        t("ldaps://[2001:db8::7]:3269"),
        at("2001:db8::7", 3269, Some(Mode::Direct))
    );
}

#[test]
fn options_follow_the_port_or_the_scheme() {
    let opts = |s: &str| {
        Target::parse(s)
            .unwrap()
            .options(Duration::from_secs(5), IpVersion::Any)
    };
    let web = opts("example.com");
    assert_eq!((web.http.as_deref(), web.starttls), (Some("/"), None));
    let mail = opts("mail.example.com:587");
    assert_eq!((mail.http, mail.starttls), (None, Some(StartTls::Smtp)));
    let imaps = opts("mail.example.com:993");
    assert_eq!((imaps.http, imaps.starttls), (None, None));
    // A URL is HTTPS from the first byte, whatever its port.
    let url = opts("https://example.com:25/x");
    assert_eq!((url.http.as_deref(), url.starttls), (Some("/x"), None));
    // The scheme decides, not the port.
    let smtps = opts("smtps://mx.example.com:587");
    assert_eq!((smtps.http, smtps.starttls), (None, None));
    let xmpp = opts("chat.example.com:5222");
    assert_eq!(xmpp.starttls, Some(StartTls::Xmpp));
}

#[test]
fn a_plain_web_server_says_who_it_is() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let asked = thread::spawn(move || {
        let (mut sock, _) = listener.accept().unwrap();
        let mut request = Vec::new();
        let mut buf = [0u8; 512];
        while !request.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = sock.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            request.extend_from_slice(&buf[..n]);
        }
        sock.write_all(b"HTTP/1.1 302 Found\r\nServer: lighttpd/1.4.76\r\nLocation: /login\r\nContent-Length: 0\r\n\r\n")
            .unwrap();
        String::from_utf8(request).unwrap()
    });
    let a = http_get(addr, "192.0.2.1", "/", Duration::from_secs(2)).unwrap();
    assert_eq!(a.status, 302);
    assert_eq!(a.server.as_deref(), Some("lighttpd/1.4.76"));
    assert_eq!(a.location.as_deref(), Some("/login"));
    let request = asked.join().unwrap();
    assert!(request.starts_with("GET / HTTP/1.1\r\n"), "{request}");
    assert!(
        request.contains(&format!("Host: 192.0.2.1:{}\r\n", addr.port())),
        "{request}"
    );
}

#[test]
fn host_headers() {
    assert_eq!(host_header("example.com", 443, 443), "example.com");
    assert_eq!(host_header("example.com", 8443, 443), "example.com:8443");
    assert_eq!(host_header("2001:db8::1", 80, 80), "[2001:db8::1]");
    assert_eq!(host_header("2001:db8::1", 8080, 80), "[2001:db8::1]:8080");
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
        device: None,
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
        device: None,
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
        device: None,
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

/// A trusted server stapling `ocsp`.
fn stapled(ocsp: Vec<u8>) -> Report {
    let ca = ca("HopLens Test CA");
    let (cert, key) = leaf(&ca, false);
    let addr = serve_stapled(cert, key, ocsp, |_| true);
    let trust = Trust {
        public: store(&[ca.der()]),
        system: None,
        device: None,
    };
    run(addr, &Options::default(), &trust)
}

#[test]
fn a_stapled_ocsp_answer() {
    use crate::ocsp::build::{el, response};
    let good = stapled(response(&el(0x80, &[])));
    assert_eq!(good.verdict, Verdict::Ok, "{good:?}");
    let o = good.ocsp.unwrap();
    assert_eq!(o.status, OcspStatus::Good);
    assert_eq!(date(o.next_update.unwrap()), "2026-12-24");
    let revoked = stapled(response(&el(0xa1, &el(0x18, b"20261201120000Z"))));
    let at = crate::der::generalized_time(b"20261201120000Z");
    assert_eq!(revoked.verdict, Verdict::Revoked(at));
    assert_eq!(revoked.verdict.id(), "revoked");
    assert_eq!(
        revoked.summary(),
        "revoked: the OCSP answer the server staples says its certificate was revoked on 2026-12-01"
    );
    let none = stapled(Vec::new());
    assert!(none.ocsp.is_none());
}

/// An SCT list as the extension carries it: two timestamps from logs whose
/// IDs are all 7s and all 9s.
fn sct_extension() -> rcgen::CustomExtension {
    let sct = |log: u8, ms: u64| {
        let mut b = vec![0u8];
        b.extend([log; 32]);
        b.extend(ms.to_be_bytes());
        b.extend([0, 0]); // no extensions
        b.extend([4, 3, 0, 2, 0xde, 0xad]); // SHA-256 / ECDSA, a 2-byte "signature"
        b
    };
    let mut list = Vec::new();
    for s in [sct(7, 1_797_500_000_000), sct(9, 1_797_500_001_000)] {
        list.extend((s.len() as u16).to_be_bytes());
        list.extend(s);
    }
    let mut tls = (list.len() as u16).to_be_bytes().to_vec();
    tls.extend(list);
    let content = crate::ocsp::build::el(0x04, &tls);
    rcgen::CustomExtension::from_oid_content(&[1, 3, 6, 1, 4, 1, 11129, 2, 4, 2], content)
}

#[test]
fn embedded_transparency_timestamps() {
    let ca = ca("HopLens Test CA");
    let mut p =
        CertificateParams::new(vec!["localhost".to_owned(), "127.0.0.1".to_owned()]).unwrap();
    p.custom_extensions.push(sct_extension());
    let key = KeyPair::generate().unwrap();
    let cert = p.signed_by(&key, &ca).unwrap();
    let info = CertInfo::parse(cert.der()).unwrap();
    assert_eq!(
        info.scts,
        [
            Sct {
                log_id: crate::der::base64(&[7; 32]),
                timestamp: 1_797_500_000,
            },
            Sct {
                log_id: crate::der::base64(&[9; 32]),
                timestamp: 1_797_500_001,
            },
        ]
    );
    let (plain, _) = leaf(&ca, false);
    assert!(CertInfo::parse(&plain).unwrap().scts.is_empty());
}

/// Bytes from a client until `done` holds for them.
fn read_until(sock: &mut TcpStream, done: impl Fn(&str) -> bool) -> String {
    let mut got = Vec::new();
    let mut buf = [0u8; 512];
    while !done(&String::from_utf8_lossy(&got)) {
        match sock.read(&mut buf) {
            Ok(n) if n > 0 => got.extend_from_slice(&buf[..n]),
            _ => break,
        }
    }
    String::from_utf8_lossy(&got).into_owned()
}

const XMPP_HEADER: &str = "<?xml version='1.0'?><stream:stream from='localhost' id='s1' version='1.0' xmlns='jabber:client' xmlns:stream='http://etherx.jabber.org/streams'>";

/// An XMPP server: the stream header, then `features`, then `answer` to
/// the client's starttls.
fn xmpp_server(
    features: &'static str,
    answer: &'static str,
) -> impl FnOnce(&mut TcpStream) -> bool + Send + 'static {
    move |sock| {
        let open = read_until(sock, |t| t.contains("<stream:stream") && t.ends_with('>'));
        assert!(
            open.contains("to='localhost'") && open.contains("xmlns='jabber:client'"),
            "{open}"
        );
        sock.write_all(XMPP_HEADER.as_bytes()).unwrap();
        sock.write_all(features.as_bytes()).unwrap();
        if answer.is_empty() {
            return false;
        }
        let ask = read_until(sock, |t| t.contains("/>"));
        assert!(
            ask.contains("<starttls xmlns='urn:ietf:params:xml:ns:xmpp-tls'/>"),
            "{ask}"
        );
        sock.write_all(answer.as_bytes()).unwrap();
        answer.contains("<proceed")
    }
}

#[test]
fn xmpp_starttls() {
    let ok = starttls(
        StartTls::Xmpp,
        xmpp_server(
            "<stream:features><starttls xmlns='urn:ietf:params:xml:ns:xmpp-tls'><required/></starttls></stream:features>",
            "<proceed xmlns='urn:ietf:params:xml:ns:xmpp-tls'/>",
        ),
    );
    assert_eq!(ok.verdict, Verdict::Ok, "{ok:?}");
    assert_eq!(ok.version.as_deref(), Some("TLS 1.3"));
    let unknown = starttls(
        StartTls::Xmpp,
        xmpp_server(
            "<stream:error><host-unknown xmlns='urn:ietf:params:xml:ns:xmpp-streams'/></stream:error></stream:stream>",
            "",
        ),
    );
    assert_eq!(
        unknown.verdict,
        Verdict::StartTlsRefused(
            "the server ends the stream for localhost with host-unknown".into()
        )
    );
    let without = starttls(
        StartTls::Xmpp,
        xmpp_server(
            "<stream:features><mechanisms xmlns='urn:ietf:params:xml:ns:xmpp-sasl'><mechanism>PLAIN</mechanism></mechanisms></stream:features>",
            "<failure xmlns='urn:ietf:params:xml:ns:xmpp-tls'/></stream:stream>",
        ),
    );
    assert_eq!(
        without.verdict,
        Verdict::StartTlsRefused(
            "the server does not offer STARTTLS (no starttls among its stream features)".into()
        )
    );
}

/// A MySQL server's greeting with `caps`, or the ERR packet `error`.
fn mysql_server(
    caps: u32,
    error: &'static [u8],
) -> impl FnOnce(&mut TcpStream) -> bool + Send + 'static {
    move |sock| {
        let mut p = Vec::new();
        if error.is_empty() {
            p.push(0x0a);
            p.extend(b"8.4.3\0");
            p.extend(42u32.to_le_bytes());
            p.extend([b'a'; 8]);
            p.push(0);
            p.extend(((caps & 0xffff) as u16).to_le_bytes());
            p.push(0xff);
            p.extend(2u16.to_le_bytes());
            p.extend(((caps >> 16) as u16).to_le_bytes());
            p.push(21);
            p.extend([0; 10]);
            p.extend([b'b'; 12]);
            p.push(0);
            p.extend(b"caching_sha2_password\0");
        } else {
            p.extend(error);
        }
        let mut packet = vec![p.len() as u8, 0, 0, 0];
        packet.extend(p);
        sock.write_all(&packet).unwrap();
        if !error.is_empty() || caps & 0x800 == 0 {
            return false;
        }
        let mut request = [0u8; 36];
        sock.read_exact(&mut request).unwrap();
        assert_eq!(
            &request[..4],
            &[32, 0, 0, 1],
            "a 32-byte packet, sequence 1"
        );
        let theirs = u32::from_le_bytes(request[4..8].try_into().unwrap());
        assert_ne!(theirs & 0x800, 0, "the SSL capability");
        true
    }
}

#[test]
fn mysql_starttls() {
    let caps = 0x200 | 0x800 | 0x8000 | 0x8_0000;
    let ok = starttls(StartTls::Mysql, mysql_server(caps, b""));
    assert_eq!(ok.verdict, Verdict::Ok, "{ok:?}");
    assert_eq!(banner(&ok), Some("8.4.3"));
    let off = starttls(StartTls::Mysql, mysql_server(caps & !0x800, b""));
    assert_eq!(
        off.verdict,
        Verdict::StartTlsRefused(
            "the server does not accept TLS (its capabilities have no SSL: TLS is off)".into()
        )
    );
    assert!(off.summary().starts_with("MySQL without TLS: "));
    let host = starttls(
        StartTls::Mysql,
        mysql_server(
            0,
            b"\xff\x6a\x04Host '127.0.0.1' is not allowed to connect to this MySQL server",
        ),
    );
    assert_eq!(
        host.verdict,
        Verdict::StartTlsRefused(
            "the server refuses the connection: 1130 Host '127.0.0.1' is not allowed to connect to this MySQL server".into()
        )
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

/// A rustls server for every connection that comes: TLS 1.2 and 1.3 with
/// ring's suites for an ECDSA certificate.
fn serve_many(server_order: bool) -> SocketAddr {
    let ca = ca("HopLens Test CA");
    let (cert, key) = leaf(&ca, false);
    let mut config = ServerConfig::builder_with_provider(Arc::new(crypto_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert], key)
        .unwrap();
    config.ignore_client_order = server_order;
    let config = Arc::new(config);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        for sock in listener.incoming().flatten() {
            let config = Arc::clone(&config);
            thread::spawn(move || {
                let mut sock = sock;
                sock.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
                let mut conn = ServerConnection::new(config).unwrap();
                while conn.complete_io(&mut sock).is_ok() && conn.is_handshaking() {}
            });
        }
    });
    addr
}

fn names(v: &VersionAnswer) -> Vec<&str> {
    v.suites.iter().map(|s| s.name).collect()
}

fn version(a: &Accepts, p: Protocol) -> &VersionAnswer {
    a.versions.iter().find(|v| v.protocol == p).unwrap()
}

#[test]
fn versions_and_suites_of_a_modern_server() {
    let opts = Options {
        timeout: Duration::from_secs(2),
        ..Options::default()
    };
    let a = accepts_addr(serve_many(false), "localhost", &opts).unwrap();
    assert_eq!(a.versions.len(), 5);
    let v13 = version(&a, Protocol::Tls13);
    assert_eq!(
        names(v13),
        [
            "TLS13_AES_128_GCM_SHA256",
            "TLS13_AES_256_GCM_SHA384",
            "TLS13_CHACHA20_POLY1305_SHA256"
        ],
        "{a:?}"
    );
    // rustls follows the client's order by default.
    assert_eq!(v13.server_order, Some(false));
    let v12 = version(&a, Protocol::Tls12);
    assert_eq!(v12.suites.len(), 3, "{a:?}");
    assert!(v12
        .suites
        .iter()
        .all(|s| s.name.starts_with("TLS_ECDHE_ECDSA_") && s.strength == Strength::Strong));
    for old in [Protocol::Tls11, Protocol::Tls10, Protocol::Ssl3] {
        let v = version(&a, old);
        assert!(!v.accepted(), "{v:?}");
        assert!(v.note.is_some(), "{v:?}");
    }
    assert_eq!(a.grade(), Grade::Good);
    assert_eq!(
        a.summary(),
        "accepts TLS 1.2 and TLS 1.3, with 6 cipher suites, all with forward secrecy"
    );
    assert!(a.hellos >= 12, "{}", a.hellos);

    // TLS 1.3's groups: ring's three, none post-quantum; the one it takes
    // from all of them is one of these.
    let names: Vec<&str> = a.groups.accepted.iter().map(|g| g.name).collect();
    assert_eq!(
        names,
        ["x25519", "secp256r1", "secp384r1"],
        "{:?}",
        a.groups
    );
    let preferred = a.groups.preferred.expect("a preferred group");
    assert!(a.groups.accepted.contains(&preferred));
    assert!(!a.groups.post_quantum());
    assert!(
        a.groups.summary().ends_with(": none post-quantum"),
        "{}",
        a.groups.summary()
    );

    let a = accepts_addr(serve_many(true), "localhost", &opts).unwrap();
    assert_eq!(
        version(&a, Protocol::Tls13).server_order,
        Some(true),
        "{a:?}"
    );
}

/// A TLS 1.3 server that takes `groups` (its preference first): a
/// HelloRetryRequest naming the first of them the client offers.
fn serve_groups(groups: &'static [u16]) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        for sock in listener.incoming().flatten() {
            thread::spawn(move || {
                let mut sock = sock;
                let mut head = [0u8; 5];
                if sock.read_exact(&mut head).is_err() {
                    return;
                }
                let mut b = vec![0u8; u16::from_be_bytes([head[3], head[4]]) as usize];
                sock.read_exact(&mut b).unwrap();
                // The offered groups, from supported_groups.
                let mut offered = Vec::new();
                let mut p = 4 + 2 + 32;
                p += 1 + b[p] as usize;
                p += 2 + u16::from_be_bytes([b[p], b[p + 1]]) as usize;
                p += 1 + b[p] as usize + 2;
                while p + 4 <= b.len() {
                    let kind = u16::from_be_bytes([b[p], b[p + 1]]);
                    let len = u16::from_be_bytes([b[p + 2], b[p + 3]]) as usize;
                    if kind == 0x000a {
                        offered = b[p + 6..p + 4 + len]
                            .chunks(2)
                            .map(|c| u16::from_be_bytes([c[0], c[1]]))
                            .collect();
                    }
                    p += 4 + len;
                }
                let Some(&group) = groups.iter().find(|g| offered.contains(g)) else {
                    let _ = sock.write_all(&[21, 3, 3, 0, 2, 2, 40]);
                    return;
                };
                let mut body = vec![3, 3];
                body.extend([0xcfu8; 32]);
                body.push(0);
                body.extend([0x13, 0x01, 0]);
                let mut ext = vec![0, 0x2b, 0, 2, 3, 4, 0, 0x33, 0, 2];
                ext.extend(group.to_be_bytes());
                body.extend((ext.len() as u16).to_be_bytes());
                body.extend(ext);
                let mut hs = vec![2, 0, 0, body.len() as u8];
                hs.extend(body);
                let mut rec = vec![22, 3, 3];
                rec.extend((hs.len() as u16).to_be_bytes());
                rec.extend(hs);
                let _ = sock.write_all(&rec);
            });
        }
    });
    addr
}

#[test]
fn post_quantum_groups() {
    let opts = Options {
        timeout: Duration::from_secs(2),
        ..Options::default()
    };
    let a = accepts_addr(serve_groups(&[0x11ec, 0x001d]), "localhost", &opts).unwrap();
    let g = &a.groups;
    assert_eq!(
        g.accepted.iter().map(|g| g.name).collect::<Vec<_>>(),
        ["X25519MLKEM768", "x25519"]
    );
    assert!(g.post_quantum());
    assert_eq!(g.preferred.map(|g| g.id), Some(0x11ec));
    assert_eq!(
        g.summary(),
        "X25519MLKEM768 (post-quantum, preferred) and x25519"
    );
}

/// What a ClientHello asks: its version (supported_versions for TLS 1.3)
/// and suites.
fn read_hello(sock: &mut TcpStream) -> Option<(u16, Vec<u16>)> {
    let mut head = [0u8; 5];
    sock.read_exact(&mut head).ok()?;
    let mut b = vec![0u8; u16::from_be_bytes([head[3], head[4]]) as usize];
    sock.read_exact(&mut b).ok()?;
    let mut version = u16::from_be_bytes([b[4], b[5]]);
    let mut p = 4 + 2 + 32;
    p += 1 + b[p] as usize;
    let n = u16::from_be_bytes([b[p], b[p + 1]]) as usize;
    let suites = b[p + 2..p + 2 + n]
        .chunks(2)
        .map(|c| u16::from_be_bytes([c[0], c[1]]))
        .collect();
    p += 2 + n;
    p += 1 + b[p] as usize;
    if p + 2 <= b.len() {
        p += 2;
        while p + 4 <= b.len() {
            let kind = u16::from_be_bytes([b[p], b[p + 1]]);
            let len = u16::from_be_bytes([b[p + 2], b[p + 3]]) as usize;
            if kind == 0x002b {
                version = u16::from_be_bytes([b[p + 5], b[p + 6]]);
            }
            p += 4 + len;
        }
    }
    Some((version, suites))
}

/// An old server's ServerHello.
fn server_hello_record(version: u16, suite: u16) -> Vec<u8> {
    let mut b = version.to_be_bytes().to_vec();
    b.extend([9u8; 32]);
    b.push(0);
    b.extend(suite.to_be_bytes());
    b.push(0);
    let mut hs = vec![2, 0, 0, b.len() as u8];
    hs.extend(b);
    let mut rec = vec![22, 3, version as u8];
    rec.extend((hs.len() as u16).to_be_bytes());
    rec.extend(hs);
    rec
}

/// A server of long ago: TLS 1.0 and 1.2, 3DES and the RSA key exchange,
/// its own order; TLS 1.1 gets a TLS 1.0 answer, SSL 3.0 a closed
/// connection, TLS 1.3 a protocol_version alert.
fn serve_old() -> SocketAddr {
    const PREFERS: [u16; 3] = [0xc030, 0x002f, 0x000a];
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        for sock in listener.incoming().flatten() {
            thread::spawn(move || {
                let mut sock = sock;
                let Some((version, suites)) = read_hello(&mut sock) else {
                    return;
                };
                let answer = match version {
                    0x0301..=0x0303 => {
                        let version = if version == 0x0302 { 0x0301 } else { version };
                        match PREFERS.iter().find(|s| suites.contains(s)) {
                            Some(&s) => server_hello_record(version, s),
                            None => vec![21, 3, 1, 0, 2, 2, 40],
                        }
                    }
                    0x0304 => vec![21, 3, 3, 0, 2, 2, 70],
                    _ => return,
                };
                let _ = sock.write_all(&answer);
            });
        }
    });
    addr
}

#[test]
fn versions_and_suites_of_an_old_server() {
    let opts = Options {
        timeout: Duration::from_secs(2),
        ..Options::default()
    };
    let a = accepts_addr(serve_old(), "localhost", &opts).unwrap();
    let v12 = version(&a, Protocol::Tls12);
    assert_eq!(
        names(v12),
        [
            "TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384",
            "TLS_RSA_WITH_AES_128_CBC_SHA",
            "TLS_RSA_WITH_3DES_EDE_CBC_SHA"
        ]
    );
    assert_eq!(v12.server_order, Some(true));
    assert_eq!(
        v12.suites[2].note(),
        Some("3DES, 64-bit blocks"),
        "{:?}",
        v12.suites
    );
    assert!(version(&a, Protocol::Tls10).accepted());
    let v11 = version(&a, Protocol::Tls11);
    assert_eq!(v11.note.as_deref(), Some("answers with TLS 1.0"));
    assert_eq!(
        version(&a, Protocol::Tls13).note.as_deref(),
        Some("refused: protocol_version")
    );
    assert_eq!(version(&a, Protocol::Ssl3).note.as_deref(), Some("closed"));
    assert!(a.groups.accepted.is_empty());
    assert_eq!(a.groups.summary(), "TLS 1.3 is not accepted");
    assert_eq!(a.grade(), Grade::Weak);
    assert_eq!(
        a.summary(),
        "accepts TLS 1.0 and TLS 1.2; TLS 1.0 is deprecated (RFC 8996); weak ciphers: 3DES; \
         1 cipher suite without forward secrecy; no TLS 1.3"
    );
}

#[test]
fn versions_behind_a_refused_starttls() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        for sock in listener.incoming().flatten() {
            thread::spawn(move || {
                let mut sock = sock;
                let _ = chat(
                    "220 mx.test ESMTP\r\n",
                    &[("EHLO", "250 mx.test\r\n"), ("STARTTLS", "502 no\r\n")],
                )(&mut sock);
            });
        }
    });
    let opts = Options {
        timeout: Duration::from_secs(2),
        starttls: Some(StartTls::Smtp),
        ..Options::default()
    };
    let e = accepts_addr(addr, "localhost", &opts).unwrap_err();
    assert!(e.to_string().starts_with("STARTTLS refused"), "{e}");
}

#[test]
fn versions_of_nothing_listening() {
    let addr = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    assert!(accepts_addr(addr, "localhost", &Options::default()).is_err());
}

/// A real web server: TLS 1.2 or 1.3, strong suites.
#[test]
fn live_versions() {
    if std::env::var("HOPLENS_LIVE").as_deref() != Ok("1") {
        eprintln!("skipping: set HOPLENS_LIVE=1 to query the real internet");
        return;
    }
    let a = accepts("www.google.com", 443, &Options::default()).unwrap();
    assert!(version(&a, Protocol::Tls13).accepted(), "{a:?}");
    eprintln!("{}: {} hellos", a.summary(), a.hellos);
}

/// An HTTP server on loopback: `answer(path, body)` for every request.
fn http_server(
    answer: impl Fn(&str, &[u8]) -> (u16, Vec<u8>) + Send + Sync + 'static,
) -> SocketAddr {
    let answer = Arc::new(answer);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        for sock in listener.incoming().flatten() {
            let answer = Arc::clone(&answer);
            thread::spawn(move || {
                let mut sock = sock;
                let mut got = Vec::new();
                let mut b = [0u8; 4096];
                let head_end = loop {
                    if let Some(i) = got.windows(4).position(|w| w == b"\r\n\r\n") {
                        break i + 4;
                    }
                    match sock.read(&mut b) {
                        Ok(0) | Err(_) => return,
                        Ok(n) => got.extend_from_slice(&b[..n]),
                    }
                };
                let head = String::from_utf8_lossy(&got[..head_end]).into_owned();
                let length: usize = head
                    .lines()
                    .find_map(|l| l.strip_prefix("Content-Length: "))
                    .and_then(|v| v.trim().parse().ok())
                    .unwrap_or(0);
                while got.len() < head_end + length {
                    match sock.read(&mut b) {
                        Ok(0) | Err(_) => return,
                        Ok(n) => got.extend_from_slice(&b[..n]),
                    }
                }
                let path = head.split_whitespace().nth(1).unwrap_or("/").to_owned();
                let (status, body) = answer(&path, &got[head_end..head_end + length]);
                let _ = sock.write_all(
                    format!(
                        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                    .as_bytes(),
                );
                let _ = sock.write_all(&body);
            });
        }
    });
    addr
}

/// A certificate for localhost from `ca` with serial 0x1234, naming an
/// OCSP responder and a CRL at `at`.
fn leaf_with_addresses(ca: &CertifiedIssuer<'static, KeyPair>, at: SocketAddr) -> Vec<u8> {
    leaf_naming(ca, at, false)
}

/// [leaf_with_addresses], and a delta CRL at `at`/delta if `delta`.
fn leaf_naming(ca: &CertifiedIssuer<'static, KeyPair>, at: SocketAddr, delta: bool) -> Vec<u8> {
    use rcgen::{CrlDistributionPoint, CustomExtension, SerialNumber};
    let el = crate::ocsp::build::el;
    let mut p = CertificateParams::new(vec!["localhost".to_owned()]).unwrap();
    p.serial_number = Some(SerialNumber::from_slice(&[0x12, 0x34]));
    p.crl_distribution_points = vec![CrlDistributionPoint {
        uris: vec![format!("http://{at}/crl")],
    }];
    let ocsp = el(
        0x30,
        &[
            el(0x06, b"\x2b\x06\x01\x05\x05\x07\x30\x01"),
            el(0x86, format!("http://{at}/ocsp").as_bytes()),
        ]
        .concat(),
    );
    p.custom_extensions = vec![CustomExtension::from_oid_content(
        &[1, 3, 6, 1, 5, 5, 7, 1, 1],
        el(0x30, &ocsp),
    )];
    if delta {
        // FreshestCRL: distributionPoint [0] → fullName [0] → URI [6].
        let uri = el(0x86, format!("http://{at}/delta").as_bytes());
        p.custom_extensions.push(CustomExtension::from_oid_content(
            &[2, 5, 29, 46],
            el(0x30, &el(0x30, &el(0xa0, &el(0xa0, &uri)))),
        ));
    }
    let key = KeyPair::generate().unwrap();
    p.signed_by(&key, ca).unwrap().der().to_vec()
}

/// An OCSP response about serial 0x1234 with `status`, signed by `key`
/// (ECDSA P-256 with SHA-256).
fn ocsp_signed(status: &[u8], key: &KeyPair) -> Vec<u8> {
    use rcgen::SigningKey;
    let el = crate::ocsp::build::el;
    let time = |s: &str| el(0x18, s.as_bytes());
    let cert_id = el(
        0x30,
        &[
            el(
                0x30,
                &[el(0x06, b"\x2b\x0e\x03\x02\x1a"), el(0x05, &[])].concat(),
            ),
            el(0x04, &[1; 20]),
            el(0x04, &[2; 20]),
            el(0x02, &[0x12, 0x34]),
        ]
        .concat(),
    );
    let single = el(
        0x30,
        &[
            cert_id,
            status.to_vec(),
            time("20261217000000Z"),
            el(0xa0, &time("20261224000000Z")),
        ]
        .concat(),
    );
    let data = el(
        0x30,
        &[
            el(0xa2, &el(0x04, &[3; 20])),
            time("20261217010203Z"),
            el(0x30, &single),
        ]
        .concat(),
    );
    let signature = key.sign(&data).unwrap();
    let algorithm = el(0x30, &el(0x06, b"\x2a\x86\x48\xce\x3d\x04\x03\x02"));
    let basic = el(
        0x30,
        &[
            data,
            algorithm,
            el(0x03, &[&[0u8][..], &signature].concat()),
        ]
        .concat(),
    );
    let bytes = el(
        0x30,
        &[
            el(0x06, b"\x2b\x06\x01\x05\x05\x07\x30\x01\x01"),
            el(0x04, &basic),
        ]
        .concat(),
    );
    el(0x30, &[el(0x0a, &[0]), el(0xa0, &bytes)].concat())
}

/// A CRL from `ca`, listing serial 0x1234 if `revoked`.
fn crl(ca: &CertifiedIssuer<'static, KeyPair>, revoked: bool) -> Vec<u8> {
    crl_with(ca, revoked, None, None)
}

/// [crl] with the entry's reason code and an issuing distribution point.
fn crl_with(
    ca: &CertifiedIssuer<'static, KeyPair>,
    revoked: bool,
    reason: Option<u8>,
    issuing_distribution_point: Option<rcgen::CrlIssuingDistributionPoint>,
) -> Vec<u8> {
    use rcgen::{
        CertificateRevocationListParams, KeyIdMethod, RevocationReason, RevokedCertParams,
        SerialNumber,
    };
    let params = CertificateRevocationListParams {
        this_update: rcgen::date_time_ymd(2026, 12, 1),
        next_update: rcgen::date_time_ymd(2027, 1, 1),
        crl_number: SerialNumber::from(1u64),
        issuing_distribution_point,
        revoked_certs: if revoked {
            vec![RevokedCertParams {
                serial_number: SerialNumber::from_slice(&[0x12, 0x34]),
                revocation_time: rcgen::date_time_ymd(2026, 12, 10),
                reason_code: reason.map(|r| match r {
                    6 => RevocationReason::CertificateHold,
                    _ => RevocationReason::Unspecified,
                }),
                invalidity_date: None,
            }]
        } else {
            Vec::new()
        },
        key_identifier_method: KeyIdMethod::Sha256,
    };
    params.signed_by(ca).unwrap().der().to_vec()
}

/// A CA, a certificate from it naming the responder and the CRL of the
/// server `answer` plays, and what revocation finds.
fn revocation_of(
    answer: impl Fn(&str, &[u8], &CertifiedIssuer<'static, KeyPair>) -> (u16, Vec<u8>)
        + Send
        + Sync
        + 'static,
) -> Revocation {
    revocation_naming(false, answer)
}

/// [revocation_of], the certificate naming a delta CRL if `delta`.
fn revocation_naming(
    delta: bool,
    answer: impl Fn(&str, &[u8], &CertifiedIssuer<'static, KeyPair>) -> (u16, Vec<u8>)
        + Send
        + Sync
        + 'static,
) -> Revocation {
    let ca = Arc::new(ca("HopLens Test CA"));
    let ca_der = ca.der().clone();
    let served = Arc::clone(&ca);
    let at = http_server(move |path, body| answer(path, body, &served));
    let leaf = leaf_naming(&ca, at, delta);
    revocation(
        &[CertificateDer::from(leaf), ca_der],
        Duration::from_secs(2),
    )
}

#[test]
fn revocation_from_the_ocsp_responder() {
    let good = revocation_of(|path, body, ca| {
        assert_eq!(path, "/ocsp");
        assert_eq!(body[0], 0x30, "an OCSP request");
        (200, ocsp_signed(&[0x80, 0], ca.key()))
    });
    assert_eq!(good.status, RevocationStatus::Good, "{good:?}");
    assert_eq!(good.source, Some(RevocationSource::Ocsp));
    assert!(good.signed && good.tried.is_empty(), "{good:?}");
    assert_eq!(date(good.next_update.unwrap()), "2026-12-24");
    assert!(good
        .summary()
        .starts_with("not revoked, says its CA's OCSP responder"));

    let revoked = revocation_of(|_, _, ca| {
        let el = crate::ocsp::build::el;
        (
            200,
            ocsp_signed(&el(0xa1, &el(0x18, b"20261201120000Z")), ca.key()),
        )
    });
    assert!(
        matches!(revoked.status, RevocationStatus::Revoked(Some(_))),
        "{revoked:?}"
    );
}

#[test]
fn revocation_from_the_crl_when_ocsp_fails() {
    // The responder is down: the CRL says revoked.
    let r = revocation_of(|path, _, ca| match path {
        "/ocsp" => (500, Vec::new()),
        _ => (200, crl(ca, true)),
    });
    assert_eq!(r.source, Some(RevocationSource::Crl), "{r:?}");
    assert!(
        matches!(r.status, RevocationStatus::Revoked(Some(_))),
        "{r:?}"
    );
    assert!(r.signed);
    assert_eq!(r.tried.len(), 1);
    assert!(r.tried[0].ends_with("HTTP 500"), "{r:?}");

    // A forged OCSP answer is no answer; the CRL does not list it.
    let r = revocation_of(|path, _, ca| match path {
        "/ocsp" => (200, ocsp_signed(&[0x80, 0], &KeyPair::generate().unwrap())),
        _ => (200, crl(ca, false)),
    });
    assert_eq!(r.status, RevocationStatus::Good, "{r:?}");
    assert_eq!(r.source, Some(RevocationSource::Crl));
    assert!(
        r.tried[0].ends_with("its signature does not check"),
        "{r:?}"
    );

    // Neither answers.
    let r = revocation_of(|_, _, _| (404, Vec::new()));
    assert!(
        matches!(r.status, RevocationStatus::Unavailable(_)),
        "{r:?}"
    );
    assert_eq!(r.summary(), "not known: neither OCSP nor the CRL answered");
}

#[test]
fn revocation_without_addresses() {
    let ca = ca("HopLens Test CA");
    let (leaf, _) = leaf(&ca, false);
    let r = revocation(&[leaf, ca.der().clone()], Duration::from_secs(1));
    assert_eq!(
        r.status,
        RevocationStatus::Unavailable(
            "the certificate names no OCSP responder or revocation list".into()
        )
    );
    let r = revocation(&[ca.der().clone()], Duration::from_secs(1));
    assert!(r.summary().contains("self-signed"), "{r:?}");
    assert!(matches!(
        revocation(&[], Duration::from_secs(1)).status,
        RevocationStatus::Unavailable(_)
    ));
}

/// A TLS 1.2 server that sends one SCT in its ServerHello when asked.
#[test]
fn scts_in_the_handshake() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        for sock in listener.incoming().flatten() {
            thread::spawn(move || {
                let mut sock = sock;
                let mut head = [0u8; 5];
                sock.read_exact(&mut head).unwrap();
                let mut hello = vec![0u8; u16::from_be_bytes([head[3], head[4]]) as usize];
                sock.read_exact(&mut hello).unwrap();
                // The extension asked for: 00 12 00 00.
                assert!(hello.windows(4).any(|w| w == [0, 0x12, 0, 0]));
                let mut sct = vec![0u8];
                sct.extend([7u8; 32]);
                sct.extend(1_797_552_000_000u64.to_be_bytes());
                sct.extend([0, 0, 4, 3, 0, 1, 9]);
                let mut list = (sct.len() as u16).to_be_bytes().to_vec();
                list.extend(&sct);
                let mut ext_data = (list.len() as u16).to_be_bytes().to_vec();
                ext_data.extend(&list);
                let mut ext = vec![0, 0x12];
                ext.extend((ext_data.len() as u16).to_be_bytes());
                ext.extend(&ext_data);
                let mut b = vec![3, 3];
                b.extend([9u8; 32]);
                b.extend([0, 0xc0, 0x2f, 0]);
                b.extend((ext.len() as u16).to_be_bytes());
                b.extend(&ext);
                let mut hs = vec![2, 0, 0, b.len() as u8];
                hs.extend(b);
                let mut rec = vec![22, 3, 3];
                rec.extend((hs.len() as u16).to_be_bytes());
                rec.extend(hs);
                let _ = sock.write_all(&rec);
            });
        }
    });
    let scts = handshake_scts(addr, "localhost", &Options::default())
        .unwrap()
        .unwrap();
    assert_eq!(scts.len(), 1);
    assert_eq!(scts[0].timestamp, 1_797_552_000);

    // A server of TLS 1.3 only: they come encrypted.
    let none = handshake_scts(serve_old_tls13_only(), "localhost", &Options::default()).unwrap();
    assert_eq!(none, None);
    // rustls sends none.
    let empty = handshake_scts(serve_many(false), "localhost", &Options::default()).unwrap();
    assert_eq!(empty, Some(Vec::new()));
}

/// A server that refuses anything but TLS 1.3.
fn serve_old_tls13_only() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        for sock in listener.incoming().flatten() {
            let mut sock = sock;
            if read_hello(&mut sock).is_some() {
                let _ = sock.write_all(&[21, 3, 3, 0, 2, 2, 70]);
            }
        }
    });
    addr
}

/// A delta CRL from `ca` for its full list number 1, listing serial
/// 0x1234 with `reason` (rcgen makes no delta lists: built and signed by
/// hand).
fn delta_crl(ca: &CertifiedIssuer<'static, KeyPair>, reason: Option<u8>) -> Vec<u8> {
    use rcgen::SigningKey;
    let el = crate::ocsp::build::el;
    let (_, ca_cert) = x509_parser::parse_x509_certificate(ca.der()).unwrap();
    let algorithm = el(0x30, &el(0x06, b"\x2a\x86\x48\xce\x3d\x04\x03\x02"));
    let time = |s: &str| el(0x17, s.as_bytes());
    let mut entry = [el(0x02, &[0x12, 0x34]), time("261220000000Z")].concat();
    if let Some(r) = reason {
        // reasonCode: an ENUMERATED in an OCTET STRING.
        let ext = el(
            0x30,
            &[el(0x06, b"\x55\x1d\x15"), el(0x04, &el(0x0a, &[r]))].concat(),
        );
        entry.extend(el(0x30, &ext));
    }
    let extensions = el(
        0xa0,
        &el(
            0x30,
            &[
                // DeltaCRLIndicator, critical: for full list 1.
                el(
                    0x30,
                    &[
                        el(0x06, b"\x55\x1d\x1b"),
                        el(0x01, &[0xff]),
                        el(0x04, &el(0x02, &[1])),
                    ]
                    .concat(),
                ),
                // CRLNumber 2.
                el(
                    0x30,
                    &[el(0x06, b"\x55\x1d\x14"), el(0x04, &el(0x02, &[2]))].concat(),
                ),
            ]
            .concat(),
        ),
    );
    let tbs = el(
        0x30,
        &[
            el(0x02, &[1]),
            algorithm.clone(),
            ca_cert.subject().as_raw().to_vec(),
            time("261215000000Z"),
            time("270115000000Z"),
            el(0x30, &el(0x30, &entry)),
            extensions,
        ]
        .concat(),
    );
    let signature = ca.key().sign(&tbs).unwrap();
    el(
        0x30,
        &[tbs, algorithm, el(0x03, &[&[0u8][..], &signature].concat())].concat(),
    )
}

#[test]
fn revocation_from_a_delta_crl() {
    // The full list does not have it; its delta, made since, does.
    let r = revocation_naming(true, |path, _, ca| match path {
        "/ocsp" => (404, Vec::new()),
        "/delta" => (200, delta_crl(ca, None)),
        _ => (200, crl(ca, false)),
    });
    assert!(
        matches!(r.status, RevocationStatus::Revoked(Some(_))),
        "{r:?}"
    );
    assert_eq!(r.source, Some(RevocationSource::Crl));
    assert!(
        r.delta.as_deref().is_some_and(|d| d.ends_with("/delta")),
        "{r:?}"
    );
    assert!(r.summary().contains("and its delta"), "{}", r.summary());

    // Put on hold in the full list, taken off in the delta: good.
    let r = revocation_naming(true, |path, _, ca| match path {
        "/ocsp" => (404, Vec::new()),
        "/delta" => (200, delta_crl(ca, Some(8))),
        _ => (200, crl_with(ca, true, Some(6), None)),
    });
    assert_eq!(r.status, RevocationStatus::Good, "{r:?}");

    // A delta that cannot be read leaves the full list's answer, and says so.
    let r = revocation_naming(true, |path, _, ca| match path {
        "/ocsp" => (404, Vec::new()),
        "/delta" => (200, crl(ca, true)),
        _ => (200, crl(ca, false)),
    });
    assert_eq!(r.status, RevocationStatus::Good, "{r:?}");
    assert_eq!(r.delta, None);
    assert!(
        r.tried
            .iter()
            .any(|t| t.contains("delta CRL") && t.ends_with("not a delta list")),
        "{r:?}"
    );
}

#[test]
fn revocation_from_a_partitioned_crl() {
    use rcgen::{CrlDistributionPoint, CrlIssuingDistributionPoint, CrlScope};
    // Another partition is no answer for this certificate.
    let r = revocation_of(|path, _, ca| match path {
        "/ocsp" => (404, Vec::new()),
        _ => (
            200,
            crl_with(
                ca,
                false,
                None,
                Some(CrlIssuingDistributionPoint {
                    distribution_point: CrlDistributionPoint {
                        uris: vec!["http://crl.example/7.crl".into()],
                    },
                    scope: Some(CrlScope::UserCertsOnly),
                }),
            ),
        ),
    });
    assert!(
        matches!(r.status, RevocationStatus::Unavailable(_)),
        "{r:?}"
    );
    assert!(
        r.tried
            .iter()
            .any(|t| t.ends_with("the partition of http://crl.example/7.crl")),
        "{r:?}"
    );

    // A list of CA certificates only, neither.
    let r = revocation_of(|path, _, ca| match path {
        "/ocsp" => (404, Vec::new()),
        _ => (
            200,
            crl_with(
                ca,
                false,
                None,
                Some(CrlIssuingDistributionPoint {
                    distribution_point: CrlDistributionPoint {
                        uris: vec!["http://crl.example/ca.crl".into()],
                    },
                    scope: Some(CrlScope::CaCertsOnly),
                }),
            ),
        ),
    });
    assert!(
        r.tried
            .iter()
            .any(|t| t.ends_with("a list of CA certificates only")),
        "{r:?}"
    );
}

#[test]
fn stapled_ocsp_signatures() {
    let ca = ca("HopLens Test CA");
    let leaf = leaf_with_addresses(&ca, "127.0.0.1:9".parse().unwrap());
    let chain = [CertificateDer::from(leaf.clone()), ca.der().clone()];
    let good = ocsp_signed(&[0x80, 0], ca.key());
    assert_eq!(stapled_signed(&good, &chain), Some(true));
    let forged = ocsp_signed(&[0x80, 0], &KeyPair::generate().unwrap());
    assert_eq!(stapled_signed(&forged, &chain), Some(false));
    // Without the issuer it cannot be told; nor from what is not OCSP.
    assert_eq!(stapled_signed(&good, &chain[..1]), None);
    assert_eq!(stapled_signed(b"nope", &chain), None);
}
