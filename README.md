<img src="app/assets/icon/icon.png" alt="HopLens icon" width="96" align="right">

# HopLens

Open-source network diagnostics for iOS and Android — and, on the same
core, the `hoplens` command-line tool for macOS, Linux and Windows — ping, traceroute
(one path or every load-balanced path), path MTU discovery, LAN and port
scans, continuous per-hop path monitoring, DNS/WHOIS/ASN lookups and
bandwidth tests in one app.

Inspired by the feature sets of mobile network toolkits, PingPlotter-style
path monitoring, [`ttl`](https://github.com/lance0/ttl) and
[`xfr`](https://github.com/lance0/xfr). HopLens is an independent project and
is not affiliated with any of them.

> Status: v0.57.0. Ping, traceroute (Paris single path or all ECMP paths,
> over ICMP or, on Android, UDP, with reverse DNS and ASN per hop), path MTU discovery, LAN scan and port
> scan, continuous path monitoring, bandwidth tests against public iperf3
> servers or your own iperf3 / xfr server, DNS / WHOIS / ASN lookups and
> network info — each shareable as mtr-style text, an image or JSON — work
> end to end (Flutter → Rust core → network) over IPv4 and
> IPv6, tested in CI against real Linux routers, real iperf3 and xfr servers
> and the live internet; not yet tried on a physical phone. The UI follows
> Apple's Human Interface Guidelines on iOS and Material Design 3 on Android.
>
> `hoplens` in a terminal: `brew install rusnino/tap/hoplens` on macOS and
> Linux, and since v0.55 a `.deb` and static builds for any Linux. New in
> v0.56: `hoplens doctor` finds the layer where the network breaks and
> writes a report for a ticket; `hoplens hosts` explains the hosts file
> ([docs/cli.md](docs/cli.md), [docs/doctor.md](docs/doctor.md)). New in
> v0.57: `hoplens mcp` gives AI agents (Claude Code, Claude Desktop, Hermes)
> these diagnostics as tools ([docs/mcp.md](docs/mcp.md)). New in v0.58:
> `hoplens` on Windows — `scoop install hoplens` or a zip, no administrator
> rights needed; since v0.59 with traceroute and path MTU there too. New in
> v0.61: `hoplens tls` — the certificate, its trust and whether something
> intercepts HTTPS ([docs/tls.md](docs/tls.md)); since v0.62 also on mail,
> LDAP, FTP and PostgreSQL ports through STARTTLS.
> Plans for the desktop: [docs/desktop.md](docs/desktop.md).

<p align="center">
  <img src="docs/screenshots/ios/hop-preview-light.png" alt="iOS: touch and hold a traceroute hop: its AS, prefix, country and registry above the hop actions" width="30%">
  &nbsp;
  <img src="docs/screenshots/ios/trace-all-paths-light.png" alt="iOS: traceroute, all paths: both routers of a load-balanced hop with their share of flows" width="30%">
  &nbsp;
  <img src="docs/screenshots/ios/lan-scan-light.png" alt="iOS: LAN scan with the router, a NAS, an iPhone that ignores ping, a printer and Home Assistant" width="30%">
</p>
<p align="center">
  <img src="docs/screenshots/android/overview-light.png" alt="Android: Overview with this network and quick checks" width="30%">
  &nbsp;
  <img src="docs/screenshots/android/target-trace-light.png" alt="Android: target screen with secondary tabs and traceroute" width="30%">
  &nbsp;
  <img src="docs/screenshots/android/mtu-black-hole-light.png" alt="Android: Path MTU black hole: packets over 1428 bytes vanish without a report, located between hop 2 and hop 4" width="30%">
</p>
<p align="center">
  <img src="docs/screenshots/ios/monitor-dark.png" alt="iOS: path monitor, dark theme" width="30%">
  &nbsp;
  <img src="docs/screenshots/android/compare-dark.png" alt="Android: two traceroutes compared: the path changed at hop 3 and the target got slower, dark theme" width="30%">
  &nbsp;
  <img src="docs/screenshots/ios/ping-dark.png" alt="iOS: ping to 1.1.1.1: average, loss, jitter and p95 above a latency chart with two lost replies, dark theme" width="30%">
</p>

Three to a row, so they fit a phone too. iOS on top (HIG: navigation bar,
segmented control, context menu), Android in the middle (Material 3: top
app bar, navigation bar, tabs, extended FAB), the dark theme below (iOS
path monitor, Android comparison of two traces, iOS ping). All
screens, both themes:
[docs/screenshots/ios](docs/screenshots/ios), [docs/screenshots/android](docs/screenshots/android);
tablets: [docs/screenshots/store](docs/screenshots/store).
Screenshots are rendered from the real widgets with simulated network data:
`cd app && flutter test screenshots --update-goldens` (Inter stands in for
SF Pro, which cannot be redistributed).

## Architecture

```
app/            Flutter UI (iOS + Android)
  rust/         bridge crate: thin flutter_rust_bridge API over core/
  rust_builder/ cargokit — builds the bridge inside Gradle / Xcode
core/           Rust workspace — networking engine shared by both platforms
  probe/        unprivileged ICMP ping, traceroute (Paris, multipath; UDP), path MTU, ping sweep
  scan/         LAN scan and TCP connect port scan (no raw sockets)
  stats/        per-hop loss, min/avg/max, stddev, jitter, p50/p95/p99
  lookup/       DNS stub resolver, ASN (Team Cymru), WHOIS, public IP over DNS
  netinfo/      local interfaces (getifaddrs) and address scopes
  monitor/      continuous per-hop monitoring, route-change events, JSON export
  bandwidth/    throughput tests: own iperf3 client, xfr library
cli/            `hoplens` command-line tool (macOS, Linux, Windows), a member of the core workspace
docs/           design notes
```

The Rust core is bound to Flutter with
[flutter_rust_bridge](https://github.com/fzyzcjy/flutter_rust_bridge).
Mobile apps cannot open raw sockets, so probing uses ICMP datagram sockets —
see [docs/probing.md](docs/probing.md). Lookups use their own DNS client —
see [docs/lookup.md](docs/lookup.md). Path monitor internals and its JSON export:
[docs/monitor.md](docs/monitor.md). Sharing, screen on and background
marks: [docs/sharing.md](docs/sharing.md). Bandwidth tests (iperf3, xfr), the public
server list and running a server: [docs/bandwidth.md](docs/bandwidth.md). UX review, customer journey
and platform guidelines: [docs/ux/ux-review.md](docs/ux/ux-review.md) (RU).

## Roadmap

Next: see [ROADMAP.md](ROADMAP.md) — the backlog is open for the next release.
Shipped releases, the backlog and the dependency policy:
[ROADMAP.md](ROADMAP.md).

## Building

```bash
# Rust core (and the CLI, a member of its workspace)
cd core && cargo test
cd core && cargo run -p hoplens-cli -- trace example.com

# App (needs Rust; cargokit compiles the bridge during the build)
cd app && flutter pub get && flutter run

# After changing app/rust/src/api/*.rs
cd app && flutter_rust_bridge_codegen generate
```

CI builds Android (APK) and iOS (unsigned) on GitHub-hosted runners for every
push to `main`, runs the app with the real Rust core on Android emulators and
an iOS simulator ([docs/testing.md](docs/testing.md)), runs traceroute against real Linux routers built from network
namespaces, and checks DNS / ASN / WHOIS against the live internet.

## Releasing

Release builds, signing and store preparation: [docs/release.md](docs/release.md).
Privacy policy: [docs/privacy.md](docs/privacy.md).

## Contributing

Bug reports, ideas and pull requests: [CONTRIBUTING.md](CONTRIBUTING.md).
Security problems are reported privately: [SECURITY.md](SECURITY.md).
Code of conduct: [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at
your option.
