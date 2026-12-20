//! "Why doesn't it work" for Dart — an adapter over `hoplens-doctor`: the
//! layers checked in order with the first one that breaks named, the run as
//! `hoplens-doctor/1` JSON, and what changed since a run saved while the
//! network worked (`hoplens_doctor::baseline`, as `hoplens doctor
//! --compare`).

use std::net::IpAddr;
use std::time::{Duration, Instant};

use anyhow::anyhow;
use hoplens_doctor::{self as doctor, Layer};

use crate::frb_generated::StreamSink;
use crate::stream::errors_to_stream;

/// A layer of the check, in its order.
pub struct DoctorLayer {
    /// "interfaces", "gateway", "internet", "dns", "web", "ipv6", "mtu",
    /// "target".
    pub id: String,
    pub title: String,
}

/// One layer's result.
pub struct DoctorStep {
    pub layer: String,
    pub title: String,
    /// "ok", "info", "skip", "warn" or "fail".
    pub status: String,
    pub summary: String,
    pub details: Vec<String>,
    pub advice: Option<String>,
    pub elapsed_ms: f64,
}

pub struct DoctorReport {
    pub steps: Vec<DoctorStep>,
    /// The layer that breaks first; none when nothing fails.
    pub verdict_layer: Option<String>,
    pub verdict_status: String,
    pub verdict_text: String,
    /// "wlan0 192.168.1.23/24, 2a02:…/64 (3 addresses)".
    pub interfaces: Vec<String>,
    pub vpn: Vec<String>,
    pub gateway: Option<String>,
    pub dns_servers: Vec<String>,
    pub public_v4: Option<String>,
    pub public_v6: Option<String>,
    pub asn: Option<String>,
    /// "+0.02 s (NTP time.cloudflare.com)".
    pub clock: Option<String>,
    /// The phone's proxy settings, as the platform gave them.
    pub proxy: Vec<String>,
    /// The run as `hoplens-doctor/1`: what is shared, and what is kept as
    /// the run from when it worked.
    pub json: String,
}

/// A layer starting, then the report at the end.
pub struct DoctorEvent {
    pub layer: Option<String>,
    pub report: Option<DoctorReport>,
}

/// One difference since the saved run.
pub struct DoctorChange {
    pub what: String,
    pub before: String,
    pub after: String,
}

/// The layers, in the order they are checked.
#[flutter_rust_bridge::frb(sync)]
pub fn doctor_layers() -> Vec<DoctorLayer> {
    Layer::ALL
        .iter()
        .map(|l| DoctorLayer {
            id: l.id().into(),
            title: l.title().into(),
        })
        .collect()
}

/// Checks the network layer by layer and, with `target` ("example.com",
/// "mail.example.com:993", a URL), that host at the end. `dns_servers` are
/// the platform's (phones have no resolv.conf); `time`, `os` and `proxy`
/// (the platform's proxy settings, "system HTTP proxy 10.0.0.1:3128") go
/// into the JSON as the app writes them ("2026-12-19 10:15 +0500",
/// "Android 15").
pub fn doctor_run(
    target: Option<String>,
    dns_servers: Vec<String>,
    proxy: Vec<String>,
    time: String,
    os: String,
    events: StreamSink<DoctorEvent>,
) -> anyhow::Result<()> {
    errors_to_stream(&events, || {
        let typed = target
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_owned);
        let target = match &typed {
            Some(t) => {
                let t = hoplens_tls::Target::parse(t).map_err(|e| anyhow!(e))?;
                Some(doctor::Target {
                    host: t.host,
                    port: t.port,
                })
            }
            None => None,
        };
        let opts = doctor::Options {
            target,
            timeout: Duration::from_secs(2),
            mtu: true,
            dns_servers: Some(
                dns_servers
                    .iter()
                    .filter_map(|s| s.trim().split('%').next()?.parse::<IpAddr>().ok())
                    .collect(),
            ),
            trust: Some(crate::device_trust::trust()),
        };
        let started = Instant::now();
        let report = doctor::run(&opts, |layer| {
            let _ = events.add(DoctorEvent {
                layer: Some(layer.id().into()),
                report: None,
            });
        });
        let header = doctor::json::Header {
            time: &time,
            host_name: None,
            os: &os,
            hoplens: env!("CARGO_PKG_VERSION"),
            took: started.elapsed(),
            target: typed.as_deref(),
            proxy: &proxy,
        };
        let json = serde_json::to_string_pretty(&doctor::json::report_json(&report, &header))?;
        let _ = events.add(DoctorEvent {
            layer: None,
            report: Some(to_dart(&report, json, &proxy)),
        });
        Ok(())
    })
}

