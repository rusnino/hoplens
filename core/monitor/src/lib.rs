//! Continuous path monitoring, PingPlotter-style.
//!
//! Every [`Monitor::round`] probes all TTLs of the path **in parallel** (one
//! Echo Request per hop) and feeds the result into per-hop statistics and a
//! bounded history used for timeline charts. The path length adapts: the
//! first round probes up to `max_hops`, later rounds stop at the TTL where the
//! target answers, and grow back if the target stops answering.
//!
//! All probes of a session belong to one Paris flow ([`PathFlow`]): the same
//! ICMP identifier and checksum at every hop and in every round, so per-flow
//! load balancers (ECMP) keep them on one path and each hop's graph follows
//! one router. Several routers at a hop then mean a route change or
//! per-packet balancing. A new session picks a new random flow, and may land
//! on another of the balanced paths.
//!
//! The probing function is injectable ([`Monitor::round_with`]) so the logic
//! is unit-tested without sockets.

use std::collections::VecDeque;
use std::io;
use std::net::IpAddr;
use std::time::Duration;

use hoplens_probe::{random_flow, FlowId, Outcome, PathFlow};
use hoplens_stats::HopStats;
use serde::Serialize;

#[derive(Debug, Clone)]
pub struct MonitorOptions {
    pub max_hops: u8,
    pub timeout: Duration,
    /// Samples kept per hop for charts.
    pub history: usize,
}

impl Default for MonitorOptions {
    fn default() -> Self {
        Self {
            max_hops: 30,
            timeout: Duration::from_secs(1),
            history: 300,
        }
    }
}

/// One hop being tracked.
#[derive(Debug, Clone)]
pub struct HopTrack {
    pub ttl: u8,
    pub stats: HopStats,
    /// Every address seen answering at this TTL, most recent first.
    pub addresses: Vec<IpAddr>,
    /// Newest last; `None` = no answer in that round.
    pub history: VecDeque<Option<Duration>>,
    pub last: Option<Outcome>,
}

impl HopTrack {
    fn new(ttl: u8) -> Self {
        Self {
            ttl,
            stats: HopStats::default(),
            addresses: Vec::new(),
            history: VecDeque::new(),
            last: None,
        }
    }

    /// Most recent responder.
    pub fn address(&self) -> Option<IpAddr> {
        self.addresses.first().copied()
    }
}

/// Something noteworthy that happened to the path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PathEvent {
    /// A different router answered at this TTL than before.
    RouteChange {
        round: u64,
        ttl: u8,
        from: IpAddr,
        to: IpAddr,
    },
    /// The target is now reached at a different hop count.
    PathLength { round: u64, from: u8, to: u8 },
}

pub struct Monitor {
    target: IpAddr,
    opts: MonitorOptions,
    hops: Vec<HopTrack>,
    /// TTLs probed in the next round: 1..=probe_len.
    probe_len: u8,
    /// TTL at which the target answered in the last round.
    target_ttl: Option<u8>,
    rounds: u64,
    seq: u16,
    events: Vec<PathEvent>,
    /// The session's flow id, and its socket once the first round opened it.
    flow: FlowId,
    path_flow: Option<PathFlow>,
}

impl Monitor {
    pub fn new(target: IpAddr, opts: MonitorOptions) -> Self {
        let max = opts.max_hops.max(1);
        Self {
            target,
            opts: MonitorOptions {
                max_hops: max,
                ..opts
            },
            hops: Vec::new(),
            probe_len: max,
            target_ttl: None,
            rounds: 0,
            seq: 1,
            events: Vec::new(),
            flow: random_flow(),
            path_flow: None,
        }
    }

    /// The ICMP identifier of this session's flow (on Linux and Android the
    /// kernel's choice if binding the random flow id failed).
    pub fn flow(&self) -> FlowId {
        self.path_flow
            .as_ref()
            .map_or(self.flow, PathFlow::identifier)
    }

    pub fn target(&self) -> IpAddr {
        self.target
    }

    pub fn rounds(&self) -> u64 {
        self.rounds
    }

    /// Tracked hops, TTL 1 first, ending at the target once it is reached.
    pub fn hops(&self) -> &[HopTrack] {
        &self.hops
    }

    pub fn target_ttl(&self) -> Option<u8> {
        self.target_ttl
    }

    pub fn events(&self) -> &[PathEvent] {
        &self.events
    }

