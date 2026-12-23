//! `hoplens mcp`: the diagnostics as tools for AI agents, over the Model
//! Context Protocol on stdio (newline-delimited JSON-RPC 2.0).
//!
//! Both generations of the protocol are served: the stateless 2026-07-28
//! revision (`server/discover`, the version in every request's `_meta`,
//! `resultType` in every result) and the earlier ones with the `initialize`
//! handshake (2024-11-05 to 2025-11-25), which most clients still speak.
//!
//! A tool call runs this same program as a child (`hoplens --json <command>`):
//! the results are exactly the CLI's JSON (docs/cli.md), every call has a
//! time limit, and `notifications/cancelled` ends the child. Arguments are
//! checked and positional ones passed after `--`, so a host name can never
//! become an option. Everything is read-only and unprivileged.

use std::collections::HashMap;
use std::io::{BufRead, Read, Write};
use std::net::{IpAddr, SocketAddr};
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

/// The stateless revision.
pub const MODERN: &str = "2026-07-28";
/// Revisions with the `initialize` handshake, newest first.
pub const LEGACY: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const META_SERVER: &str = "io.modelcontextprotocol/serverInfo";
/// JSON-RPC and MCP error codes.
const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const UNSUPPORTED_VERSION: i64 = -32022;

const INSTRUCTIONS: &str = "Network diagnostics run from this machine (HopLens): ping, a traceroute report \
(every hop for several rounds on one path), path MTU, DNS, WHOIS, ASN, the public IP, the local interfaces, \
a TCP port scan, the hosts file, this machine's own sockets with the process that holds each (who listens on a \
port, which program talks to an address) and `doctor`, which checks interfaces, gateway, internet, DNS, captive \
portal, IPv6 and path MTU in order and names the first layer that fails. Start with `doctor` when something does \
not work. Results are JSON. No root is needed; on Linux ping and traceroute need unprivileged ICMP \
(sysctl net.ipv4.ping_group_range).";

/// Every protocol version served, newest first.
pub fn supported() -> Vec<&'static str> {
    std::iter::once(MODERN).chain(LEGACY).collect()
}

fn server_info() -> Value {
    json!({
        "name": "hoplens",
        "title": "HopLens",
        "version": env!("CARGO_PKG_VERSION"),
        "description": "Network diagnostics: ping, traceroute, path MTU, DNS, WHOIS, ports, doctor",
        "websiteUrl": "https://github.com/rusnino/hoplens"
    })
}

/// What a request asks of the server loop.
#[derive(Debug, PartialEq)]
pub enum Action {
    Reply(Value),
    /// Run a tool and reply to `id` with its result.
    Call {
        id: Value,
        invocation: Invocation,
        version: String,
    },
    /// End the call with this request id (no reply to it).
    Cancel(Value),
    Nothing,
}

/// The command line of a tool call and its time limit.
#[derive(Debug, Clone, PartialEq)]
pub struct Invocation {
    pub args: Vec<String>,
    pub limit: Duration,
}

/// Protocol state: the version an `initialize` agreed on.
#[derive(Debug, Default)]
pub struct Session {
    legacy_version: Option<String>,
}

impl Session {
    /// The server's answer to one message.
    pub fn respond(&mut self, msg: &Value) -> Action {
        if msg.is_array() {
            return Action::Reply(error(
                Value::Null,
                INVALID_REQUEST,
                "batches are not supported",
                None,
            ));
        }
        let method = msg.get("method").and_then(Value::as_str);
        let id = msg.get("id").cloned();
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        let (method, id) = match (method, id) {
            (Some(m), None) => return self.notification(m, &params),
            (Some(m), Some(id)) => (m, id),
            // A response: this server sends no requests.
            (None, Some(_)) if msg.get("result").is_some() || msg.get("error").is_some() => {
                return Action::Nothing
            }
            _ => {
                return Action::Reply(error(
                    Value::Null,
                    INVALID_REQUEST,
                    "not a JSON-RPC request",
                    None,
                ))
            }
        };
        let requested = params
            .get("_meta")
            .and_then(|m| m.get(META_VERSION))
            .and_then(Value::as_str);
        let version = match requested {
            Some(v) if supported().contains(&v) => v.to_owned(),
            Some(v) => {
                return Action::Reply(error(
                    id,
                    UNSUPPORTED_VERSION,
                    "unsupported protocol version",
                    Some(json!({ "supported": supported(), "requested": v })),
                ))
            }
            None => self
                .legacy_version
                .clone()
                .unwrap_or_else(|| LEGACY[0].to_owned()),
        };
        let modern = version == MODERN;
        let result = match method {
            "initialize" => {
                let asked = params
                    .get("protocolVersion")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let agreed = if LEGACY.contains(&asked) {
                    asked
                } else {
                    LEGACY[0]
                };
                self.legacy_version = Some(agreed.to_owned());
                json!({
                    "protocolVersion": agreed,
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": server_info(),
                    "instructions": INSTRUCTIONS
                })
            }
            "ping" => json!({}),
            "server/discover" => json!({
                "supportedVersions": supported(),
                "capabilities": { "tools": { "listChanged": false } },
                "instructions": INSTRUCTIONS,
                "ttlMs": 3_600_000,
                "cacheScope": "public"
            }),
            "tools/list" => {
                let mut r =
                    json!({ "tools": tools().iter().map(Tool::describe).collect::<Vec<_>>() });
                if modern {
                    r["ttlMs"] = json!(3_600_000);
                    r["cacheScope"] = json!("public");
                }
                r
            }
            "tools/call" => {
                let name = params.get("name").and_then(Value::as_str).unwrap_or("");
                let Some(tool) = tools().into_iter().find(|t| t.name == name) else {
                    return Action::Reply(error(
                        id,
                        INVALID_PARAMS,
                        &format!("unknown tool: {name}"),
                        None,
                    ));
                };
                let empty = Map::new();
                let args = params
                    .get("arguments")
                    .and_then(Value::as_object)
                    .unwrap_or(&empty);
                return match (tool.build)(args) {
                    Ok(invocation) => Action::Call {
                        id,
                        invocation,
                        version,
                    },
                    // Bad arguments are a tool error the model can correct.
                    Err(e) => Action::Reply(reply(id, tool_error(&e), &version)),
                };
            }
            _ => {
                return Action::Reply(error(
                    id,
                    METHOD_NOT_FOUND,
                    &format!("method not found: {method}"),
                    None,
                ))
            }
        };
        Action::Reply(reply(id, result, &version))
    }

