//! `hoplens doctor`: "why doesn't it work" — the network checked layer by
//! layer (`hoplens_doctor`), plus what only a desktop knows (proxy settings,
//! the hosts file, the OS), as text, a Markdown report for a ticket or JSON;
//! `--save` and `--compare` keep a run from when it worked and say what
//! changed since (`baseline.rs`).

use std::io::IsTerminal;
use std::net::IpAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use clap::Args;
use hoplens_doctor::{self as doctor, mask, Layer, Options, Report, Status, Step, Target};
use hoplens_lookup::hosts as hostsfile;
use serde::Serialize;

use crate::baseline::{self, Baseline, Change, Comparison};
use crate::target::seconds;

#[derive(Args, Debug)]
pub struct DoctorArgs {
    /// A host to check at the end, with its port: "example.com" (443),
    /// "mail.example.com:993", "[2001:db8::1]:22".
    #[arg(value_hint = clap::ValueHint::Hostname)]
    pub target: Option<String>,
    /// Print a report for a ticket (Markdown): the configuration and every
    /// result.
    #[arg(short = 'r', long)]
    pub report: bool,
    /// Hide this device's public IP addresses (private ones and the
    /// servers' stay: they help the reader).
    #[arg(long = "hide-addresses")]
    pub hide_addresses: bool,
    /// Skip the path MTU search.
    #[arg(long = "no-mtu")]
    pub no_mtu: bool,
    /// Also save this run (JSON) as a baseline to compare with later — when
    /// the network works.
    #[arg(long, value_name = "FILE", value_hint = clap::ValueHint::FilePath)]
    pub save: Option<PathBuf>,
    /// Say what changed since a saved run: addresses, VPN, gateway, DNS
    /// servers, proxy, provider, clock, and every layer whose result
    /// changed.
    #[arg(long, value_name = "FILE", value_hint = clap::ValueHint::FilePath)]
    pub compare: Option<PathBuf>,
    /// Seconds to wait for each probe, connection or answer.
    #[arg(short = 'W', long, default_value_t = 2.0)]
    pub timeout: f64,
}

#[derive(Serialize)]
struct StepJson<'a> {
    layer: &'static str,
    status: &'static str,
    summary: &'a str,
    details: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    advice: Option<&'a str>,
    elapsed_ms: f64,
}

#[derive(Serialize)]
struct InterfaceJson {
    name: String,
    addresses: Vec<String>,
}

#[derive(Serialize)]
struct FactsJson<'a> {
    interfaces: Vec<InterfaceJson>,
    vpn: &'a [String],
    gateway: Option<IpAddr>,
    dns_servers: &'a [IpAddr],
    proxy: &'a [String],
    public_v4: Option<IpAddr>,
    public_v6: Option<IpAddr>,
    asn: Option<&'a str>,
    /// The clock's source minus this device's clock, whole seconds.
    clock_skew_s: Option<i64>,
    /// The same to the millisecond (as precise as `clock_source` allows:
    /// NTP measures milliseconds, the HTTP `Date` header whole seconds).
    clock_skew_ms: Option<i64>,
    /// `ntp` or `http`.
    clock_source: Option<&'static str>,
    /// The NTP server, or the host whose `Date` header was read.
    clock_server: Option<&'a str>,
}

#[derive(Serialize)]
struct VerdictJson<'a> {
    layer: Option<&'static str>,
    status: &'static str,
    text: &'a str,
}

#[derive(Serialize)]
struct BaselineJson<'a> {
    file: &'a str,
    time: &'a str,
}

#[derive(Serialize)]
struct ReportJson<'a> {
    format: &'static str,
    time: String,
    host_name: Option<String>,
    os: String,
    hoplens: &'static str,
    duration_ms: f64,
    target: Option<String>,
    steps: Vec<StepJson<'a>>,
    facts: FactsJson<'a>,
    verdict: VerdictJson<'a>,
    /// With --compare: the saved run and what changed since.
    #[serde(skip_serializing_if = "Option::is_none")]
    baseline: Option<BaselineJson<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    changes: Option<&'a [Change]>,
}

/// The machine, for the report's header.
struct Context {
    /// How long the checks took.
    took: Duration,
    time: String,
    host_name: Option<String>,
    os: String,
    proxy: Vec<String>,
}