    /// Probe every hop once, in parallel, over the session's flow (one ICMP
    /// socket for the whole session).
    pub fn round(&mut self) -> io::Result<()> {
        if self.path_flow.is_none() {
            self.path_flow = Some(PathFlow::open(self.target, self.flow)?);
        }
        let timeout = self.opts.timeout;
        let flow = self.path_flow.take().expect("opened above");
        let result = self.round_batch(|ttls, first_seq| flow.probe(ttls, first_seq, timeout));
        self.path_flow = Some(flow);
        result
    }

    /// Like [`round`](Self::round) with a custom prober `(ttl, seq) -> Outcome`,
    /// one call per hop, in parallel.
    pub fn round_with<F>(&mut self, probe: F) -> io::Result<()>
    where
        F: Fn(u8, u16) -> io::Result<Outcome> + Sync,
    {
        self.round_batch(|ttls, first_seq| {
            std::thread::scope(|s| {
                let probe = &probe;
                let handles: Vec<_> = ttls
                    .iter()
                    .enumerate()
                    .map(|(i, &ttl)| {
                        let seq = first_seq.wrapping_add(i as u16);
                        s.spawn(move || probe(ttl, seq))
                    })
                    .collect();
                handles
                    .into_iter()
                    .map(|h| h.join().expect("probe thread panicked"))
                    .collect::<io::Result<Vec<_>>>()
            })
        })
    }

    /// One round with a prober for the whole path: `(ttls, first_seq)` →
    /// one outcome per TTL, probe `i` with sequence number `first_seq + i`.
    pub fn round_batch<F>(&mut self, probe: F) -> io::Result<()>
    where
        F: FnOnce(&[u8], u16) -> io::Result<Vec<Outcome>>,
    {
        let n = self.probe_len;
        let first_seq = self.seq;
        self.seq = self.seq.wrapping_add(n.into());
        let ttls: Vec<u8> = (1..=n).collect();
        let outcomes = probe(&ttls, first_seq)?;
        self.rounds += 1;
        self.apply(outcomes);
        Ok(())
    }

    fn apply(&mut self, outcomes: Vec<Outcome>) {
        let reached = outcomes
            .iter()
            .position(|o| matches!(o, Outcome::EchoReply { .. } | Outcome::Unreachable { .. }))
            .map(|i| i as u8 + 1);

        // Hops beyond the target only echo the target again: ignore them.
        let keep = reached.unwrap_or(outcomes.len() as u8) as usize;
        while self.hops.len() < keep {
            let ttl = self.hops.len() as u8 + 1;
            self.hops.push(HopTrack::new(ttl));
        }

        for (track, outcome) in self.hops.iter_mut().zip(outcomes.into_iter().take(keep)) {
            let rtt = outcome.rtt();
            track.stats.record(rtt);
            track.history.push_back(rtt);
            if track.history.len() > self.opts.history {
                track.history.pop_front();
            }
            if let Some(addr) = outcome.from() {
                match track.addresses.first() {
                    Some(&prev) if prev != addr && self.rounds > 1 => {
                        self.events.push(PathEvent::RouteChange {
                            round: self.rounds,
                            ttl: track.ttl,
                            from: prev,
                            to: addr,
                        });
                    }
                    _ => {}
                }
                track.addresses.retain(|a| *a != addr);
                track.addresses.insert(0, addr);
            }
            track.last = Some(outcome);
        }

        match (self.target_ttl, reached) {
            (Some(old), Some(new)) if old != new => self.events.push(PathEvent::PathLength {
                round: self.rounds,
                from: old,
                to: new,
            }),
            _ => {}
        }
        if let Some(r) = reached {
            // Path got shorter: drop the tracks past the target.
            self.hops.truncate(r as usize);
            self.target_ttl = Some(r);
            self.probe_len = r;
        } else {
            // Target silent this round: keep the known hops, look further
            // next time in case the path got longer.
            self.probe_len = self.opts.max_hops;
        }
    }

    /// Session export as JSON (documented in docs/monitor.md).
    pub fn to_json(&self) -> String {
        let hops: Vec<HopJson> = self
            .hops
            .iter()
            .map(|h| HopJson {
                ttl: h.ttl,
                address: h.address(),
                addresses: h.addresses.clone(),
                sent: h.stats.sent(),
                received: h.stats.received(),
                loss_pct: h.stats.loss_pct(),
                min_ms: h.stats.min_ms(),
                avg_ms: h.stats.avg_ms(),
                max_ms: h.stats.max_ms(),
                stddev_ms: h.stats.stddev_ms(),
                jitter_ms: h.stats.jitter_ms(),
                p50_ms: h.stats.percentile_ms(50.0),
                p95_ms: h.stats.percentile_ms(95.0),
                p99_ms: h.stats.percentile_ms(99.0),
                history_ms: h
                    .history
                    .iter()
                    .map(|d| d.map(|d| d.as_secs_f64() * 1000.0))
                    .collect(),
            })
            .collect();
        serde_json::to_string_pretty(&SessionJson {
            format: "hoplens-monitor/1",
            target: self.target,
            // No flow on Windows (the system picks the identifier).
            flow: hoplens_probe::paris_flows().then(|| self.flow()),
            rounds: self.rounds,
            target_ttl: self.target_ttl,
            hops,
            events: &self.events,
        })
        .expect("monitor state always serializes")
    }
}

