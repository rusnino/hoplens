//! Corporate service profiles: the services a company's network should
//! offer (a domain controller, mail, a file server, the VPN gateway, an
//! intranet site), listed in a JSON file that IT hands out, checked in one
//! run. For each service: its name through the system resolver, every port
//! listed, the certificate on TLS and STARTTLS ports, an `https://` page's
//! answer; then this device's clock against the domain controller, which
//! Kerberos needs within five minutes. See docs/profiles.md.

use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use hoplens_tls::{StartTls, TLS_PORTS};
use serde_json::{Map, Value};

use super::{connect, http, ldap, ms, tls_target_finding, Status, SKEW_WARN_S};

/// The profile format this version reads.
pub const FORMAT: &str = "hoplens-profile/1";
const MAX_SERVICES: usize = 32;
const MAX_PORTS: usize = 16;
/// Checks at a time: enough for a profile in one round, few enough for a
/// phone.
const WORKERS: usize = 16;

/// What IT expects of the network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub name: Option<String>,
    pub services: Vec<Service>,
}

/// One service: a host and its ports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    pub name: String,
    pub host: String,
    /// In the profile's order; an `https://` URL's port among them.
    pub ports: Vec<u16>,
    /// From an `https://` URL: the page asked for after the handshake.
    pub url: Option<Page>,
    /// Check TLS on the ports that have it (default true).
    pub tls: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub port: u16,
    pub path: String,
}

impl Profile {
    /// Reads a `hoplens-profile/1` document; the error names the field.
    pub fn parse(text: &str) -> Result<Profile, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| format!("not JSON: {e}"))?;
        let o = v.as_object().ok_or("a profile is a JSON object")?;
        known(o, &["format", "name", "description", "services"])?;
        match o.get("format") {
            None => {}
            Some(Value::String(f)) if f == FORMAT => {}
            Some(other) => {
                return Err(format!(
                    "format: {other} is not {FORMAT}, which this hoplens reads"
                ))
            }
        }
        let list = o
            .get("services")
            .and_then(Value::as_array)
            .ok_or("services: a list of services is required")?;
        if list.is_empty() || list.len() > MAX_SERVICES {
            return Err(format!("services: 1 to {MAX_SERVICES} of them"));
        }
        let services = list
            .iter()
            .enumerate()
            .map(|(i, s)| service(s).map_err(|e| format!("services[{i}]: {e}")))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Profile {
            name: text_field(o, "name")?,
            services,
        })
    }
}

/// Unknown fields are refused: a typo ("port") would otherwise go unseen.
fn known(o: &Map<String, Value>, fields: &[&str]) -> Result<(), String> {
    match o.keys().find(|k| !fields.contains(&k.as_str())) {
        Some(k) => Err(format!(
            "unknown field \"{k}\" (fields: {})",
            fields.join(", ")
        )),
        None => Ok(()),
    }
}

fn text_field(o: &Map<String, Value>, field: &str) -> Result<Option<String>, String> {
    match o.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if !s.trim().is_empty() => Ok(Some(s.trim().to_owned())),
        Some(_) => Err(format!("{field}: a non-empty string")),
    }
}

fn service(v: &Value) -> Result<Service, String> {
    let o = v.as_object().ok_or("a service is a JSON object")?;
    known(o, &["name", "description", "host", "url", "ports", "tls"])?;
    let name = text_field(o, "name")?.ok_or("name is required")?;
    let (host, url) = match (text_field(o, "host")?, text_field(o, "url")?) {
        (Some(h), None) => (host_name(&h)?, None),
        (None, Some(u)) => https_url(&u)?,
        (Some(_), Some(_)) => return Err("host or url, not both".into()),
        (None, None) => return Err("host or url is required".into()),
    };
    let mut ports: Vec<u16> = Vec::new();
    match o.get("ports") {
        None | Some(Value::Null) => {}
        Some(Value::Array(list)) => {
            for p in list {
                let p = p
                    .as_u64()
                    .filter(|n| (1..=65_535).contains(n))
                    .ok_or("ports: port numbers from 1 to 65535")?;
                let p = u16::try_from(p).map_err(|e| e.to_string())?;
                if !ports.contains(&p) {
                    ports.push(p);
                }
            }
        }
        Some(_) => return Err("ports: a list of port numbers".into()),
    }
    if let Some(page) = &url {
        if !ports.contains(&page.port) {
            ports.insert(0, page.port);
        }
    }
    if ports.is_empty() {
        return Err("ports is required with host".into());
    }
    if ports.len() > MAX_PORTS {
        return Err(format!("ports: at most {MAX_PORTS}"));
    }
    let tls = match o.get("tls") {
        None | Some(Value::Null) => true,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err("tls: true or false".into()),
    };
    Ok(Service {
        name,
        host,
        ports,
        url,
        tls,
    })
}

