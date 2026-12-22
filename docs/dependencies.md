# Dependencies and version numbers

Every Monday a scheduled agent run prepares the dependency update as a pull
request, which Ruslan merges; on the first Monday of the month it also bumps
the patch version, so merging it releases. An advisory in code that HopLens
runs on network input gets its own patch release within three days;
everything else waits for the next one.
What is set up so far: [ROADMAP.md](../ROADMAP.md), backlog "Dependencies
and toolchains".

**Toolchains are pinned** in CI: `FLUTTER_VERSION` and `RUST_VERSION` in the
`env:` block of `core.yml`, `android.yml`, `ios.yml` and `release.yml`
(Flutter 3.50.3 and Rust 1.100.1 since v0.14), so a new stable release
cannot break a build on its own. The monthly dependency release bumps them,
in all four files at once, to the latest stable versions, and CI checks
the result like any other update.

## Version numbers

Shown as **0.6.2 (1048)**: `MAJOR.MINOR.PATCH` plus a build number.

| Change | What moves |
|---|---|
| New user-facing feature | minor: 0.6.1 → 0.7.0 |
| Fix, or dependency updates released to users | patch: 0.6.1 → 0.6.2 |
| Any new build of the same code (CI, TestFlight, internal testing) | build number only: (1047) → (1048) |
| Updates on `main` not yet released, or outside the app (CI actions, test-only crates) | nothing |

- The build number is the `release` workflow's run number
  (`--build-number`), so it only grows. It becomes Android's `versionCode` and
  iOS's `CFBundleVersion`; test builds of one version differ only in it.
- Why not `0.6.1.1048`: the App Store version takes at most three numbers and
  Android's `versionCode` is a single integer. The fourth number already
  exists — it is the build number.
- Once a version is live in a store, the next submission needs a higher one,
  so every release to users is at least a patch.

## How often

| When | What | Release |
|---|---|---|
| Mondays 08:59 Almaty | scheduled agent run: `cargo update`, `flutter pub upgrade`, licences, the public iperf3 server list (`app/tool/iperf3_servers.py`), advisory triage, all checks; a pull request whose CI runs the device tests | no: keeps each step small |
| First Monday of the month | the same pull request also bumps the patch version and adds release notes | patch, once merged |
| Within 3 days | an advisory that hits exposed code (below), high or critical: run the weekly task at once (ask Claude), its pull request is marked URGENT | patch |
| When planned | major upgrades: Flutter, rustls / quinn / xfr, Gradle and AGP | own task; minor if behaviour changes |

## Security advisories

Advisories became far more frequent in 2026: RustSec published 670 by
9 December, against 171 in 2025 and 131 in 2024. For the crates that ship in
HopLens that meant 48 vulnerabilities on 20 different days, 6 of those days
with CVSS 7 or more — mostly quinn (QUIC) and hickory-proto (DNS). That is
about two triage events a month and an urgent release every two months, not
one a day. Counted with today's crate list against the RustSec database.

**Detection**

- Workflow `advisories`, daily and on every dependency change:
  `cargo deny check advisories` on the shipped crate graphs — the app's
  (`app/rust/deny.toml`) and the `hoplens` CLI's (`cli/deny.toml`, from
  `core/Cargo.lock`) — and OSV-Scanner on `app/pubspec.lock`. A scheduled
  run that finds something opens an issue per ecosystem — the channel for
  agents, whose GitHub tokens cannot read Dependabot alerts.
- Dependabot alerts (on since 13 December 2026): Cargo, pub and GitHub
  Actions from the dependency graph, by email and on the Security tab — the
  channel for people. Dependabot security update PRs stay off: a Cargo PR
  without regenerated licences fails CI; the weekly task updates instead.
- GitHub Actions versions: Dependabot version updates, weekly, grouped
  (`.github/dependabot.yml`).
- Flutter engine and framework: security fixes come with SDK releases, picked
  up by the weekly update.

**Triage: exposure decides, not CVSS alone.** CVSS scores the worst case of a
generic deployment; HopLens is a client in the OS sandbox, with no accounts
and no stored data.

| Exposure | In HopLens | Action |
|---|---|---|
| Parses network input in a feature people use | hickory-proto (DNS replies), quinn / rustls / ring (QUIC tests), xfr and serde_json (messages from the xfr server), tokio under all of them | high or critical: patch release within 3 days; otherwise the monthly release |
| Ships, but the affected code is not called | rustls-webpki and webpki-roots (HopLens does not verify the xfr server's certificate), reqwest (xfr's metrics export), rcgen (xfr's server mode) | `ignore` entry in `deny.toml` with the reason; updated in the monthly release |
| Unsound or unmaintained, transitive | e.g. adler and pin-utils, pulled in by flutter_rust_bridge and futures | nothing until the crate that pulls them in moves; a direct dependency gets a backlog item |
| Build, test or CI only | build scripts, test crates, GitHub Actions | the weekly update; a malicious-package report is handled at once |

## One update, step by step

1. `cd core && cargo update`, `cd app/rust && cargo update`,
   `cd app && flutter pub upgrade`.
2. `cargo deny --manifest-path app/rust/Cargo.toml check advisories` and
   `cargo deny --manifest-path cli/Cargo.toml --config cli/deny.toml check advisories`;
   drop `deny.toml` ignores that the update fixed (cargo-deny warns about
   them).
3. Licences screen data: `python3 app/tool/rust_licenses.py` (CI fails
   without it).
4. flutter_rust_bridge moved: `cd app && flutter_rust_bridge_codegen generate`.
   Check its release notes and cargokit's for **Swift Package Manager**
   support: the iOS bridge waits for it ([ios-swiftpm.md](ios-swiftpm.md));
   also note whether Flutter's "do not support Swift Package Manager"
   warning in the iOS build log has turned into an error. Flutter moved its
   default `targetSdkVersion` to 37 (`FlutterExtension.kt`)? Then the
   Android 17 local-network permission is due
   ([scanning.md](scanning.md), Platform notes).
5. The Certificate Transparency log list:
   `python3 core/tls/tool/ct_log_list.py` writes `core/tls/src/ct_logs.rs`
   from Chromium's current list (logs are added twice a year; one missing
   shows its SCTs as from an unknown log, [tls.md](tls.md#transparency-and-ocsp)).
6. The map data of a trace, monthly (DB-IP publishes a new country lite
   file each month): `python3 app/tool/geo_data.py` rewrites
   `app/assets/geo/` ([trace-map.md](trace-map.md)); a country it has no
   point for stops it, to be added to its `EXTRA` table.
7. Crypto crates moved (rustls, ring, quinn, xfr, chacha20poly1305, hkdf,
   hmac, sha2): update [store/encryption.md](store/encryption.md). A new
   algorithm or protocol may need an updated ANSSI declaration.
8. All checks from `CLAUDE.md` and the device tests
   ([testing.md](testing.md)); for risky updates also a run on the physical
   iPhone and Android phone.
9. For a release: patch bump in the three version files,
   `docs/releases/vX.Y.Z.md` with the notable updates under "Changed", push.
   `tag-release` tags the commit once CI is green.

## Pins

- `rcgen = "=0.14.10"` in `core/bandwidth`: 0.14.12 breaks xfr's QUIC
  certificate — [bandwidth.md](bandwidth.md). Check before lifting.
- `flutter_rust_bridge = "=2.13.0"`: the Rust crate, the Dart package and
  the generated bindings must match.