#[derive(Serialize)]
struct SessionJson<'a> {
    format: &'static str,
    target: IpAddr,
    /// ICMP identifier of the session's one flow (Paris): every probe
    /// carried it, with the same checksum. `null` on Windows, where the
    /// system picks the identifier.
    flow: Option<FlowId>,
    rounds: u64,
    target_ttl: Option<u8>,
    hops: Vec<HopJson>,
    events: &'a [PathEvent],
}

#[derive(Serialize)]
struct HopJson {
    ttl: u8,
    address: Option<IpAddr>,
    addresses: Vec<IpAddr>,
    sent: u64,
    received: u64,
    loss_pct: f64,
    min_ms: Option<f64>,
    avg_ms: Option<f64>,
    max_ms: Option<f64>,
    stddev_ms: Option<f64>,
    jitter_ms: Option<f64>,
    p50_ms: Option<f64>,
    p95_ms: Option<f64>,
    p99_ms: Option<f64>,
    history_ms: Vec<Option<f64>>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    fn te(addr: &str, ms: u64) -> Outcome {
        Outcome::TimeExceeded {
            from: ip(addr),
            rtt: Duration::from_millis(ms),
        }
    }

    fn echo(addr: &str, ms: u64) -> Outcome {
        Outcome::EchoReply {
            from: ip(addr),
            rtt: Duration::from_millis(ms),
        }
    }

