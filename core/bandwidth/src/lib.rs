//! Bandwidth tests against an [xfr](https://github.com/lance0/xfr) server or
//! an iperf3 server (such as the public ones).
//!
//! xfr (MIT OR Apache-2.0) does the work for xfr servers; [`iperf3`] is this
//! crate's own client for the iperf3 protocol. Both get the same blocking,
//! runtime-free face for the app: [`BandwidthTest::run`] drives its own
//! Tokio runtime on the calling thread, reports progress through a callback
//! and can be stopped from another thread with [`BandwidthTest::cancel`].

mod iperf3;
mod tcpinfo;

use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context};
use tokio::sync::{mpsc, watch};

pub use xfr::{Direction, Protocol};

/// The server software a test talks to (their protocols differ).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Backend {
    #[default]
    Xfr,
    Iperf3,
}

/// Default xfr port (TCP control + data, UDP and QUIC).
pub const DEFAULT_PORT: u16 = 5201;

#[derive(Debug, Clone)]
pub struct TestOptions {
    pub host: String,
    pub port: u16,
    pub protocol: Protocol,
    pub direction: Direction,
    pub streams: u8,
    pub duration: Duration,
    /// Target rate in bits/s. UDP needs one; `None` = xfr's default.
    pub bitrate_bps: Option<u64>,
    /// Pre-shared key if the server runs with `--psk` (xfr only).
    pub psk: Option<String>,
    pub connect_timeout: Duration,
    pub backend: Backend,
    /// More ports to try when `port` is busy: an iperf3 server runs one
    /// test at a time, so public ones offer a range (e.g. 5201–5210).
    pub extra_ports: Vec<u16>,
}

impl Default for TestOptions {
    fn default() -> Self {
        Self {
            host: String::new(),
            port: DEFAULT_PORT,
            protocol: Protocol::Tcp,
            direction: Direction::Download,
            streams: 1,
            duration: Duration::from_secs(10),
            bitrate_bps: None,
            psk: None,
            connect_timeout: Duration::from_secs(5),
            backend: Backend::Xfr,
            extra_ports: Vec::new(),
        }
    }
}

/// `host`, `host:port`, `[v6]:port` or a bare IPv6 address → (host, port).
pub fn parse_server(input: &str) -> anyhow::Result<(String, u16)> {
    let s = input.trim();
    if s.is_empty() {
        bail!("enter the server address");
    }
    if let Some(rest) = s.strip_prefix('[') {
        let (host, tail) = rest
            .split_once(']')
            .context("missing ']' in IPv6 address")?;
        let port = match tail.strip_prefix(':') {
            Some(p) => p.parse().context("invalid port")?,
            None if tail.is_empty() => DEFAULT_PORT,
            None => bail!("unexpected text after ']'"),
        };
        return Ok((host.to_string(), port));
    }
    // More than one ':' without brackets = bare IPv6 address.
    if s.matches(':').count() > 1 {
        return Ok((s.to_string(), DEFAULT_PORT));
    }
    match s.rsplit_once(':') {
        Some((h, p)) => Ok((h.to_string(), p.parse().context("invalid port")?)),
        None => Ok((s.to_string(), DEFAULT_PORT)),
    }
}

/// One live update (about once per second).
#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    pub elapsed: Duration,
    /// Total for this interval across streams and directions.
    pub mbps: f64,
    pub send_mbps: Option<f64>,
    pub recv_mbps: Option<f64>,
    pub total_bytes: u64,
    pub rtt_ms: Option<f64>,
    pub retransmits: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub duration: Duration,
    pub bytes: u64,
    pub mbps: f64,
    /// Bidirectional tests: per direction, from the client's point of view.
    pub send_mbps: Option<f64>,
    pub recv_mbps: Option<f64>,
    /// TCP only (from TCP_INFO on the sending side).
    pub retransmits: Option<u64>,
    pub rtt_ms: Option<f64>,
    /// UDP only.
    pub udp_loss_pct: Option<f64>,
    pub udp_jitter_ms: Option<f64>,
}

pub struct BandwidthTest {
    inner: Inner,
}

enum Inner {
    Xfr(Arc<xfr::Client>),
    Iperf3 {
        opts: iperf3::Options,
        stop: watch::Sender<bool>,
    },
}