pub fn run(args: &DoctorArgs, json: bool) -> anyhow::Result<ExitCode> {
    let timeout = seconds(args.timeout, 0.2, "the timeout")?;
    let target = args.target.as_deref().map(parse_target).transpose()?;
    // A bad baseline fails before the checks, not after them.
    let before: Option<Baseline> = args.compare.as_deref().map(baseline::load).transpose()?;
    let opts = Options {
        target: target.clone(),
        timeout,
        mtu: !args.no_mtu,
    };
    let progress = !json && std::io::stderr().is_terminal();
    let started = Instant::now();
    let mut report = doctor::run(&opts, |layer| {
        if progress {
            eprint!("\r\x1b[2Kchecking {}…", layer.title().to_lowercase());
        }
    });
    if progress {
        eprint!("\r\x1b[2K");
    }
    if let Some(t) = &target {
        note_hosts_file(&mut report, &t.host);
    }
    let ctx = Context {
        took: started.elapsed(),
        time: local_time(),
        host_name: crate::hosts::own_host_name(),
        os: os_name(),
        proxy: proxy_settings(),
    };
    let now = serde_json::to_value(to_json(&report, &ctx, args.target.as_deref(), None))?;
    if let Some(path) = &args.save {
        // Unmasked: it stays on this device, and --compare needs the
        // addresses.
        std::fs::write(path, serde_json::to_string_pretty(&now)? + "\n")
            .map_err(|e| anyhow::anyhow!("cannot save {}: {e}", path.display()))?;
    }
    let comparison = match (&before, &args.compare) {
        (Some(old), Some(path)) => Some(Comparison {
            file: path.display().to_string(),
            time: old.time.clone(),
            changes: baseline::changes(
                old,
                &Baseline::from_json(&now).map_err(anyhow::Error::msg)?,
            ),
        }),
        _ => None,
    };
    let out = if json {
        serde_json::to_string_pretty(&to_json(
            &report,
            &ctx,
            args.target.as_deref(),
            comparison.as_ref(),
        ))?
    } else if args.report {
        markdown(&report, &ctx, args.target.as_deref(), comparison.as_ref())
    } else {
        text(&report, &ctx, comparison.as_ref())
    };
    let out = if args.hide_addresses {
        mask::mask_text(&out, &own_addresses(&report))
    } else {
        out
    };
    println!("{}", out.trim_end());
    Ok(if report.verdict.status == Status::Fail {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    })
}

/// This device's addresses: what --hide-addresses hides (the public ones).
fn own_addresses(report: &Report) -> Vec<IpAddr> {
    let f = &report.facts;
    f.interfaces
        .iter()
        .flat_map(|i| i.addrs.iter().map(|a| a.ip))
        .chain(f.public_v4)
        .chain(f.public_v6)
        .collect()
}

/// "host", "host:port", "[v6]:port" or a bare IPv6 address; port 443 by
/// default.
pub(crate) fn parse_target(s: &str) -> anyhow::Result<Target> {
    let s = s.trim();
    let (host, port) = if let Some(rest) = s.strip_prefix('[') {
        let (h, after) = rest
            .split_once(']')
            .ok_or_else(|| anyhow::anyhow!("\"{s}\": missing ']'"))?;
        (h, after.strip_prefix(':'))
    } else if s.matches(':').count() == 1 {
        let (h, p) = s.split_once(':').expect("one colon");
        (h, Some(p))
    } else {
        (s, None)
    };
    if host.is_empty() {
        anyhow::bail!("\"{s}\": no host");
    }
    let port = match port {
        Some(p) => p
            .parse::<u16>()
            .ok()
            .filter(|&p| p > 0)
            .ok_or_else(|| anyhow::anyhow!("\"{p}\" is not a port"))?,
        None => 443,
    };
    Ok(Target {
        host: host.to_owned(),
        port,
    })
}

/// The target's line in the hosts file, if it has one: a likely reason why
/// it resolves where it does.
fn note_hosts_file(report: &mut Report, host: &str) {
    let Ok(text) = std::fs::read_to_string(crate::hosts::DEFAULT_PATH) else {
        return;
    };
    let parsed = hostsfile::parse(&text);
    let found = hostsfile::entries_for(&parsed, host);
    let Some(first) = found.first() else { return };
    let kind = match hostsfile::kind(first, None) {
        hostsfile::EntryKind::Block => "blocks it",
        _ => "sets its address",
    };
    if let Some(step) = report.steps.iter_mut().find(|s| s.layer == Layer::Target) {
        step.details.insert(
            0,
            format!(
                "{} line {} {kind}: {}",
                crate::hosts::DEFAULT_PATH,
                first.line,
                first.ip
            ),
        );
    }
}

