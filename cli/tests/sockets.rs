//! `hoplens sockets` as a user runs it: the real binary finds this test
//! process's own listener with its PID — no root needed on any system.

use std::net::TcpListener;
use std::process::Command;

use serde_json::Value;

fn hoplens(args: &[&str]) -> (Option<i32>, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_hoplens"))
        .args(args)
        .output()
        .expect("hoplens runs");
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

#[test]
fn finds_this_process_listening() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port().to_string();
    let me = std::process::id();

    let (code, out) = hoplens(&[
        "--json", "sockets", "--listen", "--tcp", "-4", "--port", &port,
    ]);
    assert_eq!(code, Some(0), "{out}");
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["format"], "hoplens-sockets/1");
    assert_eq!(v["count"], 1, "{v}");
    let s = &v["sockets"][0];
    assert_eq!(s["protocol"], "tcp");
    assert_eq!(s["local_address"], "127.0.0.1");
    assert_eq!(s["local_port"].to_string(), port);
    assert_eq!(s["state"], "LISTEN");
    assert_eq!(s["remote_address"], Value::Null);
    assert_eq!(s["processes"][0]["pid"], me, "{s}");
    assert!(s["processes"][0]["name"].is_string(), "{s}");

    // The same as text, by PID and address.
    let (code, out) = hoplens(&["sockets", "-l", "-P", &me.to_string(), "127.0.0.1"]);
    assert_eq!(code, Some(0), "{out}");
    let line = out
        .lines()
        .find(|l| l.contains(&format!("127.0.0.1:{port} ")))
        .unwrap_or_else(|| panic!("{out}"));
    assert!(
        line.contains("LISTEN") && line.contains(&me.to_string()),
        "{line}"
    );
    drop(listener);
}

#[test]
fn nothing_matched_exits_with_1() {
    let (code, out) = hoplens(&["sockets", "--process", "no-such-process-of-hoplens"]);
    assert_eq!(code, Some(1), "{out}");
    assert!(out.contains("No socket matches."), "{out}");
}