fn to_dart(r: &doctor::Report, json: String, proxy: &[String]) -> DoctorReport {
    let f = &r.facts;
    DoctorReport {
        steps: r
            .steps
            .iter()
            .map(|s| DoctorStep {
                layer: s.layer.id().into(),
                title: s.layer.title().into(),
                status: s.status.id().into(),
                summary: s.summary.clone(),
                details: s.details.clone(),
                advice: s.advice.clone(),
                elapsed_ms: s.elapsed.as_secs_f64() * 1000.0,
            })
            .collect(),
        verdict_layer: r.verdict.layer.map(|l| l.id().into()),
        verdict_status: r.verdict.status.id().into(),
        verdict_text: r.verdict.text.clone(),
        interfaces: f
            .interfaces
            .iter()
            .filter_map(doctor::describe_interface)
            .collect(),
        vpn: f.vpn.clone(),
        gateway: f.gateway.map(|g| g.to_string()),
        dns_servers: f.dns_servers.iter().map(ToString::to_string).collect(),
        public_v4: f.public_v4.map(|a| a.to_string()),
        public_v6: f.public_v6.map(|a| a.to_string()),
        asn: f.asn.clone(),
        clock: f.clock.as_ref().map(|c| {
            let src = match &c.source {
                doctor::ClockSource::Ntp(s) => format!("NTP {s}"),
                doctor::ClockSource::HttpDate(s) => format!("HTTP Date of {s}"),
            };
            format!("{:+.2} s ({src})", c.skew_s)
        }),
        proxy: proxy.to_vec(),
        json,
    }
}

/// A saved `hoplens-doctor/1` run read back for the screen: the phone's
/// own, or a file `hoplens doctor --save` wrote on a computer.
pub struct DoctorSaved {
    pub report: DoctorReport,
    /// "2026-12-16 19:58 +0500", as the run wrote it.
    pub time: String,
    /// The computer's name; none for a phone's run.
    pub host_name: Option<String>,
    /// "macOS 27.2.1", "Android 15".
    pub os: Option<String>,
    /// The host checked at the end.
    pub target: Option<String>,
}

/// Reads a saved run (`hoplens-doctor/1` JSON, also with the CLI's extra
/// fields) back into the report the screen shows. Errors name what is
/// wrong: not JSON, another format.
#[flutter_rust_bridge::frb(sync)]
pub fn doctor_open(json: String) -> anyhow::Result<DoctorSaved> {
    use serde_json::Value;
    let v: Value = serde_json::from_str(&json).map_err(|e| anyhow!("not JSON ({e})"))?;
    // The same check the comparison makes, so what opens also compares.
    doctor::baseline::Baseline::from_json(&v).map_err(|e| anyhow!("{e}"))?;
    let text = |v: &Value| v.as_str().map(str::to_owned);
    let texts = |v: &Value| -> Vec<String> {
        v.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    };
    let title = |id: &str| {
        Layer::ALL
            .iter()
            .find(|l| l.id() == id)
            .map_or_else(|| id.to_owned(), |l| l.title().to_owned())
    };
    let steps = v["steps"]
        .as_array()
        .map(|a| a.as_slice())
        .unwrap_or_default()
        .iter()
        .filter_map(|s| {
            let layer = s["layer"].as_str()?;
            Some(DoctorStep {
                layer: layer.into(),
                title: title(layer),
                status: text(&s["status"]).unwrap_or_else(|| "info".into()),
                summary: text(&s["summary"]).unwrap_or_default(),
                details: texts(&s["details"]),
                advice: text(&s["advice"]),
                elapsed_ms: s["elapsed_ms"].as_f64().unwrap_or(0.0),
            })
        })
        .collect();
    let f = &v["facts"];
    let interfaces = f["interfaces"]
        .as_array()
        .map(|a| a.as_slice())
        .unwrap_or_default()
        .iter()
        .filter_map(|i| {
            let addrs = texts(&i["addresses"])
                .iter()
                .filter_map(|a| {
                    let (ip, len) = a.split_once('/')?;
                    Some(hoplens_netinfo::IfAddr {
                        ip: ip.parse().ok()?,
                        prefix_len: len.parse().ok()?,
                    })
                })
                .collect();
            doctor::describe_interface(&hoplens_netinfo::Interface {
                name: i["name"].as_str()?.to_owned(),
                up: true,
                running: true,
                loopback: false,
                addrs,
            })
        })
        .collect();
    let clock = f["clock_skew_ms"].as_i64().map(|ms| {
        let server = f["clock_server"].as_str().unwrap_or("?");
        let src = match f["clock_source"].as_str() {
            Some("ntp") => format!("NTP {server}"),
            _ => format!("HTTP Date of {server}"),
        };
        format!("{:+.2} s ({src})", ms as f64 / 1000.0)
    });
    let verdict = &v["verdict"];
    let report = DoctorReport {
        steps,
        verdict_layer: text(&verdict["layer"]),
        verdict_status: text(&verdict["status"]).unwrap_or_else(|| "info".into()),
        verdict_text: text(&verdict["text"]).unwrap_or_default(),
        interfaces,
        vpn: texts(&f["vpn"]),
        gateway: text(&f["gateway"]),
        dns_servers: texts(&f["dns_servers"]),
        public_v4: text(&f["public_v4"]),
        public_v6: text(&f["public_v6"]),
        asn: text(&f["asn"]),
        clock,
        proxy: texts(&f["proxy"]),
        json: json.clone(),
    };
    Ok(DoctorSaved {
        report,
        time: text(&v["time"]).unwrap_or_default(),
        host_name: text(&v["host_name"]),
        os: text(&v["os"]),
        target: text(&v["target"]),
    })
}