/// Proxy settings that apply to programs: environment variables, and on
/// macOS the system's (`scutil --proxy`).
fn proxy_settings() -> Vec<String> {
    let mut out = Vec::new();
    // The proxies themselves; NO_PROXY's exceptions would only fill the line.
    for name in ["HTTPS_PROXY", "HTTP_PROXY", "ALL_PROXY"] {
        let set = [name.to_owned(), name.to_lowercase()]
            .into_iter()
            .find_map(|var| {
                std::env::var(&var)
                    .ok()
                    .filter(|v| !v.trim().is_empty())
                    .map(|v| (var, v))
            });
        if let Some((var, v)) = set {
            out.push(format!("{var}={v}"));
        }
    }
    if cfg!(target_os = "macos") {
        if let Ok(o) = std::process::Command::new("scutil").arg("--proxy").output() {
            out.extend(parse_scutil_proxy(&String::from_utf8_lossy(&o.stdout)));
        }
    }
    if cfg!(windows) {
        let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings";
        if let Ok(o) = std::process::Command::new("reg")
            .args(["query", key])
            .output()
        {
            out.extend(parse_reg_proxy(&String::from_utf8_lossy(&o.stdout)));
        }
    }
    out
}

/// The proxy in `reg query` output of the Internet Settings key (Windows'
/// system proxy, the one browsers and WinINet use).
fn parse_reg_proxy(text: &str) -> Vec<String> {
    let value = |name: &str| {
        text.lines().find_map(|l| {
            let mut f = l.split_whitespace();
            (f.next()? == name).then_some(())?;
            let _type = f.next()?;
            Some(f.collect::<Vec<_>>().join(" "))
        })
    };
    let mut out = Vec::new();
    let enabled = value("ProxyEnable").is_some_and(|v| v.trim() == "0x1");
    if let (true, Some(server)) = (enabled, value("ProxyServer")) {
        out.push(format!("system proxy {server}"));
    }
    if let Some(pac) = value("AutoConfigURL").filter(|v| !v.is_empty()) {
        out.push(format!("system proxy auto-config (PAC) {pac}"));
    }
    out
}

/// The enabled proxies in `scutil --proxy` output.
fn parse_scutil_proxy(text: &str) -> Vec<String> {
    let value = |key: &str| {
        text.lines().find_map(|l| {
            let (k, v) = l.split_once(" : ")?;
            (k.trim() == key).then(|| v.trim().to_owned())
        })
    };
    let on = |key: &str| value(key).as_deref() == Some("1");
    let mut out = Vec::new();
    for (kind, enable, host, port) in [
        ("HTTP", "HTTPEnable", "HTTPProxy", "HTTPPort"),
        ("HTTPS", "HTTPSEnable", "HTTPSProxy", "HTTPSPort"),
        ("SOCKS", "SOCKSEnable", "SOCKSProxy", "SOCKSPort"),
    ] {
        if on(enable) {
            let port = value(port).map(|p| format!(":{p}")).unwrap_or_default();
            out.push(format!(
                "system {kind} proxy {}{port}",
                value(host).unwrap_or_default()
            ));
        }
    }
    if on("ProxyAutoConfigEnable") {
        out.push(format!(
            "system proxy auto-config (PAC) {}",
            value("ProxyAutoConfigURLString").unwrap_or_default()
        ));
    }
    if on("ProxyAutoDiscoveryEnable") {
        out.push("system proxy auto-discovery (WPAD)".to_owned());
    }
    out
}

/// "Microsoft Windows [Version 10.0.26100.2605]".
#[cfg(windows)]
fn os_name() -> String {
    std::process::Command::new("cmd")
        .args(["/c", "ver"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "Windows".to_owned())
}

/// "macOS 27.2.1", "Debian GNU/Linux 12 (bookworm), Linux 6.1.0".
#[cfg(unix)]
fn os_name() -> String {
    let kernel = uname();
    if cfg!(target_os = "macos") {
        let version = std::process::Command::new("sw_vers")
            .arg("-productVersion")
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .filter(|v| !v.is_empty());
        return match version {
            Some(v) => format!("macOS {v}"),
            None => kernel,
        };
    }
    let pretty = std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|t| {
            t.lines()
                .find_map(|l| l.strip_prefix("PRETTY_NAME="))
                .map(|v| v.trim_matches('"').to_owned())
        });
    match pretty {
        Some(p) => format!("{p}, {kernel}"),
        None => kernel,
    }
}