/// A name or an address, brackets around IPv6 dropped.
fn host_name(s: &str) -> Result<String, String> {
    let h = s.trim_start_matches('[').trim_end_matches(']');
    if h.contains("://") {
        return Err(format!(
            "host: \"{s}\" is a URL; use url for https:// or the host's name"
        ));
    }
    if h.is_empty()
        || h.starts_with('-')
        || h.chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '/')
        || (h.contains(':') && h.parse::<IpAddr>().is_err())
    {
        return Err(format!(
            "host: \"{s}\" is not a host name or address (ports go in ports)"
        ));
    }
    Ok(h.to_owned())
}

/// `https://host[:port][/path]`: the host and the page.
fn https_url(s: &str) -> Result<(String, Option<Page>), String> {
    let Some(rest) = s.strip_prefix("https://") else {
        return Err(format!(
            "url: \"{s}\" is not https:// (a plain service is a host with its ports)"
        ));
    };
    let (authority, path) = match rest.find(['/', '?', '#']) {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    let bad_port = || format!("url: \"{s}\" has a bad port");
    let port_of = |p: &str| p.parse::<u16>().ok().filter(|p| *p > 0);
    let (host, port) = match authority.strip_prefix('[') {
        // [IPv6] or [IPv6]:port.
        Some(v6) => match v6.split_once(']') {
            Some((h, "")) => (h, 443),
            Some((h, p)) => (
                h,
                p.strip_prefix(':').and_then(port_of).ok_or_else(bad_port)?,
            ),
            None => return Err(format!("url: \"{s}\" has an unclosed [")),
        },
        None => match authority.split_once(':') {
            Some((h, p)) => (h, port_of(p).ok_or_else(bad_port)?),
            None => (authority, 443),
        },
    };
    let path = match path.split('#').next().unwrap_or("") {
        "" => "/".to_owned(),
        p if p.starts_with('?') => format!("/{p}"),
        p => p.to_owned(),
    };
    Ok((host_name(host)?, Some(Page { port, path })))
}

/// The result for one service.
#[derive(Debug, Clone)]
pub struct ServiceResult {
    pub service: Service,
    pub status: Status,
    /// One line: the failing ports first.
    pub summary: String,
    /// Addresses, times, greetings, HTTP answers.
    pub details: Vec<String>,
    pub advice: Option<String>,
    pub addresses: Vec<IpAddr>,
    /// In the profile's order; empty when the name did not resolve.
    pub ports: Vec<PortResult>,
    pub elapsed: Duration,
}

#[derive(Debug, Clone)]
pub struct PortResult {
    pub port: u16,
    pub status: Status,
    /// The TCP connect's time; `None`: not open.
    pub connect: Option<Duration>,
    /// "open", "refused", "no answer", or the TLS finding.
    pub text: String,
    pub advice: Option<String>,
    pub tls: Option<hoplens_tls::Report>,
    /// The connection, TLS and the page together.
    pub took: Duration,
}

/// This device's clock against a server of the profile.
#[derive(Debug, Clone)]
pub struct Clock {
    /// The server's clock minus this device's, in seconds.
    pub skew_s: i64,
    /// Whose clock: the host.
    pub host: String,
    /// A domain controller's (LDAP), or a web server's `Date`.
    pub domain_controller: bool,
    pub status: Status,
    pub text: String,
    pub advice: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ProfileReport {
    pub name: Option<String>,
    pub services: Vec<ServiceResult>,
    /// `None` when no service tells the time.
    pub clock: Option<Clock>,
    /// The worst of the services and the clock.
    pub status: Status,
    pub verdict: String,
}

/// Checks every service; `timeout` for each connection and answer.
pub fn check(profile: &Profile, timeout: Duration) -> ProfileReport {
    let resolved = parallel(profile.services.iter().collect(), |s| {
        let t = Instant::now();
        (resolve(&s.host), t.elapsed())
    });
    let mut jobs = Vec::new();
    for (i, (r, _)) in resolved.iter().enumerate() {
        if let Ok(addrs) = r {
            for &port in &profile.services[i].ports {
                jobs.push((i, port, addrs.clone()));
            }
        }
    }
    let ports = parallel(jobs, |(i, port, addrs)| {
        (*i, check_port(&profile.services[*i], addrs, *port, timeout))
    });

    let services: Vec<ServiceResult> = profile
        .services
        .iter()
        .zip(resolved)
        .enumerate()
        .map(|(i, (s, (r, dns)))| {
            let mine: Vec<PortResult> = ports
                .iter()
                .filter(|(j, _)| *j == i)
                .map(|(_, p)| p.clone())
                .collect();
            service_result(s, r, dns, mine)
        })
        .collect();
    let clock = clock(&services, timeout, &[389, 3268]);
    let status = services
        .iter()
        .map(|s| s.status)
        .chain(clock.as_ref().map(|c| c.status))
        .max()
        .unwrap_or(Status::Ok);
    let verdict = verdict(&services, clock.as_ref());
    ProfileReport {
        name: profile.name.clone(),
        services,
        clock,
        status,
        verdict,
    }
}

/// `f` over `items` on up to [`WORKERS`] threads, results in order.
fn parallel<T: Sync, R: Send>(items: Vec<T>, f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<Option<R>>> = Mutex::new((0..items.len()).map(|_| None).collect());
    thread::scope(|scope| {
        for _ in 0..WORKERS.min(items.len()) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(item) = items.get(i) else { break };
                let r = f(item);
                results.lock().unwrap_or_else(|p| p.into_inner())[i] = Some(r);
            });
        }
    });
    results
        .into_inner()
        .unwrap_or_else(|p| p.into_inner())
        .into_iter()
        .map(|r| r.expect("every item was taken"))
        .collect()
}