    fn notification(&mut self, method: &str, params: &Value) -> Action {
        match method {
            "notifications/cancelled" => params
                .get("requestId")
                .cloned()
                .map_or(Action::Nothing, Action::Cancel),
            // notifications/initialized and anything else: nothing to do.
            _ => Action::Nothing,
        }
    }
}

/// A successful response; the 2026-07-28 revision adds `resultType` and the
/// server's identity.
fn reply(id: Value, mut result: Value, version: &str) -> Value {
    if version == MODERN {
        result["resultType"] = json!("complete");
        result["_meta"] = json!({ META_SERVER: server_info() });
    }
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn error(id: Value, code: i64, message: &str, data: Option<Value>) -> Value {
    let mut e = json!({ "code": code, "message": message });
    if let Some(d) = data {
        e["data"] = d;
    }
    json!({ "jsonrpc": "2.0", "id": id, "error": e })
}

fn tool_error(text: &str) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "isError": true })
}

/// What a finished child left.
#[derive(Debug, Default)]
pub struct Output {
    pub status: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
}

/// A `tools/call` result from the child's output. The CLI exits with 1 when
/// a target never answered or a layer failed: that is a result, not an
/// error.
pub fn call_result(out: &Output, limit: Duration, version: &str) -> Value {
    if out.timed_out {
        return tool_error(&format!("no result within {} s", limit.as_secs()));
    }
    let parsed: Option<Value> = serde_json::from_str(&out.stdout).ok();
    match (out.status, parsed) {
        (Some(0 | 1), Some(v)) => {
            let mut r = json!({
                "content": [{ "type": "text", "text": v.to_string() }],
                "isError": false
            });
            // Structured results exist from 2025-06-18 on.
            if !matches!(version, "2025-03-26" | "2024-11-05") {
                r["structuredContent"] = v;
            }
            r
        }
        (status, _) => {
            let why = out.stderr.trim();
            tool_error(
                if why.is_empty() {
                    match status {
                        Some(code) => format!("failed (exit status {code})"),
                        None => "ended by a signal".to_owned(),
                    }
                } else {
                    why.to_owned()
                }
                .as_str(),
            )
        }
    }
}

/// The child of a call in flight, for cancellation.
type Slot = Arc<Mutex<Option<std::process::Child>>>;

/// Runs `hoplens --json <args>` within the limit; `slot` holds the child
/// while it runs (for cancellation).
fn execute(inv: &Invocation, slot: &Slot) -> Output {
    let exe = std::env::current_exe().unwrap_or_else(|_| "hoplens".into());
    let child = Command::new(exe)
        .arg("--json")
        .args(&inv.args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => {
            return Output {
                stderr: format!("cannot start hoplens: {e}"),
                ..Output::default()
            }
        }
    };
    let mut stdout = child.stdout.take().expect("piped");
    let mut stderr = child.stderr.take().expect("piped");
    *slot.lock().unwrap_or_else(|p| p.into_inner()) = Some(child);
    let out_reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stdout.read_to_string(&mut s);
        s
    });
    let err_reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s);
        s
    });
    let started = Instant::now();
    let mut timed_out = false;
    let status = loop {
        let mut guard = slot.lock().unwrap_or_else(|p| p.into_inner());
        let Some(child) = guard.as_mut() else {
            break None;
        };
        match child.try_wait() {
            Ok(Some(s)) => break s.code(),
            Ok(None) if started.elapsed() >= inv.limit => {
                timed_out = true;
                let _ = child.kill();
                break child.wait().ok().and_then(|s| s.code());
            }
            Ok(None) => {
                drop(guard);
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => break None,
        }
    };
    *slot.lock().unwrap_or_else(|p| p.into_inner()) = None;
    Output {
        status,
        stdout: out_reader.join().unwrap_or_default(),
        stderr: err_reader.join().unwrap_or_default(),
        timed_out,
    }
}

/// A call in flight: its child and whether it was cancelled.
struct Running {
    child: Slot,
    cancelled: Arc<AtomicBool>,
}

/// Serves MCP on stdin/stdout until stdin closes.
pub fn run() -> anyhow::Result<ExitCode> {
    let out = Arc::new(Mutex::new(std::io::stdout()));
    let running: Arc<Mutex<HashMap<String, Running>>> = Arc::default();
    let send = {
        let out = Arc::clone(&out);
        move |v: &Value| {
            let mut o = out.lock().unwrap_or_else(|p| p.into_inner());
            let _ = writeln!(o, "{v}");
            let _ = o.flush();
        }
    };
    let mut session = Session::default();
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let msg: Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(_) => {
                send(&error(Value::Null, PARSE_ERROR, "parse error", None));
                continue;
            }
        };
        match session.respond(&msg) {
            Action::Reply(v) => send(&v),
            Action::Nothing => {}
            Action::Cancel(id) => {
                if let Some(r) = running
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .get(&id.to_string())
                {
                    r.cancelled.store(true, Ordering::SeqCst);
                    kill(&r.child);
                }
            }
            Action::Call {
                id,
                invocation,
                version,
            } => {
                let key = id.to_string();
                let child: Slot = Arc::new(Mutex::new(None));
                let cancelled = Arc::new(AtomicBool::new(false));
                running.lock().unwrap_or_else(|p| p.into_inner()).insert(
                    key.clone(),
                    Running {
                        child: Arc::clone(&child),
                        cancelled: Arc::clone(&cancelled),
                    },
                );
                let running = Arc::clone(&running);
                let send = send.clone();
                std::thread::spawn(move || {
                    let output = execute(&invocation, &child);
                    running
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .remove(&key);
                    // A cancelled request gets no response.
                    if !cancelled.load(Ordering::SeqCst) {
                        send(&reply(
                            id,
                            call_result(&output, invocation.limit, &version),
                            &version,
                        ));
                    }
                });
            }
        }
    }
    // The client is gone: end what still runs.
    for r in running.lock().unwrap_or_else(|p| p.into_inner()).values() {
        kill(&r.child);
    }
    Ok(ExitCode::SUCCESS)
}