/// "Linux 6.1.0" from uname(2).
#[cfg(unix)]
fn uname() -> String {
    // SAFETY: utsname is plain data; uname fills it.
    let mut u: libc::utsname = unsafe { std::mem::zeroed() };
    if unsafe { libc::uname(&mut u) } != 0 {
        return std::env::consts::OS.to_owned();
    }
    let field = |f: &[libc::c_char]| {
        let bytes: Vec<u8> = f
            .iter()
            .take_while(|&&c| c != 0)
            .map(|&c| c as u8)
            .collect();
        String::from_utf8_lossy(&bytes).into_owned()
    };
    format!("{} {}", field(&u.sysname), field(&u.release))
}

/// Local time with its offset: "2026-12-16 19:58 +0500".
#[cfg(windows)]
fn local_time() -> String {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    // SAFETY: both calls fill structs we own.
    let (t, tz, zone) = unsafe {
        let mut t: SYSTEMTIME = std::mem::zeroed();
        GetLocalTime(&mut t);
        let mut tz: TIME_ZONE_INFORMATION = std::mem::zeroed();
        let zone = GetTimeZoneInformation(&mut tz);
        (t, tz, zone)
    };
    // UTC = local + bias, in minutes; 2 = TIME_ZONE_ID_DAYLIGHT.
    let bias = tz.Bias
        + if zone == 2 {
            tz.DaylightBias
        } else {
            tz.StandardBias
        };
    let offset = -bias;
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02} {}{:02}{:02}",
        t.wYear,
        t.wMonth,
        t.wDay,
        t.wHour,
        t.wMinute,
        if offset < 0 { '-' } else { '+' },
        offset.abs() / 60,
        offset.abs() % 60
    )
}

/// Local time with its offset: "2026-12-16 19:58 +0500".
#[cfg(unix)]
fn local_time() -> String {
    // SAFETY: time(NULL); localtime_r into our struct; strftime into our
    // buffer with its length.
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&now, &mut tm).is_null() {
            return String::new();
        }
        let mut buf = [0u8; 64];
        let n = libc::strftime(
            buf.as_mut_ptr().cast(),
            buf.len(),
            c"%Y-%m-%d %H:%M %z".as_ptr(),
            &tm,
        );
        String::from_utf8_lossy(&buf[..n]).into_owned()
    }
}

fn label(s: Status) -> &'static str {
    match s {
        Status::Ok => "ok",
        Status::Info => "info",
        Status::Skip => "skip",
        Status::Warn => "WARN",
        Status::Fail => "FAIL",
    }
}

fn interfaces_text(report: &Report) -> Vec<String> {
    report
        .facts
        .interfaces
        .iter()
        .filter_map(doctor::describe_interface)
        .collect()
}

fn text(report: &Report, ctx: &Context, since: Option<&Comparison>) -> String {
    let mut out = format!(
        "hoplens doctor · {} · {} · hoplens {} · {:.1} s\n",
        ctx.time,
        ctx.os,
        env!("CARGO_PKG_VERSION"),
        ctx.took.as_secs_f64()
    );
    let width = report
        .steps
        .iter()
        .map(|s| s.layer.title().len())
        .max()
        .unwrap_or(8);
    for s in &report.steps {
        out += &format!(
            "  {:<4}  {:<width$}  {}\n",
            label(s.status),
            s.layer.title(),
            s.summary
        );
        let pad = " ".repeat(width + 10);
        for d in &s.details {
            out += &format!("{pad}{d}\n");
        }
        if s.status == Status::Warn {
            if let Some(a) = &s.advice {
                out += &format!("{pad}→ {a}\n");
            }
        }
    }
    if !ctx.proxy.is_empty() {
        out += &format!("  Proxy: {}\n", ctx.proxy.join("; "));
    }
    if let Some(c) = since {
        out += &baseline::text(c);
    }
    out += &format!("Verdict: {}\n", report.verdict.text);
    out
}

