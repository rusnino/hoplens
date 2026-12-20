//! What an open web port says about itself, asked once the scan is done: the
//! status and `Server` header of a plain `GET /`, and over TLS the
//! certificate and the verdict of a TLS check (`hoplens-tls`). Unlike the
//! scan's banners this sends something to the service: a request or a
//! handshake, nothing more. See docs/scanning.md.

use std::net::{IpAddr, SocketAddr};
use std::ops::ControlFlow;
use std::sync::{mpsc, Mutex};
use std::time::Duration;

use hoplens_tls::{HttpAnswer, Options, Report, Trust};

/// How long each step of one port's answer may take (connect, handshake,
/// the answer's head).
pub const WEB_TIMEOUT: Duration = Duration::from_secs(3);

/// Ports asked at once.
const AT_ONCE: usize = 4;

/// How an open port is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebKind {
    /// Plain HTTP: `GET /`.
    Http,
    /// TLS from the first byte, then `GET /` (HTTPS).
    Https,
    /// TLS from the first byte without HTTP (mail, LDAP, DNS over TLS, SIP):
    /// the certificate.
    Tls,
}

/// Plain HTTP by custom: web servers, admin pages, printers (IPP is HTTP),
/// proxies.
const HTTP_PORTS: &[u16] = &[
    80, 81, 631, 3000, 3128, 5000, 8000, 8008, 8080, 8081, 8088, 8888, 9000, 9090, 10000,
];

/// How `port` is asked, if it is a web or TLS port. Ports that upgrade with
/// STARTTLS (25, 143…) are not: that takes a plain-text exchange.
pub fn web_kind(port: u16) -> Option<WebKind> {
    if hoplens_tls::is_https_port(port) {
        Some(WebKind::Https)
    } else if hoplens_tls::TLS_PORTS.contains(&port) {
        Some(WebKind::Tls)
    } else if HTTP_PORTS.contains(&port) {
        Some(WebKind::Http)
    } else {
        None
    }
}

/// What one open port answered.
#[derive(Debug, Clone)]
pub struct WebAnswer {
    pub port: u16,
    /// The answer to `GET /`.
    pub http: Option<HttpAnswer>,
    /// The TLS check: certificate, trust, verdict (a handshake that broke
    /// off is a verdict too).
    pub tls: Option<Report>,
}

/// Ask `port` of `ip`, if it is a web or TLS port. `host` is the name the
/// scan was given, sent as SNI and in `Host` (the address otherwise).
pub fn web_answer(
    ip: IpAddr,
    host: Option<&str>,
    port: u16,
    timeout: Duration,
) -> Option<WebAnswer> {
    let kind = web_kind(port)?;
    let name = host.map_or_else(|| ip.to_string(), str::to_owned);
    ask(
        SocketAddr::new(ip, port),
        &name,
        kind,
        timeout,
        &Trust::load(),
    )
}

/// Ask every web or TLS port of `open`, [`AT_ONCE`] at a time; `on_answer`
/// sees each answer as it comes and may stop with `Break`. Returns how many
/// ports were asked.
pub fn web_answers(
    ip: IpAddr,
    host: Option<&str>,
    open: &[u16],
    timeout: Duration,
    on_answer: impl FnMut(WebAnswer) -> ControlFlow<()>,
) -> usize {
    web_answers_trusting(ip, host, open, timeout, &Trust::load(), on_answer)
}

/// [web_answers] with the TLS checks against `trust` (a phone's own
/// verifier: `hoplens_tls::Trust::with_device`).
pub fn web_answers_trusting(
    ip: IpAddr,
    host: Option<&str>,
    open: &[u16],
    timeout: Duration,
    trust: &Trust,
    mut on_answer: impl FnMut(WebAnswer) -> ControlFlow<()>,
) -> usize {
    let asked: Vec<(u16, WebKind)> = open
        .iter()
        .filter_map(|&p| web_kind(p).map(|k| (p, k)))
        .collect();
    let name = host.map_or_else(|| ip.to_string(), str::to_owned);
    let queue = Mutex::new(asked.iter().copied());
    let stop = std::sync::atomic::AtomicBool::new(false);
    let (tx, rx) = mpsc::channel();
    std::thread::scope(|s| {
        for _ in 0..AT_ONCE.min(asked.len()) {
            let tx = tx.clone();
            let (queue, stop, name) = (&queue, &stop, &name);
            s.spawn(move || loop {
                if stop.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                let next = queue.lock().unwrap_or_else(|p| p.into_inner()).next();
                let Some((port, kind)) = next else { break };
                if let Some(a) = ask(SocketAddr::new(ip, port), name, kind, timeout, trust) {
                    if tx.send(a).is_err() {
                        break;
                    }
                }
            });
        }
        drop(tx);
        for answer in rx {
            if on_answer(answer).is_break() {
                stop.store(true, std::sync::atomic::Ordering::Relaxed);
                break;
            }
        }
    });
    asked.len()
}

