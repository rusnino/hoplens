//! Per-hop statistics: loss, min/avg/max, standard deviation (Welford),
//! jitter and p50/p95/p99 over a sliding window of recent samples.
//!
//! The metric set mirrors what `ttl` (github.com/lance0/ttl) reports, so
//! sessions can be exported in a compatible shape later.

use std::collections::VecDeque;
use std::time::Duration;

/// Number of recent RTT samples kept for percentile calculation.
pub const DEFAULT_WINDOW: usize = 256;

#[derive(Debug, Clone)]
pub struct HopStats {
    sent: u64,
    received: u64,
    min_ms: f64,
    max_ms: f64,
    // Welford running mean / M2
    mean_ms: f64,
    m2: f64,
    // Jitter: mean absolute difference between consecutive replies (RFC 3550 style, unsmoothed)
    last_ms: Option<f64>,
    jitter_sum: f64,
    jitter_n: u64,
    window: VecDeque<f64>,
    window_cap: usize,
}

impl Default for HopStats {
    fn default() -> Self {
        Self::with_window(DEFAULT_WINDOW)
    }
}

impl HopStats {
    pub fn with_window(window_cap: usize) -> Self {
        assert!(window_cap > 0, "window must be non-empty");
        Self {
            sent: 0,
            received: 0,
            min_ms: f64::INFINITY,
            max_ms: 0.0,
            mean_ms: 0.0,
            m2: 0.0,
            last_ms: None,
            jitter_sum: 0.0,
            jitter_n: 0,
            window: VecDeque::with_capacity(window_cap),
            window_cap,
        }
    }

    /// Record one probe: `Some(rtt)` for a reply, `None` for a timeout.
    pub fn record(&mut self, rtt: Option<Duration>) {
        self.sent += 1;
        let Some(rtt) = rtt else { return };
        let ms = rtt.as_secs_f64() * 1000.0;
        self.received += 1;

        self.min_ms = self.min_ms.min(ms);
        self.max_ms = self.max_ms.max(ms);

        let n = self.received as f64;
        let delta = ms - self.mean_ms;
        self.mean_ms += delta / n;
        self.m2 += delta * (ms - self.mean_ms);

        if let Some(prev) = self.last_ms {
            self.jitter_sum += (ms - prev).abs();
            self.jitter_n += 1;
        }
        self.last_ms = Some(ms);

        if self.window.len() == self.window_cap {
            self.window.pop_front();
        }
        self.window.push_back(ms);
    }

    pub fn sent(&self) -> u64 {
        self.sent
    }

    pub fn received(&self) -> u64 {
        self.received
    }

    /// Loss in percent (0.0–100.0). 0.0 when nothing was sent yet.
    pub fn loss_pct(&self) -> f64 {
        if self.sent == 0 {
            return 0.0;
        }
        (self.sent - self.received) as f64 * 100.0 / self.sent as f64
    }

    pub fn min_ms(&self) -> Option<f64> {
        (self.received > 0).then_some(self.min_ms)
    }

    pub fn max_ms(&self) -> Option<f64> {
        (self.received > 0).then_some(self.max_ms)
    }

    pub fn avg_ms(&self) -> Option<f64> {
        (self.received > 0).then_some(self.mean_ms)
    }

    /// Sample standard deviation; `None` with fewer than two replies.
    pub fn stddev_ms(&self) -> Option<f64> {
        (self.received > 1).then(|| (self.m2 / (self.received - 1) as f64).sqrt())
    }

    pub fn jitter_ms(&self) -> Option<f64> {
        (self.jitter_n > 0).then(|| self.jitter_sum / self.jitter_n as f64)
    }

    /// Percentile over the sliding window, `p` in 0.0..=100.0 (nearest-rank).
    pub fn percentile_ms(&self, p: f64) -> Option<f64> {
        if self.window.is_empty() {
            return None;
        }
        let mut v: Vec<f64> = self.window.iter().copied().collect();
        v.sort_by(|a, b| a.total_cmp(b));
        let p = p.clamp(0.0, 100.0);
        let rank = ((p / 100.0) * v.len() as f64).ceil() as usize;
        Some(v[rank.saturating_sub(1).min(v.len() - 1)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(v: u64) -> Option<Duration> {
        Some(Duration::from_millis(v))
    }

    #[test]
    fn empty_stats() {
        let s = HopStats::default();
        assert_eq!(s.loss_pct(), 0.0);
        assert_eq!(s.avg_ms(), None);
        assert_eq!(s.stddev_ms(), None);
        assert_eq!(s.percentile_ms(50.0), None);
    }

    #[test]
    fn loss_and_basic_metrics() {
        let mut s = HopStats::default();
        for r in [ms(10), None, ms(20), ms(30), None] {
            s.record(r);
        }
        assert_eq!(s.sent(), 5);
        assert_eq!(s.received(), 3);
        assert!((s.loss_pct() - 40.0).abs() < 1e-9);
        assert_eq!(s.min_ms(), Some(10.0));
        assert_eq!(s.max_ms(), Some(30.0));
        assert!((s.avg_ms().unwrap() - 20.0).abs() < 1e-9);
        assert!((s.stddev_ms().unwrap() - 10.0).abs() < 1e-9);
        assert!((s.jitter_ms().unwrap() - 10.0).abs() < 1e-9);
    }

    #[test]
    fn percentiles_nearest_rank() {
        let mut s = HopStats::default();
        for v in 1..=100 {
            s.record(ms(v));
        }
        assert_eq!(s.percentile_ms(50.0), Some(50.0));
        assert_eq!(s.percentile_ms(95.0), Some(95.0));
        assert_eq!(s.percentile_ms(99.0), Some(99.0));
        assert_eq!(s.percentile_ms(0.0), Some(1.0));
    }

    #[test]
    fn window_slides() {
        let mut s = HopStats::with_window(3);
        for v in [100, 1, 2, 3] {
            s.record(ms(v));
        }
        // 100 fell out of the window, but stays in min/max/avg
        assert_eq!(s.percentile_ms(100.0), Some(3.0));
        assert_eq!(s.max_ms(), Some(100.0));
    }
}