fn markdown(
    report: &Report,
    ctx: &Context,
    target: Option<&str>,
    since: Option<&Comparison>,
) -> String {
    let f = &report.facts;
    let cell = |s: &str| s.replace('|', "\\|").replace('\n', " ");
    let ips = |v: &[IpAddr]| {
        if v.is_empty() {
            "-".to_owned()
        } else {
            v.iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        }
    };
    let mut rows: Vec<(&str, String)> = vec![
        ("Time", ctx.time.clone()),
        (
            "Device",
            match &ctx.host_name {
                Some(h) => format!("{h}, {}", ctx.os),
                None => ctx.os.clone(),
            },
        ),
        ("hoplens", env!("CARGO_PKG_VERSION").to_owned()),
        ("Checked in", format!("{:.1} s", ctx.took.as_secs_f64())),
        ("Interfaces", interfaces_text(report).join("; ")),
    ];
    if !f.vpn.is_empty() {
        rows.push(("VPN", f.vpn.join("; ")));
    }
    rows.push((
        "Gateway",
        f.gateway.map_or("-".to_owned(), |g| g.to_string()),
    ));
    rows.push(("DNS servers", ips(&f.dns_servers)));
    rows.push((
        "Proxy",
        if ctx.proxy.is_empty() {
            "none".to_owned()
        } else {
            ctx.proxy.join("; ")
        },
    ));
    rows.push((
        "Public IPv4",
        match (f.public_v4, &f.asn) {
            (Some(ip), Some(a)) => format!("{ip} ({a})"),
            (Some(ip), None) => ip.to_string(),
            _ => "-".to_owned(),
        },
    ));
    rows.push((
        "Public IPv6",
        f.public_v6.map_or("-".to_owned(), |i| i.to_string()),
    ));
    if let Some(t) = target {
        rows.push(("Host checked", t.to_owned()));
    }
    let mut out = String::from("## Network check (hoplens doctor)\n\n| | |\n|---|---|\n");
    for (k, v) in rows {
        out += &format!("| {k} | {} |\n", cell(&v));
    }
    out += &format!("\n**Verdict:** {}\n\n", report.verdict.text);
    out += "| Layer | Result | What was found |\n|---|---|---|\n";
    for s in &report.steps {
        let mut found = s.summary.clone();
        for d in &s.details {
            found += &format!("; {d}");
        }
        out += &format!(
            "| {} | {} | {} |\n",
            s.layer.title(),
            s.status.id(),
            cell(&found)
        );
    }
    let advice: Vec<&Step> = report
        .steps
        .iter()
        .filter(|s| matches!(s.status, Status::Warn | Status::Fail) && s.advice.is_some())
        .collect();
    if !advice.is_empty() {
        out += "\n**What to do**\n\n";
        for s in advice {
            out += &format!(
                "- {}: {}\n",
                s.layer.title(),
                s.advice.as_deref().unwrap_or_default()
            );
        }
    }
    if let Some(c) = since {
        out += &baseline::markdown(c);
    }
    out
}

