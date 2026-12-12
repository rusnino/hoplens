<img src="app/assets/icon/icon.png" alt="HopLens icon" width="96" align="right">

# HopLens

Open-source network diagnostics for iOS and Android — ping, traceroute,
continuous per-hop path monitoring, DNS/WHOIS/ASN lookups and bandwidth tests
in one app.

Inspired by the feature sets of mobile network toolkits, PingPlotter-style
path monitoring, [`ttl`](https://github.com/lance0/ttl) and
[`xfr`](https://github.com/lance0/xfr). HopLens is an independent project and
is not affiliated with any of them.

> Status: v0.6. Ping, traceroute (with reverse DNS and ASN per hop),
> continuous path monitoring, bandwidth tests against your own xfr server,
> DNS / WHOIS / ASN lookups and network info work end to end (Flutter → Rust
> core → network) over IPv4 and IPv6, tested in CI against real Linux routers, a real xfr server
> and the live internet; not yet tried on a physical phone. The UI follows
> Apple's Human Interface Guidelines on iOS and Material Design 3 on Android.

<p align="center">
  <img src="docs/screenshots/ios/overview-light.png" alt="iOS: Overview with this network and quick checks" width="200">
  &nbsp;
  <img src="docs/screenshots/ios/target-trace-light.png" alt="iOS: target screen, traceroute with reverse DNS, ASN and load-balanced paths" width="200">
  &nbsp;
  <img src="docs/screenshots/ios/hop-actions-light.png" alt="iOS: action sheet for a hop" width="200">
  &nbsp;
  <img src="docs/screenshots/ios/monitor-dark.png" alt="iOS: path monitor, dark theme" width="200">
</p>
<p align="center">
  <img src="docs/screenshots/android/overview-light.png" alt="Android: Overview with this network and quick checks" width="200">
  &nbsp;
  <img src="docs/screenshots/android/target-trace-light.png" alt="Android: target screen with secondary tabs and traceroute" width="200">
  &nbsp;
  <img src="docs/screenshots/android/hop-actions-dark.png" alt="Android: bottom sheet with hop actions, dark theme" width="200">
  &nbsp;
  <img src="docs/screenshots/android/bandwidth-light.png" alt="Android: bandwidth test against an xfr server" width="200">
</p>

iOS on top (HIG: navigation bar, tab bar, segmented control, action sheet),
Android below (Material 3: top app bar, navigation bar, tabs, bottom sheet,
extended FAB). All screens, both themes:
[docs/screenshots/ios](docs/screenshots/ios), [docs/screenshots/android](docs/screenshots/android).
Screenshots are rendered from the real widgets with simulated network data:
`cd app && flutter test screenshots --update-goldens` (Inter stands in for
SF Pro, which cannot be redistributed).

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
| v0.4 ✅ | Platform-native UI (Apple HIG on iOS, Material 3 on Android); Overview home with target-first flow (Ping / Trace / Monitor / Info for one host); hop actions; Android predictive back and edge-to-edge |
| v0.5 ✅ | IPv6 ping, traceroute and path monitor; IPv6-only / NAT64 networks (App Review): NAT64 for IPv4 literals, IPv6 first hop and DNS, plain-language errors |
| v0.6 ✅ | Store readiness: About screen with the privacy policy; iOS Local Network explanation and "access is off" state; iOS privacy manifest with a CI check; export-compliance key; explicit R8 |
| v0.7 | Path MTU discovery, ECMP (Paris/Dublin), LAN and port scan |

### Backlog

Ideas and follow-ups not yet scheduled into a release. When one is picked
up, it moves into a release row above. ⛔ = likely to fail App Store / Google
Play review if left undone. UX items come from the
[UX review](docs/ux/ux-review.md) (§ numbers refer to it).

**Platform guidelines and store readiness**

- [ ] iOS polish on top of v0.4 (§6, §9): large titles
      (`CupertinoSliverNavigationBar`), pull-to-refresh on Overview and
      Network info, long-press context menu with ASN preview on hops,
      haptics on verdicts
- [ ] Test on a real IPv6-only network with NAT64 (macOS Internet Sharing
      "Create NAT64 Network" reproduces App Review's setup) and confirm iOS
      delivers ICMPv6 Time Exceeded to datagram sockets —
      [docs/probing.md](docs/probing.md)
- [ ] IPv4 / IPv6 choice per target (today: the system's preference order),
      and NAT64 prefixes other than /96 — [docs/probing.md](docs/probing.md)
- [ ] On a real iPhone: the Local Network alert and the "access is off"
      message for ICMP probes (v0.6 maps `EHOSTUNREACH`) —
      [docs/store/compliance.md](docs/store/compliance.md)
- [ ] Open-source notices for the Rust crates (Apache-2.0 / MIT require
      them in binaries): generate with `cargo about` and add to an in-app
      licenses page next to Flutter's
- [ ] Check predictive back and edge-to-edge on a physical Android 15+
      device (enabled in v0.4, so far verified only in tests)
- [ ] Dynamic Type / font scale 200 %, `Semantics` for charts, VoiceOver /
      TalkBack pass
- [ ] iOS icon: dark and tinted variants
- [ ] France: after ANSSI's attestation is uploaded to App Store Connect, add
      Apple's code to `Info.plist` as `ITSEncryptionExportComplianceCode` —
      [docs/store/encryption.md](docs/store/encryption.md)
- [ ] CI check that fails when the set of crypto crates in the app changes,
      so the encryption inventory and the ANSSI declaration stay accurate —
      [docs/store/encryption.md](docs/store/encryption.md)

**UX (from the review)**

- [ ] Recent and favourite targets on Overview, History tab (§4, §5.3;
      needs local storage, update the privacy policy)
- [ ] Input validation chip on the target field (IPv4 / IPv6 / host / AS),
      pseudo-targets "router" and "my public IP" (§5.1)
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
- [ ] Device tests: Flutter `integration_test` with the real Rust core on an
      Android emulator and an iOS simulator in CI; then agent-driven smoke
      flows and store screenshots with tester-army/e2e —
      [docs/testing.md](docs/testing.md)
- [ ] CI check that 64-bit native libraries stay 16 KB-aligned (Play
      requirement; true for v0.5.0) — [docs/store/compliance.md](docs/store/compliance.md)

**Release** — steps in [docs/release.md](docs/release.md)

- [ ] Before the first submission: run the app-store-compliance guard
      again (external tool, not vendored) and walk the store-side
      checklist — privacy URL, App Privacy / Data safety, age ratings,
      export compliance and France (ANSSI), Play trader status, developer
      verification — [docs/store/compliance.md](docs/store/compliance.md)
- [ ] Android upload key in GitHub secrets
- [ ] `tag-release` starts the `release` build for the new tag (a tag pushed
      with the workflow token triggers nothing, but `workflow_dispatch` does),
      so the signed APK is attached without a manual run —
      [docs/release.md](docs/release.md)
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
