//! `hoplens doctor --save` and `--compare`: what changed since a run saved
//! while the network worked — the device, interfaces' addresses, VPN,
//! gateway, DNS servers, proxy, provider (AS), public addresses, the clock,
//! and every layer whose result changed. A baseline is the doctor's own
//! `hoplens-doctor/1` JSON, so a `hoplens doctor --json` saved by hand
//! works too, and the comparison reads the current run through the same
//! format. See docs/doctor.md.

use std::collections::BTreeSet;
use std::net::IpAddr;
use std::path::Path;

use anyhow::Context as _;
use hoplens_doctor::Layer;
use serde::Serialize;
use serde_json::Value;

/// A baseline is a few kilobytes; more is not one.
const MAX_BASELINE: u64 = 1024 * 1024;

/// What a doctor run says, as far as the comparison looks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Baseline {
    /// Local time of the run, as the report wrote it.
    pub time: String,
    host_name: Option<String>,
    target: Option<String>,
    /// Name → its IPv4 addresses with prefix, and its IPv6 /64 networks
    /// (addresses within one change daily with privacy extensions).
    interfaces: Vec<(String, BTreeSet<String>)>,
    vpn: BTreeSet<String>,
    gateway: Option<String>,
    dns_servers: BTreeSet<String>,
    proxy: BTreeSet<String>,
    asn: Option<String>,
    public_v4: Option<String>,
    /// The public IPv6 address's /64.
    public_v6: Option<String>,
    clock_skew_s: Option<i64>,
    /// Layer id → status and summary.
    steps: Vec<(String, String, String)>,
}

/// One difference: what, and before and after, for a person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Change {
    pub what: String,
    pub before: String,
    pub after: String,
}

/// A baseline compared with this run.
pub struct Comparison {
    pub file: String,
    pub time: String,
    pub changes: Vec<Change>,
}

pub fn load(path: &Path) -> anyhow::Result<Baseline> {
    use std::io::Read;
    let mut text = String::new();
    std::fs::File::open(path)
        .with_context(|| format!("cannot open {}", path.display()))?
        .take(MAX_BASELINE)
        .read_to_string(&mut text)
        .with_context(|| format!("cannot read {}", path.display()))?;
    let v: Value =
        serde_json::from_str(&text).with_context(|| format!("{} is not JSON", path.display()))?;
    Baseline::from_json(&v).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))
}

fn string(v: &Value) -> Option<String> {
    v.as_str().map(str::to_owned)
}

fn strings(v: &Value) -> BTreeSet<String> {
    v.as_array()
        .map(|a| a.iter().filter_map(string).collect())
        .unwrap_or_default()
}

/// An IPv6 address's /64: "2001:db8:1:2::/64".
fn net64(ip: &str) -> Option<String> {
    let IpAddr::V6(v6) = ip.parse::<IpAddr>().ok()? else {
        return None;
    };
    let s = v6.segments();
    // Link-local addresses say nothing about the network.
    if s[0] & 0xffc0 == 0xfe80 {
        return None;
    }
    let net = std::net::Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0);
    Some(format!("{net}/64"))
}