/// What changed from the run saved while the network worked (`baseline`)
/// to this one (`now`), both `hoplens-doctor/1` JSON: configuration first,
/// then the layers whose result changed. Empty when nothing did.
#[flutter_rust_bridge::frb(sync)]
pub fn doctor_changes(baseline: String, now: String) -> anyhow::Result<Vec<DoctorChange>> {
    let read = |text: &str, which: &str| -> anyhow::Result<doctor::baseline::Baseline> {
        let v: serde_json::Value =
            serde_json::from_str(text).map_err(|e| anyhow!("{which}: not JSON ({e})"))?;
        doctor::baseline::Baseline::from_json(&v).map_err(|e| anyhow!("{which}: {e}"))
    };
    let old = read(&baseline, "the saved run")?;
    let new = read(&now, "this run")?;
    Ok(doctor::baseline::changes(&old, &new)
        .into_iter()
        .map(|c| DoctorChange {
            what: c.what,
            before: c.before,
            after: c.after,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A run as `hoplens doctor --save` writes it on a Mac, with the CLI's
    /// own fields beside the core's.
    const MAC_RUN: &str = r#"{
        "format": "hoplens-doctor/1", "time": "2026-12-16 19:58 +0500",
        "host_name": "ruslans-mac", "os": "macOS 27.2.1", "hoplens": "0.72.0",
        "duration_ms": 1234.5, "target": null,
        "steps": [
            {"layer": "gateway", "status": "ok", "summary": "192.168.1.1 answers",
             "details": [], "elapsed_ms": 3.5},
            {"layer": "dns", "status": "fail", "summary": "no answer",
             "details": ["1.1.1.1 answers"], "advice": "Restart the router.",
             "elapsed_ms": 2000.0}
        ],
        "facts": {
            "interfaces": [{"name": "en0", "addresses":
                ["192.168.1.5/24", "2a02:6b8::1/64", "2a02:6b8::2/64", "fe80::1/64"]}],
            "vpn": [], "gateway": "192.168.1.1", "dns_servers": ["192.168.1.1"],
            "proxy": ["system HTTP proxy 10.0.0.1:3128"],
            "public_v4": "203.0.113.7", "public_v6": null, "asn": "AS9198 KAZTELECOM",
            "clock_skew_s": 0, "clock_skew_ms": 20, "clock_source": "ntp",
            "clock_server": "time.cloudflare.com"
        },
        "verdict": {"layer": "dns", "status": "fail", "text": "DNS: no answer."},
        "hosts": []
    }"#;

    #[test]
    fn opens_a_computers_run() {
        let s = doctor_open(MAC_RUN.into()).unwrap();
        assert_eq!(s.host_name.as_deref(), Some("ruslans-mac"));
        assert_eq!(s.time, "2026-12-16 19:58 +0500");
        let r = &s.report;
        assert_eq!(r.steps.len(), 2);
        assert_eq!(r.steps[0].title, "Gateway");
        assert_eq!(r.steps[1].advice.as_deref(), Some("Restart the router."));
        assert_eq!(r.verdict_layer.as_deref(), Some("dns"));
        assert_eq!(
            r.interfaces,
            ["en0 192.168.1.5/24, 2a02:6b8::/64 (2 addresses)"]
        );
        assert_eq!(r.proxy, ["system HTTP proxy 10.0.0.1:3128"]);
        assert_eq!(
            r.clock.as_deref(),
            Some("+0.02 s (NTP time.cloudflare.com)")
        );
        assert_eq!(r.json, MAC_RUN);
    }

    #[test]
    fn refuses_what_is_not_a_run() {
        let e = doctor_open("{".into()).err().unwrap().to_string();
        assert!(e.starts_with("not JSON"), "{e}");
        let e = doctor_open(r#"{"format": "other"}"#.into())
            .err()
            .unwrap()
            .to_string();
        assert!(e.contains("hoplens-doctor/1"), "{e}");
    }
}
