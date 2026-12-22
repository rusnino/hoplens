# Testing

## What runs today

| Layer | What it covers | Where |
|---|---|---|
| Rust unit tests | Packet building and parsing, statistics, DNS / WHOIS / ASN parsing, NAT64 synthesis; the doctor's resolver files and NTP replies | `cd core && cargo test` (offline); CI `core` on Linux, macOS and Windows (there also a live ping through the IP Helper API) |
| TLS check | Local servers with certificates from their own test CAs: trusted, trusted only by this system, an antivirus root (interception), unknown issuer, expired, another name, a handshake cut off, a plain-text server; STARTTLS dialogues of SMTP, IMAP, POP3, FTP and LDAP, with and without the upgrade offered, and one hidden by a firewall ; what a person types (`host:port`, `[v6]:port`, `https://` URLs) and the check it gets; `GET /` to a plain web server | `cargo test -p hoplens-tls` (offline) |
| TLS check in the app | Verdicts as cards (valid, intercepted, a self-signed router, expiring, STARTTLS with the greeting, no connection), the certificate, trust and times, JSON as `hoplens-tls/1`, History; a port scan's web and TLS ports with their `Server` and certificate, a TLS port opening its check; the target's Ports tab opening the check of the target | `flutter test test/widget_test.dart --plain-name TLS` |
| Network doctor in the app | Every layer as it runs, the verdict as a card (nothing wrong, a captive portal, a host that refuses), a layer's own page, a run saved as when it worked and what changed since (another router, a layer that now fails), the phone's proxy, a run per network and router chosen for the comparison (`DoctorBaseline.forNetwork`, the old single run migrated), Saved runs, a computer's `--save` file opened and compared with, text that is not a run refused, Forget, the run as `hoplens-doctor/1` JSON, History; Overview's "Why doesn't it work?"; in the core, the phone's case of an untrusted certificate (a warning when the device's trust cannot be read) and the comparison (`hoplens_doctor::baseline`); in the bridge, a Mac's run read back (`doctor_open`) | `flutter test test/widget_test.dart --plain-name doctor`; `flutter test test/doctor_baseline_test.dart`; `cargo test -p hoplens-doctor`; `cd app/rust && cargo test doctor` |
| Small tools | The subnet calculator: masks, /31 and /32, IPv6, kinds, reverse zones, splits, errors, sharing; Wake-on-LAN: a MAC in any spelling, the packet's bytes, broadcasts per prefix, a packet on loopback, waking and waiting for ping, saved devices, a send that fails, hidden on iOS | `flutter test test/subnet_test.dart`, `flutter test test/widget_test.dart --plain-name Wake-on-LAN`, `cargo test -p hoplens-scan wol` |
| Command-line tool | Text and JSON output, error messages, Ctrl-C, the doctor's targets, proxy settings (macOS, Windows) and clock source, the hosts file, man pages and completion; `cli/tests/mcp.rs` runs the real `hoplens mcp` over stdin/stdout as a client does (old and stateless sessions) | `cd core && cargo test` (the CLI is in the workspace); the release binaries in `cli-release`, on Windows after a smoke test of ping, trace and path MTU on loopback ([release.md](release.md)) |
| Network namespaces | Real Linux routers (client → r1 → r2 → server, IPv4 and IPv6): TTL, Time Exceeded, Unreachable, traceroute, path monitor, IPv4/IPv6 choice for a name (hosts file of the client namespace), path MTU with jumbo frames on a bridged LAN, IPv6 neighbours by an all-nodes ping on that LAN (grouped by interface identifier, an EUI-64 MAC, matched by name) | `HOPLENS_NETNS=1`, CI job `core / netns` |
| Live internet | Public DNS, WHOIS referrals, public IP, a TLS handshake, SNTP to public time servers | `HOPLENS_LIVE=1`, CI |
| xfr server | Bandwidth tests (TCP / UDP / QUIC, PSK, cancel) against an in-process xfr server; a server that cannot bind its port (xfr also takes UDP on it, which another test may hold) is retried on a fresh one | `cargo test -p hoplens-bandwidth` |
| Widget tests | Every screen on both UIs (Android Material 3, iOS Cupertino) with `FakeNetEngine` | `cd app && flutter test` |
| Screen sizes | Every tool with its results, All paths, a black hole, Overview, History, Tools and a target, on both UIs, at 320, 360, 375, 402 and 440 wide, phones in landscape (667 × 375, 874 × 402 with the Dynamic Island's insets), an unfolded foldable, iPad mini, iPad landscape and iPad 13" landscape; 200 % text at 320 × 568. Overflow fails a test. A path monitor keeps running, with the same screen state, while the window is rotated, unfolded and resized. Large windows: a rail on Android from 600, the iPad sidebar from 840, the tab bar below it; typed text and an open page stay through those changes; lists and forms stay under 720 wide. List–detail: a tool or a run beside its list, replaced by the next (a measurement keeps on), Android Back closes it, the open page moves to a pushed page and back as the window narrows and widens — also frame by frame across 840 — still measuring; every tour at 1280 × 800 with 200 % text. A target: a tapped hop's details and actions beside the hops (its row read as selected), a sheet again when narrower; Android: pages from Overview stay beside the rail, a sheet blocks it, another section closes them; iPad: action sheets as popovers below the button, without Cancel ([ux/screen-sizes.md](ux/screen-sizes.md)) | `flutter test test/screen_sizes_test.dart` |
| Measuring on tablets | The iPad sidebar lists a measurement from another section, marks the one on screen, a tap brings it back (also one replaced in the pane and left); Android's expanded rail lists it from 1200 wide and not at 1000; Overview's dashboard: a card with its chart read as a summary, Stop, Done, Clear, then "Nothing is measuring"; a tool on a target's other tab is brought to the front; on a phone the strip goes to another tab | `flutter test test/measuring_test.dart` |
| Keyboard and pointer | ⌘R / Ctrl+R starts a tool (the other platform's shortcut does nothing), Esc stops it and it is saved; only the page in front answers (not a measurement kept running out of sight); iPadOS's native key commands: the page in front's action sent to them ("Start", then "Stop", nothing on the Tools list), the commands run from the menu; a secondary click opens a hop's actions | `flutter test test/keyboard_pointer_test.dart` |
| Screenshots | Golden images of both UIs, light and dark (a screen only one platform has, such as the iOS hop context menu, only there) | `flutter test screenshots` |
| Builds | Android APK, unsigned iOS build with a symbol check of the Rust bridge | CI `android`, `ios` |
| Device tests | The built app with the real Rust core: interfaces, ICMP ping of 127.0.0.1 and ::1, a traceroute hop (and a UDP one on Android), a DNS lookup, the target screen tracing end to end, the whole app at the device's own size (the rail or the bottom bar, Tools, a tool; no overflow), keep-awake, report images, bandwidth against real iperf3 and xfr servers on the host | `flutter test integration_test -d <device>`; CI `android / device` (emulators: API 29 and 35, and API 35 as the Pixel Tablet and the Pixel Fold) and `ios / device` (an iPhone simulator; on the owner's Mac an iPad one too) |

**Netns multipath flake (fixed in December 2026).** Three times the
IPv6 multipath test lost every probe through one second-hop router in one
batch (r2 once, r2b once); a rerun passed. The tests run one at a time
(`--test-threads=1`), and the routers' ICMP rate limits are off and set per
namespace, so neither parallel tests nor rate limiting explain it. The
cause that fits: that test is the first IPv6 traffic through r1, so its
probes are the first packets on the r1–r2 and r1–r2b links; if the first
neighbour solicitation is lost, Linux asks again after 1 s — the probe
timeout. `netns-topology.sh up` now pings across every router link once
(IPv4 and IPv6) so the neighbour caches are warm, as on a network in use;
the CI step prints the routers' neighbour tables after it. (A sandbox
without IPv6 in namespaces skips the IPv6 tests, so this flake only shows
in CI.)

