//! The iperf3 client against the real iperf3 server (ESnet iperf 3.x, used
//! only as a test peer). Needs the `iperf3` binary; gated by HOPLENS_IPERF3=1:
//!
//!     HOPLENS_IPERF3=1 cargo test -p hoplens-bandwidth --test iperf3

use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::Duration;

use hoplens_bandwidth::{Backend, BandwidthTest, Direction, Protocol, Summary, TestOptions};

fn enabled() -> bool {
    std::env::var("HOPLENS_IPERF3").as_deref() == Ok("1")
}

static NEXT_PORT: AtomicU16 = AtomicU16::new(15201);

/// `iperf3 -s` for one test on a fresh port; killed when dropped.
struct Server {
    child: Child,
    port: u16,
}

impl Server {
    fn start() -> Self {
        let port = NEXT_PORT.fetch_add(1, Ordering::Relaxed);
        let child = Command::new("iperf3")
            .args(["-s", "-1", "-B", "127.0.0.1", "-p", &port.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("iperf3 binary");
        // Wait until it listens.
        for _ in 0..50 {
            if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        // That probe connection counts as a (failed) client for `-1`; start
        // a fresh one-off server afterwards.
        let mut s = Self { child, port };
        s.restart();
        s
    }

    fn restart(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.child = Command::new("iperf3")
            .args(["-s", "-1", "-B", "127.0.0.1", "-p", &self.port.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("iperf3 binary");
        std::thread::sleep(Duration::from_millis(300));
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn opts(port: u16, direction: Direction, streams: u8) -> TestOptions {
    TestOptions {
        host: "127.0.0.1".into(),
        port,
        protocol: Protocol::Tcp,
        direction,
        streams,
        duration: Duration::from_secs(2),
        backend: Backend::Iperf3,
        ..TestOptions::default()
    }
}

fn run(o: TestOptions) -> (Summary, usize) {
    let test = BandwidthTest::new(o).unwrap();
    let mut ticks = 0;
    let s = test.run(|_| ticks += 1).unwrap();
    (s, ticks)
}

#[test]
fn upload_download_and_both() {
    if !enabled() {
        return;
    }
    for direction in [Direction::Upload, Direction::Download, Direction::Bidir] {
        let server = Server::start();
        let (s, ticks) = run(opts(server.port, direction, 1));
        assert!(s.mbps > 10.0, "{direction:?}: {s:?}");
        assert!(ticks >= 1, "{direction:?}: no progress");
        assert!((1.9..3.0).contains(&s.duration.as_secs_f64()), "{s:?}");
        if direction == Direction::Bidir {
            assert!(
                s.send_mbps.unwrap() > 10.0 && s.recv_mbps.unwrap() > 10.0,
                "{s:?}"
            );
        }
        // Retransmits of whoever sends: the phone's own TCP_INFO when it
        // uploads (Linux, Android), the server's count when it sends.
        let counted =
            direction != Direction::Upload || cfg!(any(target_os = "linux", target_os = "android"));
        assert_eq!(s.retransmits.is_some(), counted, "{direction:?}: {s:?}");
        assert!(s.rtt_ms.is_some_and(|r| r < 100.0), "{s:?}");
    }
}

#[test]
fn parallel_streams() {
    if !enabled() {
        return;
    }
    let server = Server::start();
    let (s, _) = run(opts(server.port, Direction::Download, 4));
    assert!(s.mbps > 10.0, "{s:?}");
}

/// A public server runs one test at a time: the client moves on to the next
/// port of the range while the first is busy.
#[test]
fn busy_port_moves_on() {
    if !enabled() {
        return;
    }
    let busy = Server::start();
    let free = Server::start();
    // Keep the first one busy with the real client.
    let mut other = Command::new("iperf3")
        .args(["-c", "127.0.0.1", "-p", &busy.port.to_string(), "-t", "4"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("iperf3 binary");
    std::thread::sleep(Duration::from_millis(500));
    let mut o = opts(busy.port, Direction::Download, 1);
    o.extra_ports = vec![free.port];
    let (s, _) = run(o);
    assert!(s.mbps > 10.0, "{s:?}");
    let _ = other.wait();
}

/// Servers that are not iperf3, or busy on every port, give plain errors
/// (no iperf3 binary needed).
#[test]
fn busy_and_foreign_servers_are_explained() {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    // Answers every cookie with ACCESS_DENIED, like a busy iperf3.
    let busy = TcpListener::bind("127.0.0.1:0").unwrap();
    let busy_port = busy.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut s in busy.incoming().flatten() {
            let mut cookie = [0u8; 37];
            let _ = s.read_exact(&mut cookie);
            let _ = s.write_all(&[0xff]);
        }
    });
    let mut o = opts(busy_port, Direction::Download, 1);
    o.extra_ports = vec![busy_port];
    let err = BandwidthTest::new(o).unwrap().run(|_| {}).unwrap_err();
    assert!(err.to_string().contains("busy"), "{err:#}");

    // Something else on the port.
    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    let other_port = other.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut s in other.incoming().flatten() {
            let _ = s.write_all(b"SSH-2.0-OpenSSH_9.6\r\n");
            // Hold the connection until the client closes it: closing with
            // its cookie unread resets it, and Windows reports the reset
            // before the client has read the banner.
            let _ = std::io::copy(&mut s, &mut std::io::sink());
        }
    });
    let err = BandwidthTest::new(opts(other_port, Direction::Upload, 1))
        .unwrap()
        .run(|_| {})
        .unwrap_err();
    assert!(err.to_string().contains("not an iperf3 server"), "{err:#}");
}

/// Stop ends the test early and still exchanges the results.
#[test]
fn stop_keeps_the_partial_result() {
    if !enabled() {
        return;
    }
    let server = Server::start();
    let mut o = opts(server.port, Direction::Download, 1);
    o.duration = Duration::from_secs(10);
    let test = std::sync::Arc::new(BandwidthTest::new(o).unwrap());
    let stopper = std::sync::Arc::clone(&test);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1500));
        stopper.cancel();
    });
    let s = test.run(|_| {}).unwrap();
    assert!(s.duration < Duration::from_secs(3), "{s:?}");
    assert!(s.mbps > 10.0, "{s:?}");
}

/// UDP at a fixed rate both ways: the rate holds, loss and jitter come back
/// (from the server for uploads).
#[test]
fn udp_up_and_down() {
    if !enabled() {
        return;
    }
    for direction in [Direction::Upload, Direction::Download, Direction::Bidir] {
        let server = Server::start();
        let mut o = opts(server.port, direction, 2);
        o.protocol = Protocol::Udp;
        o.bitrate_bps = Some(50_000_000);
        let (s, _) = run(o);
        let per_direction = if direction == Direction::Bidir {
            2.0
        } else {
            1.0
        };
        assert!(
            (35.0..65.0).contains(&(s.mbps / per_direction)),
            "{direction:?}: {s:?}"
        );
        let loss = s.udp_loss_pct.expect("loss");
        assert!(loss < 5.0, "{direction:?}: {s:?}");
        assert!(s.udp_jitter_ms.is_some(), "{direction:?}: {s:?}");
    }
}
