//! Path monitor API for Dart — a stateful session over `hoplens-monitor`.

use std::net::IpAddr;
use std::time::Duration;

use anyhow::Context;
use flutter_rust_bridge::frb;
use hoplens_monitor::{Monitor, MonitorOptions, PathEvent};

/// Samples per hop sent to the UI for sparklines.
const CHART_SAMPLES: usize = 60;

/// A running monitor session. Lives in Rust; Dart holds a handle.
#[frb(opaque)]
pub struct PathMonitor {
    inner: Monitor,
}

pub struct MonitorHop {
    pub ttl: u8,
    /// Most recent responder.
    pub address: Option<String>,
    /// Distinct responders seen at this TTL (> 1 = load balancing or route change).
    pub address_count: u32,
    pub sent: u32,
    pub received: u32,
    pub loss_pct: f64,
    pub last_ms: Option<f64>,
    pub avg_ms: Option<f64>,
    pub min_ms: Option<f64>,
    pub max_ms: Option<f64>,
    pub jitter_ms: Option<f64>,
    pub p95_ms: Option<f64>,
    /// Up to the last 60 samples, oldest first; `None` = lost.
    pub history_ms: Vec<Option<f64>>,
}

pub struct MonitorEvent {
    pub round: u32,
    pub text: String,
}

pub struct MonitorSnapshot {
    pub rounds: u32,
    /// ICMP identifier of the session's one flow: every probe follows one
    /// path through per-flow load balancers (Paris).
    pub flow: u16,
    /// TTL at which the target answered in the last round.
    pub target_ttl: Option<u8>,
    pub hops: Vec<MonitorHop>,
    pub events: Vec<MonitorEvent>,
}

impl PathMonitor {
    /// Start a session for an IPv4 or IPv6 `target`.
    #[frb(sync)]
    pub fn new(target: String, max_hops: u8, timeout_ms: u32) -> anyhow::Result<PathMonitor> {
        let ip: IpAddr = target
            .trim()
            .parse()
            .with_context(|| format!("not an IP address: {target}"))?;
        Ok(PathMonitor {
            inner: Monitor::new(
                ip,
                MonitorOptions {
                    max_hops: max_hops.max(1),
                    timeout: Duration::from_millis(timeout_ms.into()),
                    history: 300,
                },
            ),
        })
    }

    /// Probe every hop once (in parallel) and return the updated state.
    pub fn round(&mut self) -> anyhow::Result<MonitorSnapshot> {
        self.inner.round().context("cannot open an ICMP socket")?;
        Ok(self.snapshot())
    }

    #[frb(sync)]
    pub fn snapshot(&self) -> MonitorSnapshot {
        let m = &self.inner;
        MonitorSnapshot {
            rounds: m.rounds() as u32,
            flow: m.flow(),
            target_ttl: m.target_ttl(),
            hops: m
                .hops()
                .iter()
                .map(|h| {
                    let skip = h.history.len().saturating_sub(CHART_SAMPLES);
                    MonitorHop {
                        ttl: h.ttl,
                        address: h.address().map(|a| a.to_string()),
                        address_count: h.addresses.len() as u32,
                        sent: h.stats.sent() as u32,
                        received: h.stats.received() as u32,
                        loss_pct: h.stats.loss_pct(),
                        last_ms: h.history.back().copied().flatten().map(ms),
                        avg_ms: h.stats.avg_ms(),
                        min_ms: h.stats.min_ms(),
                        max_ms: h.stats.max_ms(),
                        jitter_ms: h.stats.jitter_ms(),
                        p95_ms: h.stats.percentile_ms(95.0),
                        history_ms: h.history.iter().skip(skip).map(|d| d.map(ms)).collect(),
                    }
                })
                .collect(),
            events: m
                .events()
                .iter()
                .map(|e| match *e {
                    PathEvent::RouteChange {
                        round,
                        ttl,
                        from,
                        to,
                    } => MonitorEvent {
                        round: round as u32,
                        text: format!("Hop {ttl}: {from} → {to}"),
                    },
                    PathEvent::PathLength { round, from, to } => MonitorEvent {
                        round: round as u32,
                        text: format!("Path length {from} → {to} hops"),
                    },
                })
                .collect(),
        }
    }

    /// The whole session as JSON (format `hoplens-monitor/1`, see docs/monitor.md).
    #[frb(sync)]
    pub fn export_json(&self) -> String {
        self.inner.to_json()
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}
