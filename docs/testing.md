# Testing

## What runs today

| Layer | What it covers | Where |
|---|---|---|
| Rust unit tests | Packet building and parsing, statistics, DNS / WHOIS / ASN parsing, NAT64 synthesis | `cd core && cargo test` (offline) |
| Network namespaces | Real Linux routers (client → r1 → r2 → server, IPv4 and IPv6): TTL, Time Exceeded, Unreachable, traceroute, path monitor | `HOPLENS_NETNS=1`, CI job `core / netns` |
| Live internet | Public DNS, WHOIS referrals, public IP | `HOPLENS_LIVE=1`, CI |
| xfr server | Bandwidth tests (TCP / UDP / QUIC, PSK, cancel) against an in-process xfr server | `cargo test -p hoplens-bandwidth` |
| Widget tests | Every screen on both UIs (Android Material 3, iOS Cupertino) with `FakeNetEngine` | `cd app && flutter test` |
| Screenshots | Golden images of both UIs, light and dark | `flutter test screenshots` |
| Builds | Android APK, unsigned iOS build with a symbol check of the Rust bridge | CI `android`, `ios` |

## Gap: the app on a device

Nothing yet runs the built app — Flutter UI, Rust bridge and native sockets
together — on an emulator, simulator or phone. Planned, in this order
([ROADMAP.md](../ROADMAP.md) backlog):

1. **Flutter `integration_test`** on an Android emulator (Linux runner with
   KVM) and an iOS simulator (macOS runner), with the real `RustNetEngine`:
   open Network info, ping the emulator's gateway, a DNS lookup, a short
   traceroute. Deterministic, no model, catches bridge and permission
   problems that widget tests cannot.
2. **[tester-army/e2e](https://github.com/tester-army/e2e)** for agent-driven
   smoke flows, evaluated on 12 December 2026: an Apache-2.0 TypeScript
   framework where a test mixes natural-language agent steps with ordinary
   locators and assertions. Mobile runs on iOS simulators and Android
   emulators through [agent-device](https://agent-device.dev), which reads the
   accessibility tree, so HopLens needs `Semantics` labels on custom widgets
   (charts) first. Agent steps need a model (a Claude Code or Codex
   subscription, an API key or a local model); recorded actions are replayed
   without model calls until the app changes. Needs Node 22.12+; turn off its
   telemetry with `E2E_TELEMETRY_DISABLED=1`. Candidate uses: a smoke flow per
   release ("open Overview, trace 1.1.1.1, open a hop's actions") and simulator
   screenshots for the store listings.
