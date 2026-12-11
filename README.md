# HopLens

Open-source network diagnostics for iOS and Android — ping, traceroute,
continuous per-hop path monitoring, DNS/WHOIS/ASN lookups and bandwidth tests
in one app.

Inspired by the feature sets of mobile network toolkits, PingPlotter-style
path monitoring, [`ttl`](https://github.com/lance0/ttl) and
[`xfr`](https://github.com/lance0/xfr). HopLens is an independent project and
is not affiliated with any of them.

> Status: early scaffold. Nothing is usable yet — see the roadmap.

<p align="center">
  <img src="docs/screenshots/home-light.png" alt="HopLens home screen, light theme" width="260">
  &nbsp;&nbsp;
  <img src="docs/screenshots/home-dark.png" alt="HopLens home screen, dark theme" width="260">
</p>

Screenshots are rendered from the real widgets:
`cd app && flutter test screenshots --update-goldens`.

## Architecture

```
app/    Flutter UI (iOS + Android)
core/   Rust workspace — networking engine shared by both platforms
  probe/  unprivileged ICMP probing (ping sockets, no root needed)
  stats/  per-hop loss, min/avg/max, stddev, jitter, p50/p95/p99
docs/   design notes
```

The Rust core will be bound to Flutter with
[flutter_rust_bridge](https://github.com/fzyzcjy/flutter_rust_bridge).
Mobile apps cannot open raw sockets, so probing uses ICMP datagram sockets —
see [docs/probing.md](docs/probing.md).

## Roadmap

| Release | Scope |
|---|---|
| v0.1 | Ping, one-shot traceroute, DNS, WHOIS/ASN, network info |
| v0.2 | Continuous path monitor with per-hop timeline graphs, JSON export |
| v0.3 | Bandwidth tests against an `xfr` server, mDNS server discovery |
| v0.4 | Path MTU discovery, ECMP (Paris/Dublin), LAN and port scan |

## Building

```bash
# Rust core
cd core && cargo test

# App
cd app && flutter pub get && flutter run
```

CI builds Android (APK) and iOS (unsigned) on GitHub-hosted runners for every
push to `main`.

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at
your option.
