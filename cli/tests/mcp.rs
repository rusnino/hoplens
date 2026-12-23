//! `hoplens mcp` as a client sees it: the real binary on stdin/stdout.
//! Offline: only the interfaces are asked for over the network stack.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

struct Server {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Server {
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_hoplens"))
            .arg("mcp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("hoplens mcp starts");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            stdin,
            stdout,
        }
    }

    fn send(&mut self, msg: Value) {
        writeln!(self.stdin, "{msg}").unwrap();
        self.stdin.flush().unwrap();
    }

    fn recv(&mut self) -> Value {
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}: {line:?}"))
    }

    fn call(&mut self, id: i64, method: &str, params: Value) -> Value {
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        let r = self.recv();
        assert_eq!(r["id"], id, "{r}");
        r
    }
}

#[test]
fn a_legacy_client_session() {
    let mut s = Server::start();
    let init = s.call(
        1,
        "initialize",
        json!({ "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } }),
    );
    assert_eq!(init["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(
        init["result"]["serverInfo"]["version"],
        env!("CARGO_PKG_VERSION")
    );
    s.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));

    let list = s.call(2, "tools/list", json!({}));
    assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 15);

    let r = s.call(
        3,
        "tools/call",
        json!({ "name": "network_interfaces", "arguments": {} }),
    );
    assert_eq!(r["result"]["isError"], false, "{r}");
    assert_eq!(
        r["result"]["structuredContent"]["format"],
        "hoplens-netinfo/1"
    );
    let text = r["result"]["content"][0]["text"].as_str().unwrap();
    assert!(serde_json::from_str::<Value>(text).is_ok());

    // This test's own listener, found with its PID by the child.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let r = s.call(
        6,
        "tools/call",
        json!({ "name": "local_sockets", "arguments": { "ports": [port], "listening": true, "protocol": "tcp" } }),
    );
    assert_eq!(r["result"]["isError"], false, "{r}");
    let found = &r["result"]["structuredContent"];
    assert_eq!(found["format"], "hoplens-sockets/1");
    assert_eq!(found["count"], 1, "{found}");
    assert_eq!(
        found["sockets"][0]["processes"][0]["pid"],
        std::process::id(),
        "{found}"
    );
    drop(listener);

    // An option where a host should be: refused before anything runs.
    let r = s.call(
        4,
        "tools/call",
        json!({ "name": "ping", "arguments": { "host": "--help" } }),
    );
    assert_eq!(r["result"]["isError"], true);

    // The CLI's own errors come back as tool errors.
    let r = s.call(5, "tools/call", json!({ "name": "dns_lookup", "arguments": { "name": "example.com", "servers": ["127.0.0.1:1"] } }));
    assert_eq!(r["result"]["isError"], true, "{r}");
    assert!(!r["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .is_empty());

    // A line that is not JSON.
    s.send(json!("ignored"));
    writeln!(s.stdin, "{{not json").unwrap();
    s.stdin.flush().unwrap();
    let r = s.recv();
    assert_eq!(r["error"]["code"], -32600, "{r}");
    let r = s.recv();
    assert_eq!(r["error"]["code"], -32700, "{r}");

    // Closing stdin ends the server.
    drop(s.stdin);
    let started = Instant::now();
    while s.child.try_wait().unwrap().is_none() {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "the server did not stop"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_stateless_client_session() {
    let mut s = Server::start();
    let meta = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {}
    });
    let d = s.call(1, "server/discover", json!({ "_meta": meta }));
    assert_eq!(d["result"]["resultType"], "complete");
    assert!(d["result"]["supportedVersions"]
        .as_array()
        .unwrap()
        .contains(&json!("2026-07-28")));
    let r = s.call(
        2,
        "tools/call",
        json!({ "_meta": meta, "name": "network_interfaces", "arguments": {} }),
    );
    assert_eq!(r["result"]["resultType"], "complete");
    assert_eq!(
        r["result"]["_meta"]["io.modelcontextprotocol/serverInfo"]["name"],
        "hoplens"
    );
    assert_eq!(r["result"]["isError"], false);
    let r = s.call(
        3,
        "tools/list",
        json!({ "_meta": { "io.modelcontextprotocol/protocolVersion": "1900-01-01" } }),
    );
    assert_eq!(r["error"]["code"], -32022);
    let _ = s.child.kill();
}