fn kill(slot: &Slot) {
    if let Some(child) = slot.lock().unwrap_or_else(|p| p.into_inner()).as_mut() {
        let _ = child.kill();
    }
}

/// One tool: its description for `tools/list` and how a call becomes a
/// command line.
pub struct Tool {
    pub name: &'static str,
    title: &'static str,
    description: &'static str,
    schema: Value,
    build: fn(&Map<String, Value>) -> Result<Invocation, String>,
}

impl Tool {
    fn describe(&self) -> Value {
        json!({
            "name": self.name,
            "title": self.title,
            "description": self.description,
            "inputSchema": self.schema,
            "annotations": {
                "title": self.title,
                "readOnlyHint": true,
                "destructiveHint": false,
                "idempotentHint": true,
                "openWorldHint": true
            }
        })
    }
}

fn host_schema(what: &str) -> Value {
    json!({ "type": "string", "description": what, "minLength": 1, "maxLength": 253 })
}

fn ip_version_schema() -> Value {
    json!({ "type": "integer", "enum": [4, 6], "description": "IP version to use for a host name (default: the system's choice)" })
}

/// The tools, in a fixed order.
pub fn tools() -> Vec<Tool> {
    vec![
        Tool {
            name: "doctor",
            title: "Why doesn't it work",
            description: "Checks this machine's network layer by layer — interfaces (DHCP, VPN), gateway, internet (TCP 443, ping), DNS (system resolver vs 1.1.1.1), web (captive portal, clock, HTTPS interception), IPv6, path MTU and optionally one host (with its TLS certificate on a TLS port) — and names the first layer that fails with what to do. Start here. Takes a few seconds.",
            schema: json!({
                "type": "object",
                "properties": {
                    "target": host_schema("A host to check at the end, with an optional port: example.com, mail.example.com:993, [2001:db8::1]:22"),
                    "mtu": { "type": "boolean", "description": "Search the path MTU (default true; a few seconds more)" },
                    "baseline": { "type": "string", "description": "Path of a run saved when the network worked (hoplens doctor --save FILE): the answer then says what changed since — addresses, VPN, gateway, DNS servers, proxy, provider, clock, and every layer whose result changed" }
                },
                "additionalProperties": false
            }),
            build: |a| {
                let mut args = vec!["doctor".to_owned()];
                if bool_arg(a, "mtu")? == Some(false) {
                    args.push("--no-mtu".into());
                }
                if let Some(path) = a.get("baseline") {
                    let path = path.as_str().map(str::trim).unwrap_or("");
                    if path.is_empty()
                        || path.starts_with('-')
                        || path.len() > 4096
                        || path.chars().any(char::is_control)
                    {
                        return Err("baseline: the path of a saved doctor run".into());
                    }
                    args.extend(["--compare".into(), path.to_owned()]);
                }
                if let Some(t) = text_arg(a, "target", 260)? {
                    args.extend(["--".into(), t]);
                }
                Ok(Invocation { args, limit: secs(120) })
            },
        },
        Tool {
            name: "ping",
            title: "Ping",
            description: "Sends ICMP Echo Requests to a host, one per second, and returns every reply and the loss, latency (min/avg/max/stddev, jitter) summary.",
            schema: json!({
                "type": "object",
                "properties": {
                    "host": host_schema("Host name or IP address"),
                    "count": { "type": "integer", "minimum": 1, "maximum": 30, "description": "Requests to send (default 4)" },
                    "ip_version": ip_version_schema()
                },
                "required": ["host"],
                "additionalProperties": false
            }),
            build: |a| {
                let count = int_arg(a, "count", 1, 30)?.unwrap_or(4);
                let mut args = vec!["ping".into(), "-c".into(), count.to_string()];
                args.extend(ip_version(a)?);
                args.extend(["--".into(), host_arg(a, "host")?]);
                Ok(Invocation { args, limit: secs(count as u64 + 15) })
            },
        },
        Tool {
            name: "traceroute",
            title: "Traceroute report",
            description: "Probes every hop to a host for several rounds along one path (a Paris flow), like `mtr --report`: per hop the address, name, AS, loss and latency, and path changes. Loss at an intermediate hop but not at the target is usually ICMP rate limiting.",
            schema: json!({
                "type": "object",
                "properties": {
                    "host": host_schema("Host name or IP address"),
                    "rounds": { "type": "integer", "minimum": 1, "maximum": 30, "description": "Rounds, one per second (default 5)" },
                    "max_hops": { "type": "integer", "minimum": 1, "maximum": 64, "description": "Maximum hops (default 30)" },
                    "lookup": { "type": "boolean", "description": "Look up the routers' names and AS (default true)" },
                    "ip_version": ip_version_schema()
                },
                "required": ["host"],
                "additionalProperties": false
            }),
            build: |a| {
                let rounds = int_arg(a, "rounds", 1, 30)?.unwrap_or(5);
                let hops = int_arg(a, "max_hops", 1, 64)?.unwrap_or(30);
                let mut args = vec![
                    "trace".into(),
                    "-c".into(),
                    rounds.to_string(),
                    "-m".into(),
                    hops.to_string(),
                ];
                if bool_arg(a, "lookup")? == Some(false) {
                    args.push("-n".into());
                }
                args.extend(ip_version(a)?);
                args.extend(["--".into(), host_arg(a, "host")?]);
                Ok(Invocation { args, limit: secs(rounds as u64 * 2 + 30) })
            },
        },
        Tool {
            name: "path_mtu",
            title: "Path MTU",
            description: "Finds the largest packet that reaches a host without fragmentation, which router limits it, and whether a router drops large packets silently (a black hole).",
            schema: json!({
                "type": "object",
                "properties": {
                    "host": host_schema("Host name or IP address"),
                    "ip_version": ip_version_schema()
                },
                "required": ["host"],
                "additionalProperties": false
            }),
            build: |a| {
                let mut args = vec!["mtu".into()];
                args.extend(ip_version(a)?);
                args.extend(["--".into(), host_arg(a, "host")?]);
                Ok(Invocation { args, limit: secs(60) })
            },
        },
        Tool {
            name: "dns_lookup",
            title: "DNS lookup",
            description: "Queries DNS servers directly (default 1.1.1.1, then 8.8.8.8) for one record type and returns the records, the server that answered and the time. For PTR, an IP address works as the name.",
            schema: json!({
                "type": "object",
                "properties": {
                    "name": host_schema("Name to look up"),
                    "type": { "type": "string", "enum": ["A", "AAAA", "CNAME", "MX", "NS", "TXT", "PTR", "SOA", "CAA", "SRV"], "description": "Record type (default A)" },
                    "servers": { "type": "array", "items": { "type": "string" }, "maxItems": 4, "description": "DNS servers to ask in order, as IP or IP:port (default 1.1.1.1, 8.8.8.8)" }
                },
                "required": ["name"],
                "additionalProperties": false
            }),
            build: |a| {
                let mut args = vec!["dns".into()];
                if let Some(list) = a.get("servers") {
                    let servers: Vec<String> = list
                        .as_array()
                        .ok_or("servers: a list of addresses")?
                        .iter()
                        .map(|s| {
                            let s = s.as_str().ok_or("servers: a list of addresses")?.trim();
                            (s.parse::<IpAddr>().is_ok() || s.parse::<SocketAddr>().is_ok())
                                .then(|| s.to_owned())
                                .ok_or(format!("servers: \"{s}\" is not an IP address"))
                        })
                        .collect::<Result<_, _>>()?;
                    if !servers.is_empty() {
                        args.extend(["-s".into(), servers.join(",")]);
                    }
                }
                let rtype = text_arg(a, "type", 5)?.unwrap_or_else(|| "A".into()).to_uppercase();
                const TYPES: [&str; 10] = ["A", "AAAA", "CNAME", "MX", "NS", "TXT", "PTR", "SOA", "CAA", "SRV"];
                if !TYPES.contains(&rtype.as_str()) {
                    return Err(format!("type: one of {}", TYPES.join(", ")));
                }
                args.extend(["--".into(), host_arg(a, "name")?, rtype]);
                Ok(Invocation { args, limit: secs(30) })
            },
        },
        Tool {
            name: "whois",
            title: "WHOIS",
            description: "WHOIS for a domain, an IP address or an AS number (AS13335), following referrals to the authoritative server.",
            schema: json!({
                "type": "object",
                "properties": { "query": host_schema("Domain, IP address or AS number") },
                "required": ["query"],
                "additionalProperties": false
            }),
            build: |a| {
                Ok(Invocation {
                    args: vec!["whois".into(), "--".into(), host_arg(a, "query")?],
                    limit: secs(30),
                })
            },
        },
        Tool {
            name: "asn_lookup",
            title: "ASN lookup",
            description: "The origin AS of an IP address: AS number and name, prefix, country, registry (Team Cymru).",
            schema: json!({
                "type": "object",
                "properties": { "ip": { "type": "string", "description": "IPv4 or IPv6 address" } },
                "required": ["ip"],
                "additionalProperties": false
            }),
            build: |a| {
                let ip = host_arg(a, "ip")?;
                ip.parse::<IpAddr>().map_err(|_| format!("ip: \"{ip}\" is not an IP address"))?;
                Ok(Invocation {
                    args: vec!["asn".into(), "--".into(), ip],
                    limit: secs(20),
                })
            },
        },
        Tool {
            name: "public_ip",
            title: "Public IP",
            description: "The public IPv4 and IPv6 addresses the internet sees for this machine, with the IPv4's AS.",
            schema: json!({
                "type": "object",
                "properties": { "ip_version": { "type": "integer", "enum": [4, 6], "description": "Only this IP version" } },
                "additionalProperties": false
            }),
            build: |a| {
                let mut args = vec!["myip".into()];
                args.extend(ip_version(a)?);
                Ok(Invocation { args, limit: secs(20) })
            },
        },
        Tool {
            name: "network_interfaces",
            title: "Network interfaces",
            description: "This machine's network interfaces, their state and addresses.",
            schema: json!({ "type": "object", "properties": {}, "additionalProperties": false }),
            build: |_| {
                Ok(Invocation {
                    args: vec!["netinfo".into()],
                    limit: secs(10),
                })
            },
        },
        Tool {
            name: "port_scan",
            title: "TCP port scan",
            description: "TCP connect scan of a host: which ports accept connections, refuse or do not answer; open web and TLS ports are then asked what they are (the HTTP status, server and redirect; the certificate's names, issuer, expiry and verdict). Only scan hosts you are allowed to.",
            schema: json!({
                "type": "object",
                "properties": {
                    "host": host_schema("Host name or IP address"),
                    "ports": { "type": "string", "description": "\"common\" (default), a list \"22,80,443\" or a range \"1-1024\" (at most 4096 ports)" },
                    "ip_version": ip_version_schema()
                },
                "required": ["host"],
                "additionalProperties": false
            }),
            build: |a| {
                let ports = text_arg(a, "ports", 200)?.unwrap_or_else(|| "common".into());
                if ports != "common" && !ports.chars().all(|c| c.is_ascii_digit() || c == ',' || c == '-') {
                    return Err("ports: \"common\", \"22,80,443\" or \"1-1024\"".into());
                }
                let mut args = vec!["ports".into(), "-p".into(), ports];
                args.extend(ip_version(a)?);
                args.extend(["--".into(), host_arg(a, "host")?]);
                Ok(Invocation { args, limit: secs(150) })
            },
        },
        Tool {
            name: "lan_scan",
            title: "LAN scan",
            description: "The devices on a local network this machine is on, as the HopLens app finds them: a ping sweep, TCP on addresses that ignore ping, each device's service ports and what it probably is (router, printer, NAS, Windows PC…), names from the network's DNS and NetBIOS, the first router, then the IPv6 neighbours that answer the all-nodes ping. By default the first Wi-Fi or Ethernet network (its /24); at most a /22. Only scan networks you are allowed to.",
            schema: json!({
                "type": "object",
                "properties": {
                    "network": { "type": "string", "description": "The IPv4 network, such as 192.168.1.0/24 (at most a /22); default: this machine's first local network" },
                    "interface": { "type": "string", "description": "Scan the network of this interface instead (en0, eth0, wlan0)" },
                    "ipv6": { "type": "boolean", "description": "Also ask the IPv6 neighbours (default true; not on Windows)" }
                },
                "additionalProperties": false
            }),
            build: |a| {
                let mut args = vec!["lan".into()];
                if bool_arg(a, "ipv6")? == Some(false) {
                    args.push("--no-ipv6".into());
                }
                let network = text_arg(a, "network", 20)?;
                let interface = text_arg(a, "interface", 40)?;
                match (network, interface) {
                    (Some(_), Some(_)) => return Err("network or interface, not both".into()),
                    (Some(n), None) => {
                        if !n.chars().all(|c| c.is_ascii_digit() || c == '.' || c == '/') {
                            return Err("network: an IPv4 network such as 192.168.1.0/24".into());
                        }
                        args.extend(["--".into(), n]);
                    }
                    (None, Some(i)) => args.extend(["-i".into(), i]),
                    (None, None) => {}
                }
                Ok(Invocation { args, limit: secs(150) })
            },
        },
        Tool {
            name: "tls_check",
            title: "TLS check",
            description: "Opens a TLS connection to a host and reports the protocol and cipher, the certificate chain (names, issuer, expiry), and whether the public web (Mozilla's roots) and this machine's trust store accept it: a certificate only this machine trusts means a company CA or HTTPS interception (antivirus, corporate proxy). Also the DNS, TCP and TLS times and, for a web server, the HTTP status and time to first byte. Mail, LDAP, FTP, XMPP, PostgreSQL and MySQL ports that upgrade with STARTTLS (25, 587, 143, 110, 389, 21, 5222, 5432, 3306) get it first, with the server's greeting, and whether the server refuses TLS or a firewall strips STARTTLS. Also the certificate's Certificate Transparency SCTs with their signatures checked against the browsers' log list, and a stapled OCSP answer with its signature (revoked is a finding). On request, which TLS versions (SSL 3.0 to 1.3) and cipher suites the server accepts, graded (versions), and whether the certificate's CA revoked it, asking its OCSP responder or CRL (revocation).",
            schema: json!({
                "type": "object",
                "properties": {
                    "host": host_schema("Host, host:port (443 by default) or a URL — https://, smtp(s)://, imap(s)://, pop3(s)://, ldap(s)://, ftp(s)://, postgres://, mysql:// (the scheme sets port and STARTTLS): example.com, mail.example.com:993, https://example.com/login, ldap://dc1.corp.example.com"),
                    "sni": host_schema("The name to send and check the certificate against, if not the host's"),
                    "http": { "type": "boolean", "description": "Send an HTTP request after the handshake (default true on web ports: 443, 4443, 5001, 6443, 8443, 9443, and https:// URLs)" },
                    "starttls": { "type": "string", "enum": ["auto", "none", "smtp", "imap", "pop3", "ldap", "ftp", "postgres", "xmpp", "mysql"], "description": "Upgrade a plain connection first with this protocol; none for TLS from the first byte (default auto: by the port)" },
                    "versions": { "type": "boolean", "description": "Also ask which versions and cipher suites the server accepts: 10 to 40 more connections, up to a minute (default false)" },
                    "revocation": { "type": "boolean", "description": "Also ask the certificate's CA whether it revoked it; the CA learns which certificate was asked about (default false)" },
                    "ip_version": ip_version_schema()
                },
                "required": ["host"],
                "additionalProperties": false
            }),
            build: |a| {
                let mut args = vec!["tls".into()];
                if a.contains_key("sni") {
                    args.extend(["--sni".into(), host_arg(a, "sni")?]);
                }
                if bool_arg(a, "http")? == Some(false) {
                    args.push("--no-http".into());
                }
                match a.get("starttls") {
                    None | Some(Value::Null) => {}
                    Some(Value::String(p)) if p == "auto" => {}
                    Some(Value::String(p)) if p == "none" || hoplens_tls::StartTls::from_id(p).is_some() => {
                        args.extend(["--starttls".into(), p.to_ascii_lowercase()]);
                    }
                    Some(_) => {
                        return Err("starttls: auto, none, smtp, imap, pop3, ldap, ftp, postgres, xmpp or mysql".into())
                    }
                }
                let mut limit = 30;
                if bool_arg(a, "versions")? == Some(true) {
                    args.push("--versions".into());
                    limit += 60;
                }
                if bool_arg(a, "revocation")? == Some(true) {
                    args.push("--revocation".into());
                    limit += 30;
                }
                args.extend(ip_version(a)?);
                args.extend(["--".into(), host_arg(a, "host")?]);
                Ok(Invocation { args, limit: secs(limit) })
            },
        },
        Tool {
            name: "service_check",
            title: "Company services check",
            description: "Checks the services a company profile lists (hoplens-profile/1, a JSON file from IT: a domain controller, mail, file server, VPN gateway, intranet pages) in one run: each name through the system resolver, every listed port, the certificate on TLS and STARTTLS ports (a company CA is fine), an https:// page's answer, and this machine's clock against the domain controller (Kerberos fails past 5 minutes). `hoplens check --example` prints a profile to start from.",
            schema: json!({
                "type": "object",
                "properties": {
                    "profile": { "type": "string", "description": "Path of the profile file on this machine" }
                },
                "required": ["profile"],
                "additionalProperties": false
            }),
            build: |a| {
                let path = a
                    .get("profile")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .ok_or("profile is required")?;
                // "-" would read the MCP connection itself as the profile.
                if path.is_empty() || path == "-" || path.len() > 4096 || path.chars().any(char::is_control) {
                    return Err("profile: the path of a profile file".into());
                }
                Ok(Invocation {
                    args: vec!["check".into(), "--".into(), path.to_owned()],
                    limit: secs(90),
                })
            },
        },
        Tool {
            name: "hosts_file",
            title: "Hosts file",
            description: "What the hosts file (/etc/hosts; on Windows drivers\\etc\\hosts) does: names it blocks, names whose DNS it overrides (compared with public DNS), conflicting and broken lines. With names: what the hosts file, the system resolver and public DNS each say about them.",
            schema: json!({
                "type": "object",
                "properties": {
                    "names": { "type": "array", "items": { "type": "string" }, "maxItems": 20, "description": "Names to check (optional)" }
                },
                "additionalProperties": false
            }),
            build: |a| {
                let mut args = vec!["hosts".into()];
                if let Some(list) = a.get("names") {
                    let names = list.as_array().ok_or("names: a list of host names")?;
                    if names.len() > 20 {
                        return Err("names: at most 20".into());
                    }
                    args.push("--".into());
                    for n in names {
                        let n = n.as_str().ok_or("names: a list of host names")?;
                        args.push(check_host(n, "names")?);
                    }
                }
                Ok(Invocation { args, limit: secs(60) })
            },
        },
        Tool {
            name: "local_sockets",
            title: "Local sockets and their processes",
            description: "This machine's own TCP and UDP sockets — listening ports and connections — with the local and remote address, the TCP state and the process that holds each (PID, name, executable path): what listens on a port, which program talks to an address. Without filters, every socket. Without root, other users' processes stay unnamed (Linux) or their sockets are missing (macOS); `note` says so. Exit status 1 (a result, count 0) when nothing matches.",
            schema: json!({
                "type": "object",
                "properties": {
                    "address": host_schema("Only sockets with this address at either end: an IP address (10.0.0.5 or 10.0.0.5:443), a network (10.0.0.0/8) or a host name"),
                    "ports": { "type": "array", "items": { "type": "integer", "minimum": 1, "maximum": 65535 }, "maxItems": 20, "description": "Only sockets with one of these ports at either end" },
                    "listening": { "type": "boolean", "description": "Only listening sockets: TCP in LISTEN, UDP not connected to one peer" },
                    "protocol": { "type": "string", "enum": ["tcp", "udp"], "description": "Only this protocol (default both)" },
                    "ip_version": { "type": "integer", "enum": [4, 6], "description": "Only IPv4 or only IPv6 sockets" },
                    "process": { "type": "string", "minLength": 1, "maxLength": 100, "description": "Only sockets of this process: a PID, or a name or part of one (case ignored)" }
                },
                "additionalProperties": false
            }),
            build: |a| {
                let mut args = vec!["sockets".to_owned()];
                if let Some(list) = a.get("ports") {
                    let list = list.as_array().ok_or("ports: a list of port numbers")?;
                    if list.len() > 20 {
                        return Err("ports: at most 20".into());
                    }
                    let ports: Vec<String> = list
                        .iter()
                        .map(|p| {
                            p.as_u64()
                                .filter(|p| (1..=65535).contains(p))
                                .map(|p| p.to_string())
                                .ok_or_else(|| "ports: whole numbers from 1 to 65535".to_owned())
                        })
                        .collect::<Result<_, _>>()?;
                    if !ports.is_empty() {
                        args.extend(["-p".into(), ports.join(",")]);
                    }
                }
                if bool_arg(a, "listening")? == Some(true) {
                    args.push("--listen".into());
                }
                match a.get("protocol") {
                    None | Some(Value::Null) => {}
                    Some(Value::String(p)) if p.eq_ignore_ascii_case("tcp") => args.push("--tcp".into()),
                    Some(Value::String(p)) if p.eq_ignore_ascii_case("udp") => args.push("--udp".into()),
                    Some(_) => return Err("protocol: tcp or udp".into()),
                }
                args.extend(ip_version(a)?);
                match a.get("process") {
                    None | Some(Value::Null) => {}
                    Some(Value::String(p))
                        if !p.trim().is_empty() && p.len() <= 100 && !p.chars().any(char::is_control) =>
                    {
                        // One argument: a value can never become an option.
                        args.push(format!("--process={}", p.trim()));
                    }
                    Some(_) => return Err("process: a PID or a process name".into()),
                }
                if let Some(address) = text_arg(a, "address", 260)? {
                    args.extend(["--".into(), address]);
                }
                Ok(Invocation { args, limit: secs(30) })
            },
        },
    ]
}

fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

/// A host name, address or query: no option look-alikes, no control
/// characters, no spaces.
fn check_host(s: &str, field: &str) -> Result<String, String> {
    let s = s.trim();
    if s.is_empty() || s.len() > 260 {
        return Err(format!("{field}: a host name or address"));
    }
    if s.starts_with('-') || s.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(format!("{field}: \"{s}\" is not a host name or address"));
    }
    Ok(s.to_owned())
}

fn host_arg(a: &Map<String, Value>, field: &str) -> Result<String, String> {
    let s = a
        .get(field)
        .and_then(Value::as_str)
        .ok_or(format!("{field} is required"))?;
    check_host(s, field)
}

fn text_arg(a: &Map<String, Value>, field: &str, max: usize) -> Result<Option<String>, String> {
    match a.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.len() <= max => check_host(s, field).map(Some),
        Some(_) => Err(format!("{field}: a string of at most {max} characters")),
    }
}

fn int_arg(a: &Map<String, Value>, field: &str, min: i64, max: i64) -> Result<Option<i64>, String> {
    match a.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_i64()
            .filter(|n| (min..=max).contains(n))
            .map(Some)
            .ok_or(format!("{field}: a whole number from {min} to {max}")),
    }
}

fn bool_arg(a: &Map<String, Value>, field: &str) -> Result<Option<bool>, String> {
    match a.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(format!("{field}: true or false")),
    }
}