impl Baseline {
    /// From a `hoplens-doctor/1` report.
    pub fn from_json(v: &Value) -> Result<Baseline, String> {
        if v.get("format").and_then(Value::as_str) != Some("hoplens-doctor/1") {
            return Err("not a hoplens doctor report (hoplens-doctor/1)".into());
        }
        let f = &v["facts"];
        let interfaces = f["interfaces"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|i| {
                        let name = string(&i["name"])?;
                        let addrs = strings(&i["addresses"])
                            .into_iter()
                            .filter_map(|a| {
                                let ip = a.split('/').next().unwrap_or("");
                                match ip.parse::<IpAddr>() {
                                    Ok(IpAddr::V4(_)) => Some(a.clone()),
                                    Ok(IpAddr::V6(_)) => net64(ip),
                                    Err(_) => None,
                                }
                            })
                            .collect();
                        Some((name, addrs))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let steps = v["steps"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|s| {
                        Some((
                            string(&s["layer"])?,
                            string(&s["status"])?,
                            string(&s["summary"]).unwrap_or_default(),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Baseline {
            time: string(&v["time"]).unwrap_or_else(|| "an earlier run".into()),
            host_name: string(&v["host_name"]),
            target: string(&v["target"]),
            interfaces,
            vpn: strings(&f["vpn"]),
            gateway: string(&f["gateway"]),
            dns_servers: strings(&f["dns_servers"]),
            proxy: strings(&f["proxy"]),
            asn: string(&f["asn"]),
            public_v4: string(&f["public_v4"]),
            public_v6: f["public_v6"].as_str().and_then(net64),
            clock_skew_s: f["clock_skew_s"].as_i64(),
            steps,
        })
    }
}

fn one(v: &Option<String>) -> String {
    v.clone().unwrap_or_else(|| "none".into())
}

/// For what a run looks for and may miss (the gateway did not answer, the
/// provider was not looked up): not found rather than none.
fn found(v: &Option<String>) -> String {
    v.clone().unwrap_or_else(|| "not found".into())
}

fn set(v: &BTreeSet<String>) -> String {
    if v.is_empty() {
        "none".into()
    } else {
        v.iter().cloned().collect::<Vec<_>>().join(", ")
    }
}

/// "ok", "WARN", "FAIL"…, as the doctor's text writes them.
fn status(id: &str) -> String {
    match id {
        "warn" | "fail" => id.to_ascii_uppercase(),
        other => other.to_owned(),
    }
}

fn title(layer: &str) -> String {
    Layer::ALL
        .iter()
        .find(|l| l.id() == layer)
        .map_or_else(|| layer.to_owned(), |l| l.title().to_owned())
}

/// The differences from `old` to `now`, configuration first, then the
/// layers whose status changed. Equal results with other words (times,
/// counts) are not differences.
pub fn changes(old: &Baseline, now: &Baseline) -> Vec<Change> {
    let mut out = Vec::new();
    let mut add = |what: &str, before: String, after: String| {
        if before != after {
            out.push(Change {
                what: what.to_owned(),
                before,
                after,
            });
        }
    };
    add("Device", one(&old.host_name), one(&now.host_name));
    add("Host checked", one(&old.target), one(&now.target));
    let names: BTreeSet<&String> = old
        .interfaces
        .iter()
        .chain(&now.interfaces)
        .map(|(n, _)| n)
        .collect();
    let addrs = |b: &Baseline, name: &String| {
        b.interfaces
            .iter()
            .find(|(n, _)| n == name)
            .map_or_else(|| "absent".to_owned(), |(_, a)| set(a))
    };
    for name in names {
        add(name, addrs(old, name), addrs(now, name));
    }
    add("VPN", set(&old.vpn), set(&now.vpn));
    // A run where the gateway was not probed (no ICMP for this user) says
    // nothing about it.
    let probed = |b: &Baseline| {
        b.steps
            .iter()
            .any(|(l, status, _)| l == "gateway" && status != "skip")
    };
    if probed(old) && probed(now) {
        add("Gateway", found(&old.gateway), found(&now.gateway));
    }
    add("DNS servers", set(&old.dns_servers), set(&now.dns_servers));
    add("Proxy", set(&old.proxy), set(&now.proxy));
    add("Provider", found(&old.asn), found(&now.asn));
    add("Public IPv4", found(&old.public_v4), found(&now.public_v4));
    add("Public IPv6", one(&old.public_v6), one(&now.public_v6));
    // A clock that moved by a minute or more; jitter below that is noise.
    if let (Some(a), Some(b)) = (old.clock_skew_s, now.clock_skew_s) {
        if (a - b).abs() >= 60 {
            add("Clock", format!("{a:+} s"), format!("{b:+} s"));
        }
    }
    for (layer, now_status, now_summary) in &now.steps {
        match old.steps.iter().find(|(l, ..)| l == layer) {
            Some((_, was, was_summary)) if was != now_status => add(
                &title(layer),
                format!("{}: {was_summary}", status(was)),
                format!("{}: {now_summary}", status(now_status)),
            ),
            None => add(&title(layer), "not checked".into(), status(now_status)),
            _ => {}
        }
    }
    for (layer, was, _) in &old.steps {
        if !now.steps.iter().any(|(l, ..)| l == layer) {
            add(&title(layer), status(was), "not checked".into());
        }
    }
    out
}

/// The text section, before the doctor's verdict.
pub fn text(c: &Comparison) -> String {
    if c.changes.is_empty() {
        return format!(
            "Since {} ({}): nothing changed in the configuration or the results.\n",
            c.time, c.file
        );
    }
    let width = c
        .changes
        .iter()
        .map(|x| x.what.chars().count())
        .max()
        .unwrap_or(8);
    let mut out = format!("Since {} ({}):\n", c.time, c.file);
    for x in &c.changes {
        out += &format!("  {:<width$}  {} → {}\n", x.what, x.before, x.after);
    }
    out
}

/// The Markdown section, after the report's layers.
pub fn markdown(c: &Comparison) -> String {
    let cell = |s: &str| s.replace('|', "\\|").replace('\n', " ");
    if c.changes.is_empty() {
        return format!(
            "\n**Since {}:** nothing changed in the configuration or the results.\n",
            cell(&c.time)
        );
    }
    let mut out = format!(
        "\n**Since {}** (a run saved then)\n\n| | Then | Now |\n|---|---|---|\n",
        cell(&c.time)
    );
    for x in &c.changes {
        out += &format!(
            "| {} | {} | {} |\n",
            cell(&x.what),
            cell(&x.before),
            cell(&x.after)
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn report(gateway: &str, dns: &[&str], asn: &str, v6: &str, web: &str, vpn: &[&str]) -> Value {
        json!({
            "format": "hoplens-doctor/1",
            "time": "2026-12-10 14:03 +05",
            "host_name": "ruslans-mac",
            "steps": [
                { "layer": "gateway", "status": "ok", "summary": format!("{gateway} answers in 2 ms") },
                { "layer": "web", "status": web, "summary": format!("web is {web}") }
            ],
            "facts": {
                "interfaces": [
                    { "name": "en0", "addresses": ["192.168.1.23/24", format!("{v6}/64"), "fe80::1/64"] }
                ],
                "vpn": vpn,
                "gateway": gateway,
                "dns_servers": dns,
                "proxy": [],
                "public_v4": "203.0.113.7",
                "public_v6": v6,
                "asn": asn,
                "clock_skew_s": 0
            }
        })
    }

    #[test]
    fn the_same_network_has_no_changes() {
        let a = Baseline::from_json(&report(
            "192.168.1.1",
            &["192.168.1.1"],
            "AS21299 KAR-TEL",
            "2001:db8:1:2::aaaa",
            "ok",
            &[],
        ))
        .unwrap();
        // A new privacy address in the same /64 is the same network.
        let b = Baseline::from_json(&report(
            "192.168.1.1",
            &["192.168.1.1"],
            "AS21299 KAR-TEL",
            "2001:db8:1:2::bbbb",
            "ok",
            &[],
        ))
        .unwrap();
        assert_eq!(changes(&a, &b), []);
    }

    #[test]
    fn what_changed() {
        let a = Baseline::from_json(&report(
            "192.168.1.1",
            &["192.168.1.1"],
            "AS21299 KAR-TEL",
            "2001:db8:1:2::1",
            "ok",
            &[],
        ))
        .unwrap();
        let b = Baseline::from_json(&report(
            "10.0.0.1",
            &["8.8.8.8", "1.1.1.1"],
            "AS9198 KAZTELECOM",
            "2001:db8:9:9::1",
            "fail",
            &["utun4 10.8.0.2"],
        ))
        .unwrap();
        let c = changes(&a, &b);
        let what: Vec<&str> = c.iter().map(|x| x.what.as_str()).collect();
        assert_eq!(
            what,
            [
                "en0",
                "VPN",
                "Gateway",
                "DNS servers",
                "Provider",
                "Public IPv6",
                "Web"
            ]
        );
        assert_eq!(c[0].before, "192.168.1.23/24, 2001:db8:1:2::/64");
        assert_eq!(c[0].after, "192.168.1.23/24, 2001:db8:9:9::/64");
        assert_eq!(
            (c[1].before.as_str(), c[1].after.as_str()),
            ("none", "utun4 10.8.0.2")
        );
        assert_eq!(c[3].after, "1.1.1.1, 8.8.8.8");
        assert_eq!(c[6].before, "ok: web is ok");
        assert_eq!(c[6].after, "FAIL: web is fail");
        let out = text(&Comparison {
            file: "baseline.json".into(),
            time: a.time.clone(),
            changes: c,
        });
        assert!(out.starts_with("Since 2026-12-10 14:03 +05 (baseline.json):\n  en0 "));
        assert!(
            out.contains("  Gateway      192.168.1.1 → 10.0.0.1\n"),
            "{out}"
        );
    }

    #[test]
    fn layers_and_interfaces_that_come_and_go() {
        let mut a = Baseline::from_json(&report("g", &[], "a", "2001:db8::1", "ok", &[])).unwrap();
        let mut b = a.clone();
        b.interfaces
            .push(("en5".into(), ["192.168.8.100/24".to_owned()].into()));
        b.steps.push(("target".into(), "fail".into(), "x".into()));
        a.clock_skew_s = Some(1);
        b.clock_skew_s = Some(-420);
        let c = changes(&a, &b);
        assert_eq!(
            c,
            [
                Change {
                    what: "en5".into(),
                    before: "absent".into(),
                    after: "192.168.8.100/24".into()
                },
                Change {
                    what: "Clock".into(),
                    before: "+1 s".into(),
                    after: "-420 s".into()
                },
                Change {
                    what: "Host".into(),
                    before: "not checked".into(),
                    after: "FAIL".into()
                },
            ]
        );
    }

    #[test]
    fn an_unprobed_gateway_is_no_change() {
        let a = Baseline::from_json(&report("192.168.1.1", &[], "a", "2001:db8::1", "ok", &[]))
            .unwrap();
        let mut b = a.clone();
        b.gateway = None;
        b.steps[0].1 = "skip".into();
        let c = changes(&a, &b);
        assert_eq!(c.len(), 1, "{c:?}");
        // The layer's result changed; its address is not compared.
        assert_eq!(
            (c[0].what.as_str(), c[0].after.as_str()),
            ("Gateway", "skip: 192.168.1.1 answers in 2 ms")
        );
    }

    #[test]
    fn not_a_report() {
        assert!(Baseline::from_json(&json!({"format": "hoplens-tls/1"})).is_err());
        assert!(Baseline::from_json(&json!([])).is_err());
        assert_eq!(net64("fe80::1"), None);
        assert_eq!(net64("10.0.0.1"), None);
        assert_eq!(
            net64("2001:db8:1:2:3:4:5:6").as_deref(),
            Some("2001:db8:1:2::/64")
        );
    }
}
