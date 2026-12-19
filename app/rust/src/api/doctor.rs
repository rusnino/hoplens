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
/// the platform's (phones have no resolv.conf); `time` and `os` go into the
/// JSON as the app writes them ("2026-12-19 10:15 +0500", "Android 15").
pub fn doctor_run(
    target: Option<String>,
    dns_servers: Vec<String>,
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
            proxy: &[],
        };
        let json = serde_json::to_string_pretty(&doctor::json::report_json(&report, &header))?;
        let _ = events.add(DoctorEvent {
            layer: None,
            report: Some(to_dart(&report, json)),
        });
        Ok(())
    })
}

fn to_dart(r: &doctor::Report, json: String) -> DoctorReport {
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
        json,
    }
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