    /// A fixed 3-hop path: r1, r2 (silent every other round), target.
    fn path(round: &AtomicUsize) -> impl Fn(u8, u16) -> io::Result<Outcome> + Sync + '_ {
        move |ttl, _seq| {
            let r = round.load(Ordering::SeqCst);
            Ok(match ttl {
                1 => te("10.0.0.1", 1),
                2 if r % 2 == 1 => Outcome::Timeout,
                2 => te("10.0.1.1", 5),
                _ => echo("192.0.2.9", 10),
            })
        }
    }

    fn opts() -> MonitorOptions {
        MonitorOptions {
            max_hops: 8,
            timeout: Duration::from_millis(10),
            history: 4,
        }
    }

    #[test]
    fn first_round_finds_the_target_and_shrinks_the_probe_range() {
        let round = AtomicUsize::new(0);
        let probed = AtomicUsize::new(0);
        let mut m = Monitor::new(ip("192.0.2.9"), opts());
        m.round_with(|ttl, seq| {
            probed.fetch_add(1, Ordering::SeqCst);
            path(&round)(ttl, seq)
        })
        .unwrap();
        assert_eq!(
            probed.load(Ordering::SeqCst),
            8,
            "first round probes max_hops"
        );
        assert_eq!(m.target_ttl(), Some(3));
        assert_eq!(m.hops().len(), 3);

        probed.store(0, Ordering::SeqCst);
        m.round_with(|ttl, seq| {
            probed.fetch_add(1, Ordering::SeqCst);
            path(&round)(ttl, seq)
        })
        .unwrap();
        assert_eq!(
            probed.load(Ordering::SeqCst),
            3,
            "later rounds stop at the target"
        );
    }

    #[test]
    fn stats_history_and_loss_per_hop() {
        let round = AtomicUsize::new(0);
        let mut m = Monitor::new(ip("192.0.2.9"), opts());
        for r in 0..6 {
            round.store(r, Ordering::SeqCst);
            m.round_with(path(&round)).unwrap();
        }
        assert_eq!(m.rounds(), 6);
        let h = m.hops();
        assert_eq!(h[0].stats.loss_pct(), 0.0);
        assert!((h[1].stats.loss_pct() - 50.0).abs() < 1e-9);
        assert_eq!(h[1].address(), Some(ip("10.0.1.1")));
        assert_eq!(h[2].stats.avg_ms(), Some(10.0));
        // History is capped at 4 samples, newest last.
        assert_eq!(h[1].history.len(), 4);
        assert_eq!(h[1].history.back().copied().flatten(), None); // round 5 was silent
        assert!(m.events().is_empty());
    }

    #[test]
    fn route_change_and_path_length_events() {
        let mut m = Monitor::new(ip("192.0.2.9"), opts());
        m.round_with(|ttl, _| {
            Ok(if ttl < 3 {
                te(&format!("10.0.0.{ttl}"), 1)
            } else {
                echo("192.0.2.9", 9)
            })
        })
        .unwrap();
        // Hop 2 now answers from another router, and the path grows by one.
        m.round_with(|ttl, _| {
            Ok(match ttl {
                1 => te("10.0.0.1", 1),
                2 => te("10.9.9.9", 2),
                3 => te("10.0.0.3", 3),
                _ => echo("192.0.2.9", 9),
            })
        })
        .unwrap();
        // The target was found at TTL 3 last round, so only 1..=3 were
        // probed. Hop 2 switched routers, and at TTL 3 a router now answers
        // where the target used to: both are route changes. TTL 3 gave Time
        // Exceeded → target not reached → next round looks up to max_hops.
        assert_eq!(
            m.events(),
            &[
                PathEvent::RouteChange {
                    round: 2,
                    ttl: 2,
                    from: ip("10.0.0.2"),
                    to: ip("10.9.9.9"),
                },
                PathEvent::RouteChange {
                    round: 2,
                    ttl: 3,
                    from: ip("192.0.2.9"),
                    to: ip("10.0.0.3"),
                },
            ]
        );
        m.round_with(|ttl, _| {
            Ok(match ttl {
                1 => te("10.0.0.1", 1),
                2 => te("10.9.9.9", 2),
                3 => te("10.0.0.3", 3),
                _ => echo("192.0.2.9", 9),
            })
        })
        .unwrap();
        assert_eq!(m.target_ttl(), Some(4));
        assert_eq!(m.hops().len(), 4);
        assert_eq!(
            m.events().last(),
            Some(&PathEvent::PathLength {
                round: 3,
                from: 3,
                to: 4,
            })
        );
        assert_eq!(m.hops()[1].addresses, vec![ip("10.9.9.9"), ip("10.0.0.2")]);
    }

    #[test]
    fn json_export_shape() {
        let round = AtomicUsize::new(0);
        let mut m = Monitor::new(ip("192.0.2.9"), opts());
        m.round_with(path(&round)).unwrap();
        let v: serde_json::Value = serde_json::from_str(&m.to_json()).unwrap();
        assert_eq!(v["format"], "hoplens-monitor/1");
        assert_eq!(v["target"], "192.0.2.9");
        assert_eq!(v["target_ttl"], 3);
        assert_eq!(v["hops"][0]["address"], "10.0.0.1");
        assert_eq!(v["hops"][2]["avg_ms"], 10.0);
        assert_eq!(v["hops"][0]["history_ms"][0], 1.0);
        // The session's one flow, in the ephemeral range; none on Windows.
        if !hoplens_probe::paris_flows() {
            assert!(v["flow"].is_null());
            return;
        }
        let flow = v["flow"].as_u64().unwrap();
        assert!((32768..=60999).contains(&flow), "{flow}");
        assert_eq!(flow, u64::from(m.flow()));
    }

    #[test]
    fn a_round_hands_the_whole_path_to_one_prober() {
        let round = AtomicUsize::new(0);
        let mut m = Monitor::new(ip("192.0.2.9"), opts());
        let mut calls = Vec::new();
        for _ in 0..2 {
            m.round_batch(|ttls, first_seq| {
                calls.push((ttls.to_vec(), first_seq));
                ttls.iter()
                    .enumerate()
                    .map(|(i, &ttl)| path(&round)(ttl, first_seq + i as u16))
                    .collect()
            })
            .unwrap();
            round.fetch_add(1, Ordering::SeqCst);
        }
        // Round 1 probes every TTL up to max_hops; round 2 stops at the
        // target, and its sequence numbers follow on.
        let max = opts().max_hops;
        assert_eq!(calls[0], ((1..=max).collect::<Vec<u8>>(), 1));
        assert_eq!(calls[1], (vec![1, 2, 3], 1 + u16::from(max)));
        assert_eq!(m.target_ttl(), Some(3));
    }

    #[test]
    fn sessions_pick_random_flows_in_the_ephemeral_range() {
        let flows: std::collections::BTreeSet<_> = (0..64)
            .map(|_| Monitor::new(ip("192.0.2.9"), opts()).flow())
            .collect();
        assert!(flows.iter().all(|f| (32768..=60999).contains(f)));
        assert!(flows.len() > 32, "{} distinct of 64", flows.len());
    }
}