## Device tests

`app/integration_test/device_test.dart` runs the app with `RustNetEngine` —
Flutter UI, Rust bridge and native sockets together — on an emulator, a
simulator or a phone:

```bash
cd app && flutter devices
flutter test integration_test -d <device id> --dart-define=HOPLENS_LIVE=true
```

Without `HOPLENS_LIVE` the DNS check is skipped and nothing leaves the device.
In CI they run on Android emulators (API 29 and 35) and an iPhone simulator;
`tag-release` waits for those jobs like for the builds. Two more Android
emulators run them at large sizes, with the AVD hardware profiles
`pixel_tablet` (1280 × 800 dp, landscape: the rail and list–detail) and
`pixel_fold` (unfolded, about 840 dp wide), so "the app at this screen's
size" sees the rail and real fonts at those widths; they are
`continue-on-error` for now — a failure shows on the run but does not hold
back a release — until they have proved as steady as the phone ones. Where
the iOS jobs run on the owner's Mac (`main` and `v*` tags,
[self-hosted-runner.md](self-hosted-runner.md)) an iPad simulator runs them
after the iPhone, and since 2026-12-23 a failure there holds back a release
as the iPhone's does (it passed six runs of `main` in a row first); pull
requests test the iPhone only, as GitHub's macOS runners are scarce. On the Mac both take its newest
iOS runtime (the current Xcode's), on GitHub's runners the image's; a
simulator of the kind missing for that runtime is made from the newest
device type it takes, and every simulator is shut down after the tests.
Before the tests the job starts Settings on the simulator (at most 2
minutes): a simulator that starts no app stops the job there (only the
iPhone's on GitHub's runners goes on, with a warning). When the job does not pass — Settings,
the tests, or its time limit — a screenshot of the simulator and its launch
log are kept as the run's artifact `simulator-<device>` (7 days). On the
owner's Mac the simulators need the runner user's session on screen: in
the background they boot but start no app, not even Settings, which the
jobs there check first ([self-hosted-runner.md](self-hosted-runner.md)).
There both pass on iOS 27.3, an iPhone 18 Pro and an iPad mini (A20 Pro),
36 of 36 (2026-12-21). One
simulator's tests alone, without the build: Actions › ios › Run workflow,
"only" iPhone or iPad — on `main` that runs on the owner's Mac, on another
branch on GitHub's runners. CI runs them through
`.github/scripts/device-tests.sh`, which runs them once more when the Dart
Development Service fails to start (the API 35 emulator does that often,
before any test runs) and never for a failing test. Before that second run
it waits up to 5 minutes for the emulator to be back on adb and booted: on
v0.25.0 the emulator dropped off adb with the DDS failure, and the retry
found no device. `--no-dds` is no way
out: without DDS flutter_tools cannot listen for the integration_test golden
comparator and reports the file as failed even when every test passed.
The script also runs them once more when the app was built and then nothing
came for 5 minutes (`DEVICE_TESTS_STALL`, in seconds): the app never started
its tests. On v0.60.0's pull request the iOS simulator did that, silent from
the end of the Xcode build until the job's limit; a normal run prints its
first result within a minute of the build and then every few seconds. The
stuck run is stopped with everything it started, and the simulator is
rebooted (the emulator brought back on adb) before the second run. Each
device job stops after 40 minutes: a run where the emulator or simulator
never starts the app would otherwise hang for six hours. Known infrastructure
failures — Maven Central answering 429 while Gradle resolves plugins, a
simulator that builds the app but never starts it, a macOS job that no
runner picks up ("not acquired … capacity constraints") — clear on a re-run
of the failed job.

**Downloads and caches.** Maven Central and the Gradle plugin portal answer
GitHub's shared runner IPs with 429 Too Many Requests now and then, and
Flutter retries the build after 100 ms, too soon. Since 2026-12-22 a build
that fails on a download (429 or 5xx, "Could not GET", a reset or a read
timeout) is built again after 60 and then 120 s: `device-tests.sh` does it
for the device tests (before any test has run, so never for a failing
test), `.github/scripts/retry-downloads.sh` for the APK in the `build` job
(`RETRY_DOWNLOADS_WAIT` sets the pause). A third failure fails the job.
The Android jobs keep Gradle's downloads in the `setup-java` Gradle cache,
so a warm run asks Maven Central for little — when the cache is there. On
v0.76.0's merge it was not: the repository's caches (10 GB at most, the
least recently used pushed out) were full of pull requests' copies — a
2 GB Flutter SDK for each pull request's iOS jobs on GitHub's Macs, which
`main` never saves since it runs on the owner's Mac, and Rust caches keyed
by `Cargo.lock`, which every version changes. Caches are now saved from
`main` only (`save-if` for Swatinem/rust-cache, `cache-read-only` for
setup-java) and read everywhere; GitHub's Macs download Flutter for pull
requests instead of caching it.

**Bandwidth against real servers.** With `HOPLENS_BW_HOST` set, the device
tests also run the iperf3 client (TCP download, UDP upload at 20 Mbit/s)
against `iperf3 -s -p 5301`, and xfr (TCP both ways and QUIC with the
pre-shared key `hoplens-ci`, plus a wrong key refused) against the xfr
server example on port 5201. CI starts both on the host before the tests —
the emulator reaches it at 10.0.2.2 (`--dart-define=HOPLENS_BW_HOST=10.0.2.2`),
the simulator at 127.0.0.1. To run them against your own machine from a
phone on the same network:

```bash
iperf3 -s -p 5301 &
cargo run -p hoplens-bandwidth --example xfr_server --manifest-path core/Cargo.toml -- 5201 hoplens-ci &
cd app && flutter test integration_test -d <device id> --dart-define=HOPLENS_BW_HOST=<your machine's LAN IP>
```

### On an iPhone (from a Mac)

Needs Xcode that supports the phone's iOS, Flutter, CocoaPods and Rust with
`rustup target add aarch64-apple-ios aarch64-apple-ios-sim`.

1. Connect the iPhone by cable and trust the Mac. Turn on Settings → Privacy &
   Security → Developer Mode (it appears once Xcode has seen the phone; the
   phone restarts).
2. `open app/ios/Runner.xcworkspace` → target Runner → Signing &
   Capabilities → Team:
   - Apple Developer Program: your team, bundle ID unchanged.
   - Free Apple ID ("Personal Team"): set the bundle ID to
     `io.github.rusnino.hoplens.dev` locally and do not commit it, so the real
     ID stays clear for the paid account. Such installs expire after 7 days;
     trust the developer in Settings → General → VPN & Device Management.
3. Run the device tests as above with the iPhone's id, or
   `flutter run --release -d <id>` for the manual checks below.

### On an Android phone

1. Settings → About phone → tap Build number seven times; Developer options →
   USB debugging. Accept the computer's key on the phone. If `adb devices`
   lists nothing, set the USB mode to "Transfer files".
2. Run the device tests with the phone's id, or install the
   `hoplens-debug-apk` artifact of the `android` workflow with
   `adb install -r app-debug.apk`.
3. Predictive back (Android 13+) and enforced edge-to-edge (Android 15+) need
   a newer phone or the API 35 emulator.

### What only a real phone shows

Before a store release, on an iPhone and an Android phone:

| Check | How | Expected |
|---|---|---|
| iOS Local Network prompt | First ping or trace of the router (e.g. 192.168.1.1) | HopLens's explanation, then the system prompt; replies after Allow |
| iOS access turned off | Settings → Privacy & Security → Local Network → HopLens off; ping the router | "Local Network access is off for HopLens" with Open Settings |
| IPv6-only with NAT64 | Mac Internet Sharing with "Create NAT64 Network" (shown when you hold Option while opening its settings; the Mac needs a wired uplink to share over Wi-Fi); trace 1.1.1.1 and a host name | Works through NAT64, as App Review tests it |
| Mobile data and Wi-Fi | Ping, trace, monitor on each | Replies or clear timeouts, no crash |
| Background | Start the monitor, lock the phone, come back | Monitor resumes; nothing runs while locked |
| Bandwidth | Against `xfr serve` on the Mac ([bandwidth.md](bandwidth.md)): TCP, UDP, QUIC, with and without a pre-shared key | Results in every mode |

## Next: agent-driven smoke flows

**[tester-army/e2e](https://github.com/tester-army/e2e)** for agent-driven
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