impl BandwidthTest {
    pub fn new(opts: TestOptions) -> anyhow::Result<Self> {
        if opts.streams == 0 {
            bail!("at least one stream is needed");
        }
        if opts.backend == Backend::Iperf3 {
            let mut ports = vec![opts.port];
            ports.extend(opts.extra_ports.iter().filter(|&&p| p != opts.port));
            return Ok(Self {
                inner: Inner::Iperf3 {
                    opts: iperf3::Options {
                        host: opts.host,
                        ports,
                        protocol: opts.protocol,
                        direction: opts.direction,
                        streams: opts.streams,
                        duration: opts.duration,
                        bitrate_bps: opts.bitrate_bps,
                        connect_timeout: opts.connect_timeout,
                    },
                    stop: watch::channel(false).0,
                },
            });
        }
        let config = xfr::ClientConfig {
            host: opts.host,
            port: opts.port,
            protocol: opts.protocol,
            direction: opts.direction,
            streams: opts.streams,
            duration: opts.duration,
            bitrate: opts.bitrate_bps,
            psk: opts.psk.filter(|p| !p.is_empty()),
            connect_timeout: Some(opts.connect_timeout),
            ..Default::default()
        };
        config.validate()?;
        Ok(Self {
            inner: Inner::Xfr(Arc::new(xfr::Client::new(config))),
        })
    }

    /// Run the test to completion (or until [`cancel`](Self::cancel)),
    /// calling `on_progress` for each interval. Blocks the calling thread.
    pub fn run<F>(&self, mut on_progress: F) -> anyhow::Result<Summary>
    where
        F: FnMut(Progress) + Send,
    {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .context("cannot start the async runtime")?;
        let client = match &self.inner {
            Inner::Xfr(c) => Arc::clone(c),
            Inner::Iperf3 { opts, stop } => {
                stop.send_replace(false);
                return rt.block_on(iperf3::run(opts, stop.subscribe(), on_progress));
            }
        };
        rt.block_on(async move {
            let (tx, mut rx) = mpsc::channel(64);
            let run = client.run(Some(tx));
            tokio::pin!(run);
            loop {
                tokio::select! {
                    result = &mut run => {
                        while let Ok(p) = rx.try_recv() {
                            on_progress(progress(&p));
                        }
                        return result.map(|r| summary(&r));
                    }
                    Some(p) = rx.recv() => on_progress(progress(&p)),
                }
            }
        })
    }

    /// Ask a running test to stop; [`run`](Self::run) then returns the
    /// partial result. A no-op when nothing is running.
    pub fn cancel(&self) {
        match &self.inner {
            Inner::Xfr(c) => {
                let _ = c.cancel();
            }
            Inner::Iperf3 { stop, .. } => {
                stop.send_replace(true);
            }
        }
    }
}

fn progress(p: &xfr::client::TestProgress) -> Progress {
    Progress {
        elapsed: Duration::from_millis(p.elapsed_ms),
        mbps: p.throughput_mbps,
        send_mbps: p.throughput_send_mbps,
        recv_mbps: p.throughput_recv_mbps,
        total_bytes: p.total_bytes,
        rtt_ms: p.rtt_us.map(|us| f64::from(us) / 1000.0),
        retransmits: p.total_retransmits,
    }
}

fn summary(r: &xfr::TestResult) -> Summary {
    let udp = r
        .udp_stats
        .as_ref()
        .or(r.udp_stats_recv.as_deref())
        .or(r.udp_stats_send.as_deref());
    Summary {
        duration: Duration::from_millis(r.duration_ms),
        bytes: r.bytes_total,
        mbps: r.throughput_mbps,
        send_mbps: r.throughput_send_mbps,
        recv_mbps: r.throughput_recv_mbps,
        retransmits: r.tcp_info.as_ref().map(|t| t.retransmits),
        rtt_ms: r.tcp_info.as_ref().map(|t| f64::from(t.rtt_us) / 1000.0),
        udp_loss_pct: udp.map(|u| u.lost_percent),
        udp_jitter_ms: udp.map(|u| u.jitter_ms),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_addresses() {
        let p = |s| parse_server(s).unwrap();
        assert_eq!(p("192.168.1.10"), ("192.168.1.10".into(), 5201));
        assert_eq!(p(" nas.lan:9000 "), ("nas.lan".into(), 9000));
        assert_eq!(p("[2001:db8::1]:5202"), ("2001:db8::1".into(), 5202));
        assert_eq!(p("[2001:db8::1]"), ("2001:db8::1".into(), 5201));
        assert_eq!(p("2001:db8::1"), ("2001:db8::1".into(), 5201));
        assert!(parse_server("").is_err());
        assert!(parse_server("host:notaport").is_err());
    }

    #[test]
    fn rejects_zero_streams() {
        let opts = TestOptions {
            host: "127.0.0.1".into(),
            streams: 0,
            ..Default::default()
        };
        assert!(BandwidthTest::new(opts).is_err());
    }
}