fn ip_version(a: &Map<String, Value>) -> Result<Vec<String>, String> {
    match int_arg(a, "ip_version", 4, 6)? {
        None => Ok(Vec::new()),
        Some(4) => Ok(vec!["-4".into()]),
        Some(6) => Ok(vec!["-6".into()]),
        Some(_) => Err("ip_version: 4 or 6".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(id: i64, method: &str, params: Value) -> Value {
        json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })
    }

    fn modern(mut params: Value) -> Value {
        params["_meta"] = json!({
            META_VERSION: MODERN,
            "io.modelcontextprotocol/clientCapabilities": {}
        });
        params
    }

    fn reply_of(a: Action) -> Value {
        match a {
            Action::Reply(v) => v,
            other => panic!("expected a reply, got {other:?}"),
        }
    }

    #[test]
    fn legacy_handshake_negotiates_the_version() {
        let mut s = Session::default();
        let r = reply_of(s.respond(&req(1, "initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } }))));
        assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(r["result"]["serverInfo"]["name"], "hoplens");
        assert!(r["result"]["capabilities"]["tools"].is_object());
        assert!(r["result"].get("resultType").is_none());
        // An unknown version: the newest legacy one is offered.
        let r = reply_of(Session::default().respond(&req(
            1,
            "initialize",
            json!({ "protocolVersion": "2030-01-01" }),
        )));
        assert_eq!(r["result"]["protocolVersion"], LEGACY[0]);
        assert_eq!(
            s.respond(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })),
            Action::Nothing
        );
        assert_eq!(
            reply_of(s.respond(&req(2, "ping", json!({}))))["result"],
            json!({})
        );
    }

    #[test]
    fn stateless_requests_carry_their_version() {
        let mut s = Session::default();
        let r = reply_of(s.respond(&req(1, "server/discover", modern(json!({})))));
        assert_eq!(r["result"]["resultType"], "complete");
        assert_eq!(r["result"]["supportedVersions"][0], MODERN);
        assert_eq!(r["result"]["cacheScope"], "public");
        assert_eq!(r["result"]["_meta"][META_SERVER]["name"], "hoplens");
        let r = reply_of(s.respond(&req(2, "tools/list", modern(json!({})))));
        assert_eq!(r["result"]["resultType"], "complete");
        assert!(r["result"]["ttlMs"].as_u64().unwrap() > 0);
        let mut bad = json!({});
        bad["_meta"] = json!({ META_VERSION: "1900-01-01" });
        let r = reply_of(s.respond(&req(3, "tools/list", bad)));
        assert_eq!(r["error"]["code"], UNSUPPORTED_VERSION);
        assert_eq!(r["error"]["data"]["requested"], "1900-01-01");
        assert_eq!(r["error"]["data"]["supported"][0], MODERN);
    }

    #[test]
    fn tools_are_listed_in_a_fixed_order_with_schemas() {
        let r = reply_of(Session::default().respond(&req(1, "tools/list", json!({}))));
        let names: Vec<&str> = r["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "doctor",
                "ping",
                "traceroute",
                "path_mtu",
                "dns_lookup",
                "whois",
                "asn_lookup",
                "public_ip",
                "network_interfaces",
                "port_scan",
                "lan_scan",
                "tls_check",
                "service_check",
                "hosts_file",
                "local_sockets"
            ]
        );
        for t in r["result"]["tools"].as_array().unwrap() {
            assert_eq!(t["inputSchema"]["type"], "object", "{}", t["name"]);
            assert_eq!(t["annotations"]["readOnlyHint"], true);
        }
    }

    fn call(name: &str, args: Value) -> Action {
        Session::default().respond(&req(
            7,
            "tools/call",
            json!({ "name": name, "arguments": args }),
        ))
    }

    fn argv(a: Action) -> Vec<String> {
        match a {
            Action::Call { invocation, .. } => invocation.args,
            other => panic!("expected a call, got {other:?}"),
        }
    }

    #[test]
    fn calls_become_command_lines() {
        assert_eq!(
            argv(call("ping", json!({ "host": "example.com" }))),
            ["ping", "-c", "4", "--", "example.com"]
        );
        assert_eq!(
            argv(call(
                "traceroute",
                json!({ "host": "1.1.1.1", "rounds": 3, "lookup": false, "ip_version": 4 })
            )),
            ["trace", "-c", "3", "-m", "30", "-n", "-4", "--", "1.1.1.1"]
        );
        assert_eq!(
            argv(call(
                "dns_lookup",
                json!({ "name": "example.com", "type": "mx", "servers": ["9.9.9.9", "192.168.1.1:53"] })
            )),
            [
                "dns",
                "-s",
                "9.9.9.9,192.168.1.1:53",
                "--",
                "example.com",
                "MX"
            ]
        );
        assert_eq!(
            argv(call(
                "doctor",
                json!({ "target": "mail.example.com:993", "mtu": false })
            )),
            ["doctor", "--no-mtu", "--", "mail.example.com:993"]
        );
        assert_eq!(argv(call("doctor", json!({}))), ["doctor"]);
        assert_eq!(
            argv(call(
                "doctor",
                json!({ "baseline": "/home/me/ok.json", "target": "example.com" })
            )),
            [
                "doctor",
                "--compare",
                "/home/me/ok.json",
                "--",
                "example.com"
            ]
        );
        assert_eq!(
            argv(call(
                "hosts_file",
                json!({ "names": ["a.example", "b.example"] })
            )),
            ["hosts", "--", "a.example", "b.example"]
        );
        assert_eq!(
            argv(call(
                "port_scan",
                json!({ "host": "h", "ports": "22,80,443" })
            )),
            ["ports", "-p", "22,80,443", "--", "h"]
        );
        assert_eq!(
            argv(call(
                "tls_check",
                json!({ "host": "mail.example.com:993", "sni": "imap.example.com", "http": false, "ip_version": 6 })
            )),
            [
                "tls",
                "--sni",
                "imap.example.com",
                "--no-http",
                "-6",
                "--",
                "mail.example.com:993"
            ]
        );
        assert_eq!(
            argv(call(
                "tls_check",
                json!({ "host": "mail.example.com:2525", "starttls": "smtp" })
            )),
            ["tls", "--starttls", "smtp", "--", "mail.example.com:2525"]
        );
        assert_eq!(
            argv(call(
                "tls_check",
                json!({ "host": "h", "starttls": "auto" })
            )),
            ["tls", "--", "h"]
        );
        assert_eq!(
            argv(call(
                "tls_check",
                json!({ "host": "h", "versions": true, "revocation": true })
            )),
            ["tls", "--versions", "--revocation", "--", "h"]
        );
        assert_eq!(
            argv(call("tls_check", json!({ "host": "h", "versions": false }))),
            ["tls", "--", "h"]
        );
        assert_eq!(
            argv(call(
                "service_check",
                json!({ "profile": "/etc/hoplens/office.json" })
            )),
            ["check", "--", "/etc/hoplens/office.json"]
        );
        assert_eq!(
            argv(call(
                "local_sockets",
                json!({ "address": "10.0.0.5", "ports": [443, 8443], "listening": true, "protocol": "tcp", "ip_version": 4, "process": "Google Chrome" })
            )),
            [
                "sockets",
                "-p",
                "443,8443",
                "--listen",
                "--tcp",
                "-4",
                "--process=Google Chrome",
                "--",
                "10.0.0.5"
            ]
        );
        assert_eq!(argv(call("local_sockets", json!({}))), ["sockets"]);
        assert_eq!(argv(call("lan_scan", json!({}))), ["lan"]);
        assert_eq!(
            argv(call(
                "lan_scan",
                json!({ "network": "192.168.1.0/24", "ipv6": false })
            )),
            ["lan", "--no-ipv6", "--", "192.168.1.0/24"]
        );
        assert_eq!(
            argv(call("lan_scan", json!({ "interface": "en0" }))),
            ["lan", "-i", "en0"]
        );
        assert_eq!(
            argv(call(
                "local_sockets",
                json!({ "protocol": "udp", "listening": false, "process": "-1" })
            )),
            ["sockets", "--udp", "--process=-1"]
        );
    }

    #[test]
    fn bad_arguments_are_tool_errors_and_options_cannot_be_smuggled_in() {
        for (name, args) in [
            ("ping", json!({ "host": "--help" })),
            ("ping", json!({ "host": "a b" })),
            ("ping", json!({})),
            ("ping", json!({ "host": "h", "count": 1000 })),
            ("dns_lookup", json!({ "name": "x", "type": "AXFR" })),
            ("dns_lookup", json!({ "name": "x", "servers": ["-x"] })),
            ("asn_lookup", json!({ "ip": "example.com" })),
            ("port_scan", json!({ "host": "h", "ports": "1;rm" })),
            ("hosts_file", json!({ "names": ["-f", "/etc/shadow"] })),
            ("tls_check", json!({ "host": "h", "sni": "--chain" })),
            ("lan_scan", json!({ "network": "10.0.0.0/24; rm" })),
            (
                "lan_scan",
                json!({ "network": "10.0.0.0/24", "interface": "en0" }),
            ),
            ("lan_scan", json!({ "interface": "--wide" })),
            ("tls_check", json!({})),
            ("tls_check", json!({ "host": "h", "starttls": "smtps" })),
            ("tls_check", json!({ "host": "h", "versions": "yes" })),
            ("service_check", json!({ "profile": "-" })),
            ("doctor", json!({ "baseline": "" })),
            ("doctor", json!({ "baseline": 7 })),
            ("doctor", json!({ "baseline": "--hide-addresses" })),
            ("service_check", json!({})),
            ("local_sockets", json!({ "address": "--all" })),
            ("local_sockets", json!({ "ports": [0] })),
            ("local_sockets", json!({ "ports": [70000] })),
            ("local_sockets", json!({ "ports": "443" })),
            (
                "local_sockets",
                json!({ "ports": (1..=21).collect::<Vec<u32>>() }),
            ),
            ("local_sockets", json!({ "protocol": "icmp" })),
            ("local_sockets", json!({ "process": "" })),
            ("local_sockets", json!({ "process": "a\nb" })),
            ("local_sockets", json!({ "listening": "yes" })),
        ] {
            let r = reply_of(call(name, args.clone()));
            assert_eq!(r["result"]["isError"], true, "{name} {args}");
        }
        let r = reply_of(call("nope", json!({})));
        assert_eq!(r["error"]["code"], INVALID_PARAMS);
    }

    #[test]
    fn results_from_the_child() {
        let ok = Output {
            status: Some(1),
            stdout: r#"{"format":"hoplens-ping/1","summary":{"sent":4,"received":0}}"#.into(),
            ..Output::default()
        };
        let r = call_result(&ok, secs(10), "2025-06-18");
        assert_eq!(r["isError"], false);
        assert_eq!(r["structuredContent"]["format"], "hoplens-ping/1");
        assert!(call_result(&ok, secs(10), "2025-03-26")
            .get("structuredContent")
            .is_none());
        let failed = Output {
            status: Some(2),
            stderr: "hoplens: cannot resolve nowhere.invalid\n".into(),
            ..Output::default()
        };
        let r = call_result(&failed, secs(10), MODERN);
        assert_eq!(r["isError"], true);
        assert_eq!(
            r["content"][0]["text"],
            "hoplens: cannot resolve nowhere.invalid"
        );
        let slow = Output {
            timed_out: true,
            ..Output::default()
        };
        assert_eq!(
            call_result(&slow, secs(30), MODERN)["content"][0]["text"],
            "no result within 30 s"
        );
    }

    #[test]
    fn protocol_errors() {
        let mut s = Session::default();
        assert_eq!(
            reply_of(s.respond(&req(1, "resources/list", json!({}))))["error"]["code"],
            METHOD_NOT_FOUND
        );
        assert_eq!(
            reply_of(s.respond(&json!([1, 2])))["error"]["code"],
            INVALID_REQUEST
        );
        assert_eq!(
            s.respond(&json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 7 } })),
            Action::Cancel(json!(7))
        );
        // A client's response to nothing: ignored.
        assert_eq!(
            s.respond(&json!({ "jsonrpc": "2.0", "id": 9, "result": {} })),
            Action::Nothing
        );
    }
}
