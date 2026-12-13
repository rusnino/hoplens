//! Bandwidth test API for Dart — a session over `hoplens-bandwidth` (xfr or
//! iperf3 servers).

use std::time::Duration;

use flutter_rust_bridge::frb;
use hoplens_bandwidth::{self as bw, Backend, BandwidthTest, Direction, Protocol, TestOptions};

use crate::frb_generated::StreamSink;
use crate::stream::errors_to_stream;

/// The server software: xfr (TCP, UDP, QUIC, PSK) or iperf3 (TCP, UDP; the
/// public servers).
pub enum BwServer {
    Xfr,
    Iperf3,
}

pub enum BwProtocol {
    Tcp,
    Udp,
    Quic,
}

pub enum BwDirection {
    /// Phone → server.
    Upload,
    /// Server → phone.
    Download,
    /// Both at once.
    Bidir,
}

pub struct BwProgress {
    pub elapsed_ms: u32,
    pub mbps: f64,
    pub send_mbps: Option<f64>,
    pub recv_mbps: Option<f64>,
    pub total_bytes: u64,
    pub rtt_ms: Option<f64>,
    pub retransmits: Option<u64>,
}

pub struct BwSummary {
    pub duration_ms: u32,
    pub bytes: u64,
    pub mbps: f64,
    pub send_mbps: Option<f64>,
    pub recv_mbps: Option<f64>,
    pub retransmits: Option<u64>,
    pub rtt_ms: Option<f64>,
    pub udp_loss_pct: Option<f64>,
    pub udp_jitter_ms: Option<f64>,
}

/// One event of a running test: live intervals, then a final result.
/// Errors arrive as an error on the Dart stream.
pub struct BwEvent {
    pub progress: Option<BwProgress>,
    /// Set on the last event only.
    pub result: Option<BwSummary>,
}

/// One configured test. `run` and `cancel` may be called concurrently.
#[frb(opaque)]
pub struct BandwidthSession {
    test: BandwidthTest,
}

impl BandwidthSession {
    /// `server` is "host", "host:port" or "[ipv6]:port" (default port 5201).
    /// `extra_ports`: more ports of an iperf3 server to try while one is
    /// busy (a public server's range).
    #[frb(sync)]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        kind: BwServer,
        server: String,
        extra_ports: Vec<u16>,
        protocol: BwProtocol,
        direction: BwDirection,
        streams: u8,
        duration_secs: u32,
        bitrate_mbps: Option<u32>,
        psk: Option<String>,
    ) -> anyhow::Result<BandwidthSession> {
        let (host, port) = bw::parse_server(&server)?;
        let test = BandwidthTest::new(TestOptions {
            host,
            port,
            protocol: match protocol {
                BwProtocol::Tcp => Protocol::Tcp,
                BwProtocol::Udp => Protocol::Udp,
                BwProtocol::Quic => Protocol::Quic,
            },
            direction: match direction {
                BwDirection::Upload => Direction::Upload,
                BwDirection::Download => Direction::Download,
                BwDirection::Bidir => Direction::Bidir,
            },
            streams,
            duration: Duration::from_secs(duration_secs.into()),
            bitrate_bps: bitrate_mbps.map(|m| u64::from(m) * 1_000_000),
            psk,
            connect_timeout: Duration::from_secs(5),
            backend: match kind {
                BwServer::Xfr => Backend::Xfr,
                BwServer::Iperf3 => Backend::Iperf3,
            },
            extra_ports,
        })?;
        Ok(BandwidthSession { test })
    }

    /// Run the test: a stream of live intervals ending with the result.
    pub fn run(&self, events: StreamSink<BwEvent>) -> anyhow::Result<()> {
        errors_to_stream(&events, || self.run_to(&events))
    }

    fn run_to(&self, events: &StreamSink<BwEvent>) -> anyhow::Result<()> {
        let s = self.test.run(|p| {
            // The Dart side may have stopped listening; the test goes on.
            let _ = events.add(BwEvent {
                result: None,
                progress: Some(BwProgress {
                    elapsed_ms: p.elapsed.as_millis() as u32,
                    mbps: p.mbps,
                    send_mbps: p.send_mbps,
                    recv_mbps: p.recv_mbps,
                    total_bytes: p.total_bytes,
                    rtt_ms: p.rtt_ms,
                    retransmits: p.retransmits,
                }),
            });
        })?;
        let summary = BwSummary {
            duration_ms: s.duration.as_millis() as u32,
            bytes: s.bytes,
            mbps: s.mbps,
            send_mbps: s.send_mbps,
            recv_mbps: s.recv_mbps,
            retransmits: s.retransmits,
            rtt_ms: s.rtt_ms,
            udp_loss_pct: s.udp_loss_pct,
            udp_jitter_ms: s.udp_jitter_ms,
        };
        let _ = events.add(BwEvent {
            progress: None,
            result: Some(summary),
        });
        Ok(())
    }

    /// Stop a running test early; `run` then returns the partial result.
    #[frb(sync)]
    pub fn cancel(&self) {
        self.test.cancel();
    }
}
