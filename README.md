# HopLens

Open-source network diagnostics for iOS and Android — ping, traceroute,
continuous per-hop path monitoring, DNS/WHOIS/ASN lookups and bandwidth tests
in one app.

Inspired by the feature sets of mobile network toolkits, PingPlotter-style
path monitoring, [`ttl`](https://github.com/lance0/ttl) and
[`xfr`](https://github.com/lance0/xfr). HopLens is an independent project and
is not affiliated with any of them.

> Status: early development. Ping and traceroute work end to end (Flutter →
> Rust core → ICMP) and are tested against real Linux routers in CI; not yet
> tried on a physical phone.

<p align="center">
  <img src="docs/screenshots/home-light.png" alt="HopLens home screen" width="220">
  &nbsp;
  <img src="docs/screenshots/ping-light.png" alt="Ping with live statistics and latency chart" width="220">
  &nbsp;
  <img src="docs/screenshots/traceroute-light.png" alt="Traceroute with per-hop latency, loss and load-balanced paths" width="220">
</p>
<p align="center">
  <img src="docs/screenshots/home-dark.png" alt="Home screen, dark theme" width="220">
  &nbsp;
  <img src="docs/screenshots/ping-dark.png" alt="Ping, dark theme" width="220">
  &nbsp;
  <img src="docs/screenshots/traceroute-dark.png" alt="Traceroute, dark theme" width="220">
</p>

Screenshots are rendered from the real widgets with simulated network data:
`cd app && flutter test screenshots --update-goldens`.

## Architecture

```
app/            Flutter UI (iOS + Android)
  rust/         bridge crate: thin flutter_rust_bridge API over core/
  rust_builder/ cargokit — builds the bridge inside Gradle / Xcode
core/           Rust workspace — networking engine shared by both platforms
  probe/        unprivileged ICMP ping + traceroute, parallel probes per hop
  stats/        per-hop loss, min/avg/max, stddev, jitter, p50/p95/p99
docs/           design notes
```

The Rust core is bound to Flutter with
[flutter_rust_bridge](https://github.com/fzyzcjy/flutter_rust_bridge).
Mobile apps cannot open raw sockets, so probing uses ICMP datagram sockets —
see [docs/probing.md](docs/probing.md).

## Roadmap

| Release | Scope |
|---|---|
| v0.1 | ✅ Ping, ✅ traceroute, DNS, WHOIS/ASN, network info |
| v0.2 | Continuous path monitor with per-hop timeline graphs, JSON export |
| v0.3 | Bandwidth tests against an `xfr` server, mDNS server discovery |
| v0.4 | Path MTU discovery, ECMP (Paris/Dublin), LAN and port scan |

## Building

```bash
# Rust core
cd core && cargo test

# App (needs Rust; cargokit compiles the bridge during the build)
cd app && flutter pub get && flutter run

# After changing app/rust/src/api/*.rs
cd app && flutter_rust_bridge_codegen generate
```

CI builds Android (APK) and iOS (unsigned) on GitHub-hosted runners for every
push to `main`, and runs traceroute against real Linux routers built from
network namespaces.

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at
your option.
