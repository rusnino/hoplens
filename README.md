<img src="app/assets/icon/icon.png" alt="HopLens icon" width="96" align="right">

# HopLens

Open-source network diagnostics for iOS and Android — ping, traceroute,
continuous per-hop path monitoring, DNS/WHOIS/ASN lookups and bandwidth tests
in one app.

Inspired by the feature sets of mobile network toolkits, PingPlotter-style
path monitoring, [`ttl`](https://github.com/lance0/ttl) and
[`xfr`](https://github.com/lance0/xfr). HopLens is an independent project and
is not affiliated with any of them.

> Status: v0.3. Ping, traceroute (with reverse DNS and ASN per hop),
> continuous path monitoring, bandwidth tests against your own xfr server,
> DNS / WHOIS / ASN lookups and network info work end to end (Flutter → Rust
> core → network), tested in CI against real Linux routers, a real xfr server
> and the live internet; not yet tried on a physical phone.

<p align="center">
  <img src="docs/screenshots/home-light.png" alt="HopLens home screen" width="220">
  &nbsp;
  <img src="docs/screenshots/monitor-light.png" alt="Path monitor: per-hop latency and loss timelines" width="220">
  &nbsp;
  <img src="docs/screenshots/traceroute-light.png" alt="Traceroute with reverse DNS, ASN, loss and load-balanced paths" width="220">
</p>
<p align="center">
  <img src="docs/screenshots/bandwidth-light.png" alt="Bandwidth test against an xfr server" width="220">
  &nbsp;
  <img src="docs/screenshots/netinfo-light.png" alt="Network info: public IPv4/IPv6 with ASN, first hop, interfaces" width="220">
  &nbsp;
  <img src="docs/screenshots/lookup-dns-dark.png" alt="DNS lookup, dark theme" width="220">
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
  lookup/       DNS stub resolver, ASN (Team Cymru), WHOIS, public IP over DNS
  netinfo/      local interfaces (getifaddrs) and address scopes
  monitor/      continuous per-hop monitoring, route-change events, JSON export
  bandwidth/    throughput tests via the xfr library
docs/           design notes
```

The Rust core is bound to Flutter with
[flutter_rust_bridge](https://github.com/fzyzcjy/flutter_rust_bridge).
Mobile apps cannot open raw sockets, so probing uses ICMP datagram sockets —
see [docs/probing.md](docs/probing.md). Lookups use their own DNS client —
see [docs/lookup.md](docs/lookup.md). Path monitor internals and its JSON export:
[docs/monitor.md](docs/monitor.md). Bandwidth tests and running an xfr
server: [docs/bandwidth.md](docs/bandwidth.md). UX review, customer journey
and platform guidelines: [docs/ux/ux-review.md](docs/ux/ux-review.md) (RU).

## Roadmap

| Release | Scope |
|---|---|
| v0.1 ✅ | Ping, traceroute, DNS, WHOIS/ASN, network info |
| v0.2 ✅ | Continuous path monitor with per-hop timeline graphs, JSON export |
| v0.3 ✅ | Bandwidth tests against your own `xfr` server (TCP / UDP / QUIC, up / down / both, PSK) |
| v0.4 | Path MTU discovery, ECMP (Paris/Dublin), LAN and port scan |

### Backlog

Ideas and follow-ups not yet scheduled into a release. When one is picked
up, it moves into a release row above. ⛔ = likely to fail App Store / Google
Play review if left undone. UX items come from the
[UX review](docs/ux/ux-review.md) (§ numbers refer to it).

**Platform guidelines and store readiness**

- [ ] ⛔ Platform-adaptive UI: Apple HIG on iOS (Cupertino navigation,
      swipe-back, tab bar, action sheets), Material Design 3 on Android
      (§6)
- [ ] ⛔ IPv6-only / NAT64 networks (App Review tests there): clear state
      instead of a socket error, lookups keep working, hostname as default
      target (§8 #1); IPv6 ping and traceroute — [docs/probing.md](docs/probing.md)
- [ ] ⛔ iOS Local Network: pre-prompt and a "denied" state (the usage
      string is in place since v0.3)
- [ ] ⛔ Android predictive back and edge-to-edge insets
- [ ] Dynamic Type / font scale 200 %, `Semantics` for charts, VoiceOver /
      TalkBack pass
- [ ] iOS icon: dark and tinted variants

**UX (from the review)**

- [ ] Target-first flow: enter a host once and switch between tools; recents
      and favourites (§4)
- [ ] Hop action sheet: Ping / Monitor / ASN / WHOIS / Copy
- [ ] Share: mtr-like text, PNG report and JSON file via the system share
      sheet (iPad popover)
- [ ] Plain-language errors with a next step (§5.5)
- [ ] Path verdict; mute loss on hops that only rate-limit ICMP
- [ ] Wakelock on Ping / Monitor and a "was in background" marker
- [ ] Units, tabular figures, Y axis, consistent precision; Start/Stop in
      thumb reach everywhere
- [ ] Network info: CGNAT / IPv6 verdict, friendly interface names, actions
      on the first hop
- [ ] Local session history with "Clear" (update privacy policy)
- [ ] Monitor: pause vs new session, time axis, shared / per-hop scale
- [ ] Lookup: DNS server field, "use system DNS server" option for networks
      that block public resolvers — [docs/lookup.md](docs/lookup.md); pivots
      AS → WHOIS, NS → A

**Features**

- [ ] Bandwidth: saved servers, PSK in Keychain / Keystore
- [ ] Bandwidth: xfr server discovery over mDNS (`NWBrowser` on iOS,
      `MulticastLock` on Android) — [docs/bandwidth.md](docs/bandwidth.md)
- [ ] Android foreground service, so the path monitor keeps running in the
      background (iOS does not allow this; FGS type must be justified in Play
      Console) — [docs/monitor.md](docs/monitor.md)
- [ ] UDP probes for Paris traceroute where the platform allows

**Platform and tooling**

- [ ] iOS: build the Rust bridge via Swift Package Manager instead of
      CocoaPods (Flutter warns the CocoaPods path will become an error)
- [ ] Report upstream: rcgen 0.14.12 breaks xfr's QUIC certificate (pinned
      to 0.14.10) — [docs/bandwidth.md](docs/bandwidth.md)

**Release** — steps in [docs/release.md](docs/release.md)

- [ ] Android upload key in GitHub secrets
- [ ] Test the release build on a physical Android phone and iPhone
- [ ] ⛔ Real-device screenshots for both platforms and a Play feature
      graphic (1024×500)
- [ ] Google Play: Play Console account, internal testing, closed test
      (12 testers × 14 days), automated uploads via a service account
- [ ] iOS: Apple Developer Program, signing with `fastlane match`, TestFlight

Not planned: TCP SYN traceroute (needs raw sockets, unavailable to mobile
apps).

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
push to `main`, runs traceroute against real Linux routers built from network
namespaces, and checks DNS / ASN / WHOIS against the live internet.

## Releasing

Release builds, signing and store preparation: [docs/release.md](docs/release.md).
Privacy policy: [docs/privacy.md](docs/privacy.md).

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at
your option.