fn resolve(host: &str) -> Result<Vec<IpAddr>, String> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(vec![ip]);
    }
    let mut out: Vec<IpAddr> = Vec::new();
    for a in (host, 0).to_socket_addrs().map_err(|e| e.to_string())? {
        if !out.contains(&a.ip()) {
            out.push(a.ip());
        }
    }
    // IPv4 first: a company's IPv6 is the likelier to be half done.
    out.sort_by_key(|ip| ip.is_ipv6());
    if out.is_empty() {
        return Err("no address".into());
    }
    Ok(out)
}

fn check_port(s: &Service, addrs: &[IpAddr], port: u16, timeout: Duration) -> PortResult {
    let started = Instant::now();
    let mut r = try_port(s, addrs, port, timeout);
    r.took = started.elapsed();
    r
}

fn try_port(s: &Service, addrs: &[IpAddr], port: u16, timeout: Duration) -> PortResult {
    let mut last = None;
    for ip in addrs.iter().take(2) {
        let addr = SocketAddr::new(*ip, port);
        match connect(addr, timeout) {
            Ok(t) => return open_port(s, addr, t, timeout),
            Err(e) => last = Some(e),
        }
    }
    let e = last.expect("at least one address");
    let wait = format!("{:.0} s", timeout.as_secs_f64());
    let (text, advice) = match e.kind() {
        std::io::ErrorKind::ConnectionRefused => (
            format!("{port} refused"),
            format!("Nothing listens on port {port}, or a firewall rejects it: check that the service runs and that this network may reach it."),
        ),
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => (
            format!("{port} does not answer in {wait}"),
            format!("A firewall drops port {port} on the way, or the host is down: check the VPN and the firewall's rules for this network."),
        ),
        _ => (
            format!("{port}: {e}"),
            "No route to the host: check the VPN and the network's routes.".to_owned(),
        ),
    };
    PortResult {
        port,
        status: Status::Fail,
        connect: None,
        text,
        advice: Some(advice),
        tls: None,
        took: Duration::ZERO,
    }
}