fn to_json<'a>(
    report: &'a Report,
    ctx: &'a Context,
    target: Option<&str>,
    since: Option<&'a Comparison>,
) -> ReportJson<'a> {
    let f = &report.facts;
    ReportJson {
        format: "hoplens-doctor/1",
        time: ctx.time.clone(),
        host_name: ctx.host_name.clone(),
        os: ctx.os.clone(),
        hoplens: env!("CARGO_PKG_VERSION"),
        duration_ms: crate::text::ms(ctx.took),
        target: target.map(str::to_owned),
        steps: report
            .steps
            .iter()
            .map(|s| StepJson {
                layer: s.layer.id(),
                status: s.status.id(),
                summary: &s.summary,
                details: &s.details,
                advice: s.advice.as_deref(),
                elapsed_ms: crate::text::ms(s.elapsed),
            })
            .collect(),
        facts: FactsJson {
            interfaces: f
                .interfaces
                .iter()
                .map(|i| InterfaceJson {
                    name: i.name.clone(),
                    addresses: i
                        .addrs
                        .iter()
                        .map(|a| format!("{}/{}", a.ip, a.prefix_len))
                        .collect(),
                })
                .collect(),
            vpn: &f.vpn,
            gateway: f.gateway,
            dns_servers: &f.dns_servers,
            proxy: &ctx.proxy,
            public_v4: f.public_v4,
            public_v6: f.public_v6,
            asn: f.asn.as_deref(),
            clock_skew_s: f.clock.as_ref().map(|c| c.skew_s.round() as i64),
            clock_skew_ms: f.clock.as_ref().map(|c| (c.skew_s * 1000.0).round() as i64),
            clock_source: f.clock.as_ref().map(|c| c.source.id()),
            clock_server: f.clock.as_ref().map(|c| c.source.server()),
        },
        verdict: VerdictJson {
            layer: report.verdict.layer.map(Layer::id),
            status: report.verdict.status.id(),
            text: &report.verdict.text,
        },
        baseline: since.map(|c| BaselineJson {
            file: &c.file,
            time: &c.time,
        }),
        changes: since.map(|c| c.changes.as_slice()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets() {
        let t = |s: &str| {
            parse_target(s)
                .map(|t| (t.host, t.port))
                .map_err(|e| e.to_string())
        };
        assert_eq!(t("example.com"), Ok(("example.com".into(), 443)));
        assert_eq!(
            t("mail.example.com:993"),
            Ok(("mail.example.com".into(), 993))
        );
        assert_eq!(t("[2001:db8::1]:22"), Ok(("2001:db8::1".into(), 22)));
        assert_eq!(t("2001:db8::1"), Ok(("2001:db8::1".into(), 443)));
        assert!(t("example.com:http").is_err());
        assert!(t("example.com:0").is_err());
        assert!(t(":443").is_err());
    }

    #[test]
    fn windows_proxy_settings() {
        let out = "\r\nHKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings\r\n    \
                   ProxyEnable    REG_DWORD    0x1\r\n    ProxyServer    REG_SZ    proxy.corp.example:3128\r\n    \
                   AutoConfigURL    REG_SZ    http://wpad.corp.example/proxy.pac\r\n";
        assert_eq!(
            parse_reg_proxy(out),
            [
                "system proxy proxy.corp.example:3128",
                "system proxy auto-config (PAC) http://wpad.corp.example/proxy.pac"
            ]
        );
        let off = "    ProxyEnable    REG_DWORD    0x0\r\n    ProxyServer    REG_SZ    old.example:8080\r\n";
        assert!(parse_reg_proxy(off).is_empty());
    }

    #[test]
    fn macos_proxy_settings() {
        let out = "<dictionary> {\n  ExceptionsList : <array> {\n    0 : *.local\n  }\n  HTTPEnable : 1\n  HTTPPort : 3128\n  HTTPProxy : proxy.corp.example\n  HTTPSEnable : 0\n  ProxyAutoConfigEnable : 1\n  ProxyAutoConfigURLString : http://wpad.corp.example/proxy.pac\n}\n";
        assert_eq!(
            parse_scutil_proxy(out),
            [
                "system HTTP proxy proxy.corp.example:3128",
                "system proxy auto-config (PAC) http://wpad.corp.example/proxy.pac"
            ]
        );
        assert!(parse_scutil_proxy("<dictionary> {\n  HTTPEnable : 0\n}\n").is_empty());
    }

    #[test]
    fn json_names_the_clock_source() {
        let report = |clock| Report {
            steps: Vec::new(),
            facts: doctor::Facts {
                clock,
                ..doctor::Facts::default()
            },
            verdict: doctor::Verdict {
                layer: None,
                status: Status::Ok,
                text: "No problem found".into(),
            },
        };
        let ctx = Context {
            took: Duration::ZERO,
            time: "2026-12-17 12:00 +0500".into(),
            host_name: None,
            os: "test".into(),
            proxy: Vec::new(),
        };
        let facts = |r: &Report| {
            serde_json::to_value(to_json(r, &ctx, None, None)).unwrap()["facts"].clone()
        };

        let ntp = report(Some(doctor::Clock {
            skew_s: -0.6234,
            source: doctor::ClockSource::Ntp("time.cloudflare.com".into()),
        }));
        let f = facts(&ntp);
        assert_eq!(f["clock_skew_s"], -1);
        assert_eq!(f["clock_skew_ms"], -623);
        assert_eq!(f["clock_source"], "ntp");
        assert_eq!(f["clock_server"], "time.cloudflare.com");

        let http = report(Some(doctor::Clock {
            skew_s: 2.0,
            source: doctor::ClockSource::HttpDate("connectivitycheck.gstatic.com".into()),
        }));
        let f = facts(&http);
        assert_eq!(f["clock_skew_s"], 2);
        assert_eq!(f["clock_source"], "http");
        assert_eq!(f["clock_server"], "connectivitycheck.gstatic.com");

        let none = facts(&report(None));
        assert!(none["clock_skew_s"].is_null() && none["clock_source"].is_null());
    }
}