fn ask(
    addr: SocketAddr,
    name: &str,
    kind: WebKind,
    timeout: Duration,
    trust: &Trust,
) -> Option<WebAnswer> {
    let mut answer = WebAnswer {
        port: addr.port(),
        http: None,
        tls: None,
    };
    let plain = |answer: &mut WebAnswer| {
        answer.http = hoplens_tls::http_get(addr, name, "/", timeout).ok();
    };
    match kind {
        WebKind::Http => plain(&mut answer),
        WebKind::Https | WebKind::Tls => {
            let opts = Options {
                timeout,
                http: (kind == WebKind::Https).then(|| "/".to_owned()),
                ..Options::default()
            };
            match hoplens_tls::check_addr(addr, name, &opts, trust) {
                // A web server without TLS on an HTTPS port.
                Ok(r) if kind == WebKind::Https && r.verdict.is_plain_text() => plain(&mut answer),
                Ok(r) => {
                    answer.http = r.http.clone();
                    answer.tls = Some(r);
                }
                Err(_) => {}
            }
        }
    }
    (answer.http.is_some() || answer.tls.is_some()).then_some(answer)
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use super::*;

    #[test]
    fn kinds_by_port() {
        assert_eq!(web_kind(80), Some(WebKind::Http));
        assert_eq!(web_kind(8080), Some(WebKind::Http));
        assert_eq!(web_kind(443), Some(WebKind::Https));
        assert_eq!(web_kind(8443), Some(WebKind::Https));
        assert_eq!(web_kind(993), Some(WebKind::Tls));
        assert_eq!(web_kind(853), Some(WebKind::Tls));
        // STARTTLS ports and the rest are left alone.
        assert_eq!(web_kind(25), None);
        assert_eq!(web_kind(143), None);
        assert_eq!(web_kind(22), None);
    }

    /// One plain HTTP answer, to whatever is asked.
    fn web_server(answer: &'static [u8]) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            while let Ok((mut sock, _)) = listener.accept() {
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf);
                let _ = sock.write_all(answer);
            }
        });
        addr
    }

    #[test]
    fn a_plain_web_port() {
        let addr = web_server(b"HTTP/1.1 200 OK\r\nServer: nginx/1.26.2\r\n\r\n");
        let a = ask(
            addr,
            "127.0.0.1",
            WebKind::Http,
            Duration::from_secs(2),
            &Trust::load(),
        )
        .unwrap();
        let http = a.http.unwrap();
        assert_eq!(
            (http.status, http.server.as_deref()),
            (200, Some("nginx/1.26.2"))
        );
        assert!(a.tls.is_none());
    }

    #[test]
    fn plain_http_on_an_https_port() {
        let addr = web_server(b"HTTP/1.1 400 Bad Request\r\nServer: mini_httpd\r\n\r\n");
        let a = ask(
            addr,
            "127.0.0.1",
            WebKind::Https,
            Duration::from_secs(2),
            &Trust::load(),
        )
        .unwrap();
        assert_eq!(a.http.unwrap().server.as_deref(), Some("mini_httpd"));
        assert!(a.tls.is_none(), "no TLS there");
    }

    #[test]
    fn a_silent_port_says_nothing() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let a = ask(
            addr,
            "127.0.0.1",
            WebKind::Http,
            Duration::from_millis(300),
            &Trust::load(),
        );
        assert!(a.is_none());
        drop(listener);
    }

    #[test]
    fn only_web_ports_are_asked() {
        let mut seen = Vec::new();
        // Nothing listens on 127.0.0.1's port 1 or 22 here, and neither is a
        // web port: nothing is asked.
        let n = web_answers(
            "127.0.0.1".parse().unwrap(),
            None,
            &[1, 22],
            Duration::from_millis(200),
            |a| {
                seen.push(a.port);
                ControlFlow::Continue(())
            },
        );
        assert_eq!((n, seen.len()), (0, 0));
    }
}