fn open_port(s: &Service, addr: SocketAddr, t: Duration, timeout: Duration) -> PortResult {
    let port = addr.port();
    let mut r = PortResult {
        port,
        status: Status::Ok,
        connect: Some(t),
        text: format!("{port} open"),
        advice: None,
        tls: None,
        took: Duration::ZERO,
    };
    let page = s.url.as_ref().filter(|p| p.port == port);
    let starttls = StartTls::for_port(port);
    if !s.tls || (page.is_none() && starttls.is_none() && !TLS_PORTS.contains(&port)) {
        return r;
    }
    let opts = hoplens_tls::Options {
        timeout: timeout.max(Duration::from_secs(3)),
        http: page.map(|p| p.path.clone()),
        starttls: if page.is_some() { None } else { starttls },
        ..hoplens_tls::Options::default()
    };
    match hoplens_tls::check_addr(addr, &s.host, &opts, &hoplens_tls::Trust::load()) {
        Ok(report) => {
            let f = tls_target_finding(&s.host, &report);
            let line = f
                .line
                .strip_prefix(&format!("{}: ", s.host))
                .unwrap_or(&f.line)
                .to_owned();
            r.status = f.status;
            r.text = format!("{port}: {line}");
            r.advice = f.advice.map(str::to_owned);
            if let Some(p) = page {
                web_answer(&mut r, &report, p);
            }
            r.tls = Some(report);
        }
        Err(e) => {
            r.status = Status::Warn;
            r.text = format!("{port} open; TLS: {e}");
        }
    }
    r
}

/// An `https://` page's answer, on top of its certificate's finding.
fn web_answer(r: &mut PortResult, report: &hoplens_tls::Report, page: &Page) {
    if report.chain.is_empty() {
        return;
    }
    match &report.http {
        Some(h) if h.status >= 500 => {
            r.status = r.status.max(Status::Warn);
            r.text += &format!("; {} answers HTTP {}", page.path, h.status);
            r.advice.get_or_insert_with(|| {
                "The site answers but fails: its application or a server behind it is down.".into()
            });
        }
        Some(h) if h.status == 404 => {
            r.status = r.status.max(Status::Warn);
            r.text += &format!("; {} is not found (HTTP 404)", page.path);
            r.advice
                .get_or_insert_with(|| "Check the page's address in the profile.".into());
        }
        Some(h) => {
            let first = report
                .timings
                .first_byte
                .map(|t| format!(" in {}", ms(t)))
                .unwrap_or_default();
            r.text += &format!("; HTTP {}{first}", h.status);
        }
        None => {
            r.status = r.status.max(Status::Warn);
            r.text += "; no HTTP answer";
            r.advice.get_or_insert_with(|| {
                "The server takes TLS but answers no HTTP request: check the URL.".into()
            });
        }
    }
}

fn service_result(
    s: &Service,
    resolved: Result<Vec<IpAddr>, String>,
    dns: Duration,
    ports: Vec<PortResult>,
) -> ServiceResult {
    let addrs = match resolved {
        Ok(a) => a,
        Err(e) => {
            return ServiceResult {
                service: s.clone(),
                status: Status::Fail,
                summary: format!("{}: no such name ({e})", s.host),
                details: Vec::new(),
                advice: Some("A company's names resolve inside its network only: connect the VPN. Otherwise check the name in the profile.".into()),
                addresses: Vec::new(),
                ports: Vec::new(),
                elapsed: dns,
            }
        }
    };
    let status = ports.iter().map(|p| p.status).max().unwrap_or(Status::Ok);
    // Problems first, then plain open ports grouped, then the TLS lines.
    let mut parts: Vec<String> = ports
        .iter()
        .filter(|p| p.status > Status::Ok)
        .map(|p| p.text.clone())
        .collect();
    let plain: Vec<String> = ports
        .iter()
        .filter(|p| p.status == Status::Ok && p.tls.is_none())
        .map(|p| p.port.to_string())
        .collect();
    if !plain.is_empty() {
        parts.push(format!("{} open", plain.join(", ")));
    }
    parts.extend(
        ports
            .iter()
            .filter(|p| p.status == Status::Ok && p.tls.is_some())
            .map(|p| p.text.clone()),
    );
    let mut details = vec![format!(
        "{} → {} ({})",
        s.host,
        addrs
            .iter()
            .map(IpAddr::to_string)
            .collect::<Vec<_>>()
            .join(", "),
        ms(dns)
    )];
    for p in &ports {
        let mut line = match p.connect {
            Some(t) => format!("{}: connected in {}", p.port, ms(t)),
            None => continue,
        };
        if let Some(r) = &p.tls {
            if let Some(b) = r.starttls.as_ref().and_then(|t| t.banner.as_ref()) {
                line += &format!(" · {b}");
            }
            if let Some(h) = r.http.as_ref().and_then(|h| h.server.as_ref()) {
                line += &format!(" · server {h}");
            }
        }
        details.push(line);
    }
    let advice = ports
        .iter()
        .filter(|p| p.status == status && status > Status::Ok)
        .find_map(|p| p.advice.clone());
    let elapsed = dns + ports.iter().map(|p| p.took).max().unwrap_or_default();
    ServiceResult {
        service: s.clone(),
        status,
        summary: format!("{} ({}): {}", s.host, addrs[0], parts.join("; ")),
        details,
        advice,
        addresses: addrs,
        ports,
        elapsed,
    }
}

fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

/// The clock against a domain controller (an open LDAP port of
/// `ldap_ports`: its root DSE's `currentTime`), else against an `https://`
/// page's `Date`.
fn clock(services: &[ServiceResult], timeout: Duration, ldap_ports: &[u16]) -> Option<Clock> {
    for s in services {
        for p in &s.ports {
            if !ldap_ports.contains(&p.port) || p.connect.is_none() {
                continue;
            }
            let before = now_secs();
            for ip in s.addresses.iter().take(2) {
                if let Ok(t) = ldap::current_time(SocketAddr::new(*ip, p.port), timeout) {
                    let skew = (t as f64 - (before + now_secs()) / 2.0).round() as i64;
                    return Some(clock_result(skew, &s.service.host, true));
                }
            }
        }
    }
    services.iter().find_map(|s| {
        let date = s
            .ports
            .iter()
            .find_map(|p| p.tls.as_ref()?.http.as_ref()?.date.as_deref())?;
        let t = http::parse_http_date(date)?;
        let skew = (t as f64 - now_secs()).round() as i64;
        Some(clock_result(skew, &s.service.host, false))
    })
}

/// "7 min 12 s", "42 s".
fn span(secs: i64) -> String {
    let s = secs.unsigned_abs();
    match s {
        0..=59 => format!("{s} s"),
        60..=3599 => format!("{} min {} s", s / 60, s % 60),
        _ => format!("{} h {} min", s / 3600, s % 3600 / 60),
    }
}

fn clock_result(skew: i64, host: &str, domain_controller: bool) -> Clock {
    let whose = if domain_controller {
        format!("{host} (domain controller, LDAP)")
    } else {
        format!("{host} (its web server's Date)")
    };
    let (status, text, advice) = if (skew.abs() as f64) < SKEW_WARN_S {
        (
            Status::Ok,
            format!("in sync with {whose}: {skew:+} s"),
            None,
        )
    } else {
        let side = if skew > 0 { "behind" } else { "ahead of" };
        if domain_controller {
            (
                Status::Fail,
                format!("this device's clock is {} {side} {whose}: Kerberos refuses tickets past 5 minutes, so domain logon, file shares and single sign-on fail", span(skew)),
                Some("Turn on automatic date and time, or sync with the domain (on Windows: w32tm /resync)."),
            )
        } else {
            (
                Status::Warn,
                format!("this device's clock is {} {side} {whose}", span(skew)),
                Some("Turn on automatic date and time: TLS and Kerberos fail past 5 minutes (or that server's clock is wrong)."),
            )
        }
    };
    Clock {
        skew_s: skew,
        host: host.to_owned(),
        domain_controller,
        status,
        text,
        advice: advice.map(str::to_owned),
    }
}

