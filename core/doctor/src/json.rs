//! The doctor's report as `hoplens-doctor/1` JSON: what `hoplens doctor
//! --json` prints and `--save` keeps, and what the app shares and keeps as
//! a run from when the network worked. One writer for both, so a baseline
//! saved by one reads in the other ([`crate::baseline`]).

use std::net::IpAddr;
use std::time::Duration;

use serde::Serialize;

use crate::{Layer, Report};

/// The format's name, in the report's `format` field.
pub const FORMAT: &str = "hoplens-doctor/1";

/// What the run knows besides the checks: the machine and the moment.
#[derive(Debug, Clone, Copy)]
pub struct Header<'a> {
    /// Local time of the run, as people read it: "2026-12-16 19:58 +0500".
    pub time: &'a str,
    /// This machine's name; none on a phone.
    pub host_name: Option<&'a str>,
    /// "macOS 27.2.1", "Android 15", "iOS 27.1".
    pub os: &'a str,
    /// The HopLens version that ran it.
    pub hoplens: &'a str,
    /// How long the checks took.
    pub took: Duration,
    /// The host checked at the end, as typed.
    pub target: Option<&'a str>,
    /// Proxy settings programs on this machine use (the desktop knows them).
    pub proxy: &'a [String],
}

#[derive(Serialize)]
pub struct StepJson<'a> {
    pub layer: &'static str,
    pub status: &'static str,
    pub summary: &'a str,
    pub details: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub advice: Option<&'a str>,
    pub elapsed_ms: f64,
}

#[derive(Serialize)]
pub struct InterfaceJson {
    pub name: String,
    pub addresses: Vec<String>,
}

#[derive(Serialize)]
pub struct FactsJson<'a> {
    pub interfaces: Vec<InterfaceJson>,
    pub vpn: &'a [String],
    pub gateway: Option<IpAddr>,
    pub dns_servers: &'a [IpAddr],
    pub proxy: &'a [String],
    pub public_v4: Option<IpAddr>,
    pub public_v6: Option<IpAddr>,
    pub asn: Option<&'a str>,
    /// The clock's source minus this device's clock, whole seconds.
    pub clock_skew_s: Option<i64>,
    /// The same to the millisecond (as precise as `clock_source` allows:
    /// NTP measures milliseconds, the HTTP `Date` header whole seconds).
    pub clock_skew_ms: Option<i64>,
    /// `ntp` or `http`.
    pub clock_source: Option<&'static str>,
    /// The NTP server, or the host whose `Date` header was read.
    pub clock_server: Option<&'a str>,
}

#[derive(Serialize)]
pub struct VerdictJson<'a> {
    pub layer: Option<&'static str>,
    pub status: &'static str,
    pub text: &'a str,
}

/// The report, ready for `serde_json`; a caller adds its own fields beside
/// it with `#[serde(flatten)]`.
#[derive(Serialize)]
pub struct ReportJson<'a> {
    pub format: &'static str,
    pub time: &'a str,
    pub host_name: Option<&'a str>,
    pub os: &'a str,
    pub hoplens: &'a str,
    pub duration_ms: f64,
    pub target: Option<&'a str>,
    pub steps: Vec<StepJson<'a>>,
    pub facts: FactsJson<'a>,
    pub verdict: VerdictJson<'a>,
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// The report with its header, as `hoplens-doctor/1`.
pub fn report_json<'a>(report: &'a Report, h: &Header<'a>) -> ReportJson<'a> {
    let f = &report.facts;
    ReportJson {
        format: FORMAT,
        time: h.time,
        host_name: h.host_name,
        os: h.os,
        hoplens: h.hoplens,
        duration_ms: ms(h.took),
        target: h.target,
        steps: report
            .steps
            .iter()
            .map(|s| StepJson {
                layer: s.layer.id(),
                status: s.status.id(),
                summary: &s.summary,
                details: &s.details,
                advice: s.advice.as_deref(),
                elapsed_ms: ms(s.elapsed),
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
            proxy: h.proxy,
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
    }
}
