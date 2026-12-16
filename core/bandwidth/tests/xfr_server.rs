//! Client tests against a real xfr server running in-process on loopback.
//! No internet and no root needed.

use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hoplens_bandwidth::{BandwidthTest, Direction, Protocol, TestOptions};

/// Start an xfr server (TCP, UDP and QUIC on one port) on a free port.
///
/// The port is free for TCP when picked, but xfr also binds UDP on it, and
/// another test's UDP socket may hold that number (macOS hands out TCP and
/// UDP from one ephemeral range). A server that exits before it accepts
/// connections is therefore retried on a fresh port, up to five times.
fn spawn_server(psk: Option<&str>) -> u16 {
    let mut last = String::new();
    for _ in 0..5 {
        match try_spawn_server(psk) {
            Ok(port) => return port,
            Err(e) => last = e,
        }
    }
    panic!("xfr server did not start: {last}");
}

fn try_spawn_server(psk: Option<&str>) -> Result<u16, String> {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let psk = psk.map(str::to_string);
    let (ended, server_ended) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let result = rt.block_on(async move {
            let config = xfr::ServerConfig {
                port,
                one_off: false,
                enable_quic: true,
                no_mdns: true,
                auth: xfr::auth::AuthConfig { psk },
                // Loopback v4 only: some CI/sandbox kernels have no IPv6.
                address_family: xfr::net::AddressFamily::V4Only,
                ..Default::default()
            };
            xfr::Server::new(config).run().await
        });
        let _ = ended.send(format!("port {port}: {result:?}"));
    });
    // Wait until the control port accepts connections.
    let deadline = Instant::now() + Duration::from_secs(10);
    while std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
        if let Ok(why) = server_ended.try_recv() {
            return Err(why);
        }
        if Instant::now() >= deadline {
            return Err(format!("port {port}: no answer in 10 s"));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(port)
}

fn opts(port: u16) -> TestOptions {
    TestOptions {
        host: "127.0.0.1".into(),
        port,
        duration: Duration::from_secs(2),
        ..Default::default()
    }
}

fn run(o: TestOptions) -> (hoplens_bandwidth::Summary, usize) {
    let updates = AtomicUsize::new(0);
    let s = BandwidthTest::new(o)
        .unwrap()
        .run(|p| {
            assert!(p.mbps >= 0.0);
            updates.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
    (s, updates.load(Ordering::SeqCst))
}

#[test]
fn tcp_download_and_upload() {
    let port = spawn_server(None);
    for direction in [Direction::Download, Direction::Upload] {
        let (s, updates) = run(TestOptions {
            direction,
            streams: 2,
            ..opts(port)
        });
        eprintln!(
            "TCP {direction:?}: {:.0} Mbit/s, {} updates",
            s.mbps, updates
        );
        assert!(s.mbps > 10.0, "{s:?}");
        assert!(s.bytes > 0);
        assert!(updates >= 1, "expected live progress");
        assert!(s.udp_loss_pct.is_none());
    }
}

#[test]
fn tcp_bidirectional_reports_both_directions() {
    let port = spawn_server(None);
    let (s, _) = run(TestOptions {
        direction: Direction::Bidir,
        ..opts(port)
    });
    eprintln!("TCP bidir: {s:?}");
    assert!(s.send_mbps.unwrap_or(0.0) > 1.0, "{s:?}");
    assert!(s.recv_mbps.unwrap_or(0.0) > 1.0, "{s:?}");
}

#[test]
#[cfg_attr(
    windows,
    ignore = "xfr paces UDP with sleeps: about 4 of 50 Mbit/s on Windows (ROADMAP.md, backlog)"
)]
fn udp_at_a_fixed_rate() {
    let port = spawn_server(None);
    let (s, _) = run(TestOptions {
        protocol: Protocol::Udp,
        bitrate_bps: Some(50_000_000),
        ..opts(port)
    });
    eprintln!("UDP 50M: {s:?}");
    // Loopback: close to the requested rate, with loss and jitter reported.
    assert!(s.mbps > 25.0 && s.mbps < 75.0, "{s:?}");
    assert!(s.udp_loss_pct.is_some(), "{s:?}");
    assert!(s.udp_jitter_ms.is_some(), "{s:?}");
}

#[test]
fn quic() {
    let port = spawn_server(None);
    let (s, _) = run(TestOptions {
        protocol: Protocol::Quic,
        ..opts(port)
    });
    eprintln!("QUIC: {:.0} Mbit/s", s.mbps);
    assert!(s.mbps > 1.0, "{s:?}");
}

#[test]
fn psk_is_required_and_accepted() {
    let port = spawn_server(Some("s3cret"));
    let wrong = BandwidthTest::new(TestOptions {
        psk: Some("nope".into()),
        ..opts(port)
    })
    .unwrap()
    .run(|_| {});
    assert!(wrong.is_err(), "wrong PSK must fail");

    let (s, _) = run(TestOptions {
        psk: Some("s3cret".into()),
        ..opts(port)
    });
    assert!(s.mbps > 1.0);
}

#[test]
fn unreachable_server_fails_fast() {
    let closed = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let started = Instant::now();
    let r = BandwidthTest::new(TestOptions {
        connect_timeout: Duration::from_secs(1),
        ..opts(closed)
    })
    .unwrap()
    .run(|_| {});
    assert!(r.is_err());
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn cancel_stops_a_long_test_early() {
    let port = spawn_server(None);
    let test = Arc::new(
        BandwidthTest::new(TestOptions {
            duration: Duration::from_secs(30),
            ..opts(port)
        })
        .unwrap(),
    );
    let seen = Arc::new(Mutex::new(0usize));
    let started = Instant::now();
    let runner = {
        let test = Arc::clone(&test);
        let seen = Arc::clone(&seen);
        std::thread::spawn(move || test.run(move |_| *seen.lock().unwrap() += 1))
    };
    // Cancel once the test is clearly running.
    while *seen.lock().unwrap() < 2 {
        assert!(started.elapsed() < Duration::from_secs(10), "no progress");
        std::thread::sleep(Duration::from_millis(50));
    }
    test.cancel();
    let result = runner.join().unwrap();
    eprintln!("cancelled after {:?}: {result:?}", started.elapsed());
    assert!(
        started.elapsed() < Duration::from_secs(15),
        "cancel did not stop the test"
    );
}