fn verdict(services: &[ServiceResult], clock: Option<&Clock>) -> String {
    let named = |status: Status| -> Vec<String> {
        services
            .iter()
            .filter(|s| s.status == status)
            .map(|s| s.service.name.clone())
            .collect()
    };
    let (failed, warned) = (named(Status::Fail), named(Status::Warn));
    let n = services.len();
    let mut parts = Vec::new();
    if !failed.is_empty() {
        parts.push(format!(
            "{} of {n} service{} fail{}: {}",
            failed.len(),
            if n == 1 { "" } else { "s" },
            if failed.len() == 1 { "s" } else { "" },
            failed.join(", ")
        ));
    }
    if !warned.is_empty() {
        parts.push(format!("to look at: {}", warned.join(", ")));
    }
    if let Some(c) = clock.filter(|c| c.status > Status::Ok) {
        parts.push(format!("the clock: {}", c.text));
    }
    if parts.is_empty() {
        format!(
            "every service answers ({n} of {n}){}",
            clock
                .map(|c| format!(", clock {}", c.text))
                .unwrap_or_default()
        )
    } else {
        parts.join("; ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn a_profile() {
        let p = Profile::parse(
            r#"{
              "format": "hoplens-profile/1",
              "name": "Example Corp",
              "services": [
                { "name": "Domain controller", "host": "dc1.corp.example.com", "ports": [88, 389, 445, 636] },
                { "name": "Mail", "host": "mail.example.com", "ports": [587, 993, 587] },
                { "name": "Intranet", "url": "https://intranet.example.com:8443/status?x=1#top", "ports": [80] },
                { "name": "VPN", "url": "https://[2001:db8::1]", "tls": false }
              ]
            }"#,
        )
        .unwrap();
        assert_eq!(p.name.as_deref(), Some("Example Corp"));
        assert_eq!(p.services[1].ports, [587, 993], "duplicates dropped");
        let intranet = &p.services[2];
        assert_eq!(intranet.host, "intranet.example.com");
        assert_eq!(intranet.ports, [8443, 80]);
        assert_eq!(
            intranet.url,
            Some(Page {
                port: 8443,
                path: "/status?x=1".into()
            })
        );
        let vpn = &p.services[3];
        assert_eq!(
            (vpn.host.as_str(), vpn.ports.as_slice()),
            ("2001:db8::1", &[443u16][..])
        );
        assert!(!vpn.tls);
    }

    #[test]
    fn mistakes_in_a_profile() {
        let err = |s: &str| Profile::parse(s).unwrap_err();
        assert!(err("[]").contains("JSON object"));
        assert!(err(r#"{"services": []}"#).contains("1 to 32"));
        assert!(err(r#"{"format": "hoplens-profile/2", "services": []}"#).contains("format"));
        assert_eq!(
            err(r#"{"services": [{"name": "A", "host": "a", "port": 1}]}"#),
            "services[0]: unknown field \"port\" (fields: name, description, host, url, ports, tls)"
        );
        assert_eq!(
            err(r#"{"services": [{"name": "A", "host": "a"}]}"#),
            "services[0]: ports is required with host"
        );
        assert!(
            err(r#"{"services": [{"name": "A", "host": "a", "ports": [0]}]}"#)
                .contains("1 to 65535")
        );
        assert!(err(r#"{"services": [{"name": "A", "url": "http://a"}]}"#).contains("not https://"));
        assert!(
            err(r#"{"services": [{"name": "A", "host": "https://a", "ports": [443]}]}"#)
                .contains("is a URL")
        );
        assert!(
            err(r#"{"services": [{"name": "A", "host": "a:443", "ports": [443]}]}"#)
                .contains("ports go in ports")
        );
        assert!(err(r#"{"services": [{"host": "a", "ports": [1]}]}"#).contains("name is required"));
    }

    /// One loopback listener per port: open ones answer, `closed` is a port
    /// nothing listens on.
    fn listener() -> (TcpListener, u16) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        (l, port)
    }

    #[test]
    fn open_and_refused_ports() {
        let (open, port) = listener();
        let (gone, closed) = listener();
        drop(gone);
        let profile = Profile {
            name: None,
            services: vec![
                Service {
                    name: "Files".into(),
                    host: "127.0.0.1".into(),
                    ports: vec![port, closed],
                    url: None,
                    tls: true,
                },
                Service {
                    name: "Nowhere".into(),
                    host: "nowhere.invalid".into(),
                    ports: vec![445],
                    url: None,
                    tls: true,
                },
            ],
        };
        // Windows sends its SYN twice more after a reset, so a closed port
        // takes about two seconds to refuse there.
        let r = check(&profile, Duration::from_secs(3));
        drop(open);
        let files = &r.services[0];
        assert_eq!(files.status, Status::Fail);
        assert_eq!(
            files.summary,
            format!("127.0.0.1 (127.0.0.1): {closed} refused; {port} open")
        );
        assert!(files
            .advice
            .as_deref()
            .unwrap()
            .starts_with("Nothing listens"));
        assert_eq!(files.ports.len(), 2);
        let nowhere = &r.services[1];
        assert_eq!(nowhere.status, Status::Fail);
        assert!(nowhere.summary.starts_with("nowhere.invalid: no such name"));
        assert!(nowhere.advice.as_deref().unwrap().contains("VPN"));
        assert_eq!(r.status, Status::Fail);
        assert_eq!(r.verdict, "2 of 2 services fail: Files, Nowhere");
        assert!(r.clock.is_none());
    }

    /// A fake domain controller: LDAP's root DSE with a clock `skew`
    /// seconds off.
    fn domain_controller(skew: i64) -> (TcpListener, u16) {
        let (l, port) = listener();
        let server = l.try_clone().unwrap();
        thread::spawn(move || {
            // The port check's connection, then the clock's.
            for sock in server.incoming().take(2) {
                let mut sock = sock.unwrap();
                let mut head = [0u8; 2];
                if sock.read_exact(&mut head).is_err() {
                    continue;
                }
                let mut rest = vec![0u8; usize::from(head[1])];
                sock.read_exact(&mut rest).unwrap();
                let t = now_secs() as i64 + skew;
                let days = t.div_euclid(86_400);
                let secs = t.rem_euclid(86_400);
                let date = crate_date(days);
                let time = format!(
                    "{date}{:02}{:02}{:02}.0Z",
                    secs / 3600,
                    secs % 3600 / 60,
                    secs % 60
                );
                let value = time.as_bytes();
                let mut attr = vec![0x04, 11];
                attr.extend_from_slice(b"currentTime");
                attr.extend_from_slice(&[0x31, value.len() as u8 + 2, 0x04, value.len() as u8]);
                attr.extend_from_slice(value);
                let mut attrs = vec![0x30, attr.len() as u8];
                attrs.extend(attr);
                let mut entry = vec![0x04, 0x00, 0x30, attrs.len() as u8];
                entry.extend(attrs);
                let mut body = vec![0x02, 0x01, 0x02, 0x64, entry.len() as u8];
                body.extend(entry);
                let mut msg = vec![0x30, body.len() as u8];
                msg.extend(body);
                sock.write_all(&msg).unwrap();
            }
        });
        (l, port)
    }

    /// Days since 1970 as YYYYMMDD.
    fn crate_date(days: i64) -> String {
        hoplens_tls::date(days * 86_400).replace('-', "")
    }

    #[test]
    fn span_of_a_skew() {
        assert_eq!(span(42), "42 s");
        assert_eq!(span(-432), "7 min 12 s");
        assert_eq!(span(7_260), "2 h 1 min");
    }

    #[test]
    fn clock_results() {
        let ok = clock_result(2, "dc1", true);
        assert_eq!(ok.status, Status::Ok);
        assert_eq!(ok.text, "in sync with dc1 (domain controller, LDAP): +2 s");
        let behind = clock_result(432, "dc1", true);
        assert_eq!(behind.status, Status::Fail);
        assert!(behind.text.starts_with(
            "this device's clock is 7 min 12 s behind dc1 (domain controller, LDAP): Kerberos"
        ));
        let web = clock_result(-400, "intranet", false);
        assert_eq!(web.status, Status::Warn);
        assert_eq!(
            web.text,
            "this device's clock is 6 min 40 s ahead of intranet (its web server's Date)"
        );
    }

    #[test]
    fn the_clock_against_a_domain_controller() {
        let (_l, port) = domain_controller(-400);
        let services = vec![ServiceResult {
            service: Service {
                name: "DC".into(),
                host: "127.0.0.1".into(),
                ports: vec![port],
                url: None,
                tls: true,
            },
            status: Status::Ok,
            summary: String::new(),
            details: Vec::new(),
            advice: None,
            addresses: vec!["127.0.0.1".parse().unwrap()],
            ports: vec![PortResult {
                port,
                status: Status::Ok,
                connect: Some(Duration::from_millis(1)),
                text: String::new(),
                advice: None,
                tls: None,
                took: Duration::ZERO,
            }],
            elapsed: Duration::ZERO,
        }];
        let c = clock(&services, Duration::from_secs(2), &[port]).unwrap();
        assert!(c.domain_controller);
        assert!((399..=401).contains(&-c.skew_s), "{c:?}");
        assert_eq!(c.status, Status::Fail);
        assert!(
            c.text
                .contains("ahead of 127.0.0.1 (domain controller, LDAP)"),
            "{c:?}"
        );
    }
}
