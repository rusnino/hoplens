use std::net::TcpListener;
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
    let a = parse_head("HTTP/1.1 301 Moved Permanently\r\nServer: nginx\r\nLocation: https://www.example.com/\r\n\r\n")
        .unwrap();
    assert_eq!(a.status, 301);
    assert_eq!(a.server.as_deref(), Some("nginx"));
    assert_eq!(a.location.as_deref(), Some("https://www.example.com/"));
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
