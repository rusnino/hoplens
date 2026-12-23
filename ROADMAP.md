# HopLens roadmap

What has shipped, what comes next, and the backlog. Release notes:
[docs/releases](docs/releases). How dependencies are kept current and what
that does to version numbers: [docs/dependencies.md](docs/dependencies.md).

## Releases

| Release | Scope |
|---|---|
| v0.1 ✅ | Ping, traceroute, DNS, WHOIS/ASN, network info |
| v0.2 ✅ | Continuous path monitor with per-hop timeline graphs, JSON export |
| v0.3 ✅ | Bandwidth tests against your own `xfr` server (TCP / UDP / QUIC, up / down / both, PSK) |
| v0.4 ✅ | Platform-native UI (Apple HIG on iOS, Material 3 on Android); Overview home with target-first flow (Ping / Trace / Monitor / Info for one host); hop actions; Android predictive back and edge-to-edge |
| v0.5 ✅ | IPv6 ping, traceroute and path monitor; IPv6-only / NAT64 networks (App Review): NAT64 for IPv4 literals, IPv6 first hop and DNS, plain-language errors |
| v0.6 ✅ | Store readiness: About screen with the privacy policy; iOS Local Network explanation and "access is off" state; iOS privacy manifest with a CI check; export-compliance key; explicit R8. v0.6.1: Open-source licenses screen (Rust crates via cargo-about, Flutter and Dart packages) |
| v0.7 ✅ | Path MTU discovery (Don't Fragment probes, the reporting router, black holes, TCP MSS); traceroute **Single path** (Paris) and **All paths** (multipath detection, 95 % MDA stopping rule) — [docs/probing.md](docs/probing.md) |
| v0.8 ✅ | LAN scan (ping sweep, TCP for devices that ignore ping, service ports and hints, names from the router / mDNS) and port scan (common / 1–1024 / custom, banners, rate and port limits, "scan only your own networks" notice); host info behind an ⓘ button — [docs/scanning.md](docs/scanning.md) |
| v0.9 ✅ | Bandwidth against iperf3 servers — own iperf3 client (TCP / UDP, up / down / both, busy servers' other ports) and a bundled list of ~145 public iperf3 servers from iperf3serverlist.net, refreshed by the weekly task — [docs/bandwidth.md](docs/bandwidth.md) |
| v0.10 ✅ | Share any result as mtr-style text, an image or a JSON file (Ping, Traceroute, Path monitor, port and LAN scans); the screen stays on while Ping, Monitor and bandwidth tests run; time in the background marked — [docs/sharing.md](docs/sharing.md) |
| v0.11 ✅ | Recent and favourite targets on Overview: the last 10 targets opened, ☆ to keep one under the search field, swipe or long-press to remove; stored on the phone only — [docs/privacy.md](docs/privacy.md) |
| v0.12 ✅ | Errors in plain words with what to try next (unknown host, no route, blocked DNS or WHOIS, refused connection, no ping on this phone), the original error kept as a detail — UX review §5.5 |
| v0.13 ✅ | Public iperf3 servers: Find the nearest — one ping to each listed server, the five fastest on top — [docs/bandwidth.md](docs/bandwidth.md) |
| v0.14 ✅ | Path verdict in Path monitor and Traceroute: loss counts only if it reaches the target, rate-limited and silent hops muted, where loss starts and where the delay is added — [docs/monitor.md](docs/monitor.md) |
| v0.15 ✅ | History tab: every finished run kept on the phone (last 200) to open, share and run again; bandwidth results shareable too — [docs/sharing.md](docs/sharing.md) |
| v0.16 ✅ | Lookup: DNS server choice — Public, This network (works where public DNS is blocked), Custom; one-tap pivots A → AS, NS/MX/CNAME → A, AS → WHOIS — [docs/lookup.md](docs/lookup.md) |
| v0.17 ✅ | Network info: connection verdict (NAT, carrier-grade NAT, IPv6) and friendly interface names; Overview names what you type and opens "router" / "my IP" — [docs/lookup.md](docs/lookup.md) |
| v0.18 ✅ | Accessibility: every screen at 200 % text on an iPhone SE, charts and verdicts read out by VoiceOver / TalkBack, named icon buttons, 48 dp targets and AA contrast on Android, tested on both UIs — [docs/accessibility.md](docs/accessibility.md) |
| v0.19 ✅ | Figures and charts: one precision rule and units on every number, tabular digits, loss coloured by threshold, Y axis with round values on latency and throughput charts, lost probes as × marks — [docs/ux/figures.md](docs/ux/figures.md) |
| v0.20 ✅ | Path monitor: Pause and Resume keep the session, New session starts over; one time axis under the hops; shared or per-hop latency scale; lost rounds as ×, quiet for rate-limited and silent hops — [docs/monitor.md](docs/monitor.md) |
| v0.21 ✅ | Ping: the probe log folds under the chart ("Show log (48)"), summary and chart on one screen; folded, it still says why probes fail — [docs/ux/figures.md](docs/ux/figures.md) |
| v0.22 ✅ | History: the network each run was on (Wi-Fi or mobile data, provider AS) and runs of one network at a time; error messages without stack traces after the anyhow update — [docs/sharing.md](docs/sharing.md) |
| v0.23 ✅ | Shared reports name the network of the run (text, image, JSON, History detail), noted when the run starts — [docs/sharing.md](docs/sharing.md) |
| v0.24 ✅ | History: compare two runs of the same target side by side — path hop by hop, loss, latency, throughput; changes marked only past ordinary jitter — [docs/sharing.md](docs/sharing.md) |
| v0.25 ✅ | Favourites: name them, drag to reorder, remove — in Edit favourites (also for screen readers: Move up / Move down) — [docs/sharing.md](docs/sharing.md) |
| v0.26 ✅ | Share a comparison of two runs — text, image and JSON (`hoplens-compare/1`) with both runs in full — [docs/sharing.md](docs/sharing.md) |
| v0.27 ✅ | Path monitor on one Paris flow: every probe of a session follows one path through load balancers, so each hop's graph shows one router and route changes are real — [docs/monitor.md](docs/monitor.md) |
| v0.28 ✅ | All paths: the **Paths** graph — load-balanced "diamonds" drawn from the flows each router shared with the next hop; read out for screen readers; `links` in JSON — [docs/probing.md](docs/probing.md) |
| v0.29 ✅ | All paths: tap a router in the Paths graph for its hop actions (ping, monitor, MTU, lookups) — [docs/probing.md](docs/probing.md) |
| v0.30 ✅ | Path MTU: a black hole located hop by hop — TTL-limited Don't Fragment probes show after which router large packets vanish — [docs/probing.md](docs/probing.md) |
| v0.31 ✅ | All paths: the Paths graph in the shared image and in History (rebuilt from the stored JSON) — [docs/sharing.md](docs/sharing.md) |
| v0.32 ✅ | Bandwidth: saved servers — ☆ keeps a server's kind and address (not its key) on the phone, a tap uses it again — [docs/bandwidth.md](docs/bandwidth.md) |
| v0.33 ✅ | LAN scan: NetBIOS names and workgroups of Windows machines and Samba servers (unicast UDP 137) — [docs/scanning.md](docs/scanning.md) |
| v0.34 ✅ | IP version per target: Automatic, IPv4 or IPv6 for a host name, remembered; NAT64 prefixes of every RFC 6052 length — [docs/probing.md](docs/probing.md) |
| v0.35 ✅ | iOS polish: large titles on Overview, History and Tools; pull to refresh on Overview and Network info (both platforms); touch and hold a hop for a context menu with its AS; notification haptics on verdicts — [docs/accessibility.md](docs/accessibility.md) |
| v0.36 ✅ | Path MTU: jumbo frames on the LAN — sizes up to the device's own link MTU (≤ 9216) toward local targets; a switch that drops them is named; a passing common MTU is confirmed with one byte more — [docs/probing.md](docs/probing.md) |
| v0.37 ✅ | Traceroute over UDP on Android: Paris flows by source port to port 33434, single path and all paths; the target's Port Unreachable is its reply — [docs/probing.md](docs/probing.md) |
| v0.38 ✅ | iperf3 on Android: TCP RTT under load and the phone's own retransmits from `TCP_INFO`, also sent to the server — [docs/bandwidth.md](docs/bandwidth.md) |
| v0.39 ✅ | LAN scan: VPN subnets (WireGuard, NetBird, Tailscale) after the local networks, and a wider range for subnets larger than a /24 (the /22 around the device, or the whole /23) — [docs/scanning.md](docs/scanning.md) |
| v0.40 ✅ | Bandwidth › Servers nearby: xfr servers that announce themselves over DNS-SD (`_xfr._tcp`; NWBrowser on iOS, NsdManager on Android) — [docs/bandwidth.md](docs/bandwidth.md) |
| v0.41 ✅ | iOS app icon: dark and tinted Home Screen appearances (iOS 18+) — [docs/store/listing.md](docs/store/listing.md) |
| v0.42 ✅ | Leave a running measurement with Back: it goes on, listed under **Measuring** at the top of Overview (status every second, Stop, a tap reopens it, "Done" with the result) with a count on the Overview tab — all tools, iperf3 / xfr included — [docs/running.md](docs/running.md) |
| v0.43 ✅ | When a measurement ends: a notice in the app (snackbar with Open / iOS banner) for one left with Back, a local notification with its result when the app is in the background (asked once, optional; no push service), and on iOS about 30 seconds of background time while one runs — [docs/running.md](docs/running.md) |
| v0.44 ✅ | Report a problem into GitHub Issues: a bug form, opened from About and from Share on any result, prefilled with app version, system and phone model; the result copied to paste. No server — [docs/feedback.md](docs/feedback.md) |
| v0.45 ✅ | LAN scan: names and kinds devices announce over Bonjour (AirPlay, Google Cast, printers, HomeKit, Home Assistant, file sharing, SSH, Apple devices); devices that only announce themselves are listed too — [docs/scanning.md](docs/scanning.md) |
| v0.46 ✅ | IP version (Automatic, IPv4, IPv6) on the Tools tab's screens and for Bandwidth servers, as on the target screen — [docs/probing.md](docs/probing.md) |
| v0.47 ✅ | Touch and hold for the AS preview (iOS) or the hop actions (Android) also on All paths routers — list and Paths graph — and Path MTU hops — [docs/accessibility.md](docs/accessibility.md) |
| v0.47.1 ✅ | Screen sizes: every screen tested at 320–440 wide, phones in landscape, a foldable and iPads, and 200 % text at 320; three rows that ran past the edge on a small phone with large text fixed — [docs/ux/screen-sizes.md](docs/ux/screen-sizes.md) |
| v0.48 ✅ | Small phones and landscape: choices that do not fit become a menu, Android's target tabs scroll, extra bar actions go under More, no large title and a smaller main button on a phone on its side — [docs/ux/screen-sizes.md](docs/ux/screen-sizes.md) |
| v0.49 ✅ | Large windows: a navigation rail on Android from 600 dp, a sidebar on iPad from 840 pt, a readable column (720) for lists and forms — [docs/ux/screen-sizes.md](docs/ux/screen-sizes.md) |
| v0.50 ✅ | List–detail in large windows: History and Tools show their list beside the opened run or tool; the open page moves between the pane and a pushed page when the window changes, still measuring. Resizing and multitasking (iPad windows, Stage Manager, split screen, desktop windows): every layout follows the window, tested frame by frame — [docs/ux/screen-sizes.md](docs/ux/screen-sizes.md) |
| v0.51 ✅ | Keyboard and pointer: ⌘R / Ctrl+R runs the page's main action, Esc stops it, a secondary click opens a hop's actions or a saved target's menu — [docs/ux/screen-sizes.md](docs/ux/screen-sizes.md) |
| v0.52 ✅ | `hoplens` command-line tool for macOS and Linux on the same core: ping, traceroute report (one Paris flow, mtr-style, names and AS per hop), path MTU with black holes, DNS, WHOIS, ASN, public IP, interfaces, port scan — text or JSON; release archives for 4 targets and `brew install rusnino/tap/hoplens` — [docs/cli.md](docs/cli.md) |
| v0.53 ✅ | A target in a large window: a hop's details and actions beside the hops (trace, monitor, MTU); Android's rail beside every page; iPad action sheets as popovers beside what was tapped — [docs/ux/tablet-review.md](docs/ux/tablet-review.md) |
| v0.54 ✅ | Measurements in sight on a tablet: **Measuring** in the iPad sidebar and Android's expanded rail (1200 dp and up), a tap brings a measurement to the front; Overview as a two-column dashboard with a live card per measurement (chart of the last 60 values, Stop, Clear) — [docs/running.md](docs/running.md) |
| v0.54.1 ✅ | Ping, Path MTU and the LAN scan over IPv4 from an iPhone, iPad or Mac behind NATs that drop ICMP identifier 0; `hoplens trace` shows its progress, waits at most 4 s for the routers' names and exits with 1 when the target never answered — [docs/probing.md](docs/probing.md), [docs/cli.md](docs/cli.md) |
| v0.55 ✅ | `hoplens` on any Linux: `.deb` packages (`amd64`, `arm64`) and static musl builds on every release; `hoplens ping` runs until Ctrl-C with its summary, Ctrl-C ends `trace` early with its report — [docs/cli.md](docs/cli.md) |
| v0.56 ✅ | `hoplens doctor`: interfaces, gateway, internet, DNS, captive portal and clock, IPv6, path MTU and a host checked in order, the first layer that breaks named with what to do, a Markdown report for a ticket (own addresses hidden on request); checks in `core/doctor` for the app later. `hoplens hosts`: blocks, overrides of DNS, conflicts, names checked against the resolver and DNS — [docs/doctor.md](docs/doctor.md), [docs/cli.md](docs/cli.md) |
| v0.56.1 ✅ | `hoplens doctor` on a Mac: interfaces without link-local noise (awdl0, llw0, idle utun), IPv6 addresses of one /64 counted, the grouped prefix hidden by `--hide-addresses`, "clock in sync", the run's duration — [docs/doctor.md](docs/doctor.md) |
| v0.57 ✅ | `hoplens mcp`: the diagnostics (doctor, ping, traceroute, path MTU, DNS, WHOIS, ASN, public IP, interfaces, port scan, hosts file) as Model Context Protocol tools on stdio for AI agents; MCP 2026-07-28 (stateless) and 2024-11-05 to 2025-11-25 (`initialize`); each call a `hoplens --json` child with a time limit, cancellable — [docs/mcp.md](docs/mcp.md) |
| v0.58 ✅ | `hoplens` on Windows: ping through the IP Helper API (`IcmpSendEcho2`, no administrator), interfaces and DNS servers from the adapters, the system proxy, the Windows hosts file, closed ports refused at once; DNS, WHOIS, ASN, `myip`, ports, `hosts`, `doctor` and `mcp`; a zip on every release and `scoop install hoplens` — [docs/cli.md](docs/cli.md), [docs/probing.md](docs/probing.md#windows) |
| v0.59 ✅ | `hoplens trace` and `hoplens mtu` on Windows through the IP Helper API: every TTL of a round in parallel (a classic ICMP traceroute — Windows picks the identifier, so no Paris flow), path MTU with Don't Fragment and the MTU a router reported from Windows' path cache, jumbo frames from the adapter's MTU; the doctor's path MTU and the LAN sweep in the core too — [docs/probing.md](docs/probing.md#windows), [docs/cli.md](docs/cli.md) |
| v0.60 ✅ | `hoplens man` and `hoplens completions`: manual pages (hoplens(1) and one per command, with exit status, permissions and examples) and completion scripts for bash, zsh, fish, PowerShell and Elvish, from the same definitions as `--help` (clap_mangen, clap_complete); installed by Homebrew and the `.deb`, in `man/` and `complete/` of the archives; host names and DNS record types complete too — [docs/cli.md](docs/cli.md#shell-completion-and-manual-pages) |
| v0.60.1 ✅ | `-4` / `-6` also as `--ipv4` / `--ipv6` (the man pages' synopsis showed the short-only flags as `[-4 ]`); CI: device tests that never start after the build (seen on the iOS simulator) are stopped after 5 silent minutes and run once more on a rebooted simulator, instead of hanging until the job's 40-minute limit — [docs/testing.md](docs/testing.md) |
| v0.61 ✅ | TLS check: `hoplens tls <host[:port] or URL>` and `core/tls` — protocol, cipher, certificate chain (names, issuer, expiry, key, SHA-256), trust by the public web (Mozilla roots) and by this system, so HTTPS interception (a company CA, an antivirus, a TLS-inspecting proxy) is told apart; DNS/TCP/TLS times and the HTTP first byte. The doctor checks HTTPS to www.google.com for interception (Web) and a target's certificate on TLS ports (Host); MCP tool `tls_check` — [docs/tls.md](docs/tls.md) |
| v0.61.1 ✅ | The doctor's clock from NTP: one SNTP request (RFC 4330, UDP 123, an ordinary socket, so the app can make it too) to time.cloudflare.com, then time.google.com — milliseconds instead of the HTTP `Date` header's whole seconds, and the time also where port 80 is closed; the `Date` header stays the fallback, the Web step names the source, `--json` gains `clock_source`, `clock_server` and `clock_skew_ms` — [docs/doctor.md](docs/doctor.md) |
| v0.62 ✅ | STARTTLS in the TLS check: SMTP (25, 587, 2525), IMAP (143), POP3 (110), LDAP (389, 3268), FTP (21) and PostgreSQL (5432) upgrade the connection first, chosen by the port or `--starttls`; the server's greeting, the exchange's time, and whether the server refuses TLS or a firewall's SMTP inspection strips STARTTLS (Cisco ASA/FTD `XXXXXXXA`). The doctor checks a target on those ports the same way; MCP `tls_check` takes `starttls` — [docs/tls.md](docs/tls.md#starttls) |
| v0.63 ✅ | Service profiles: `hoplens check <profile.json>` — the services IT lists (`hoplens-profile/1`: hosts or `https://` pages with their ports) checked in parallel: the name through the system resolver, every port, TLS and STARTTLS certificates (a company CA is fine), a page's HTTP status, and the clock against the domain controller (LDAP root DSE `currentTime`; Kerberos fails past 5 minutes). `--example`, `--json` (`hoplens-check/1`); MCP tool `service_check` — [docs/profiles.md](docs/profiles.md) |
| v0.64 ✅ | TLS check, next: URL targets (`smtp://`, `smtps://`, `imap(s)://`, `pop3(s)://`, `ldap(s)://`, `ftp(s)://`, `postgres://`, `mysql://` — the scheme sets the port and STARTTLS, credentials in it are dropped), STARTTLS for XMPP (5222, 5269) and MySQL / MariaDB (3306), the certificate's embedded Certificate Transparency timestamps, and a stapled OCSP answer (good / revoked / unknown, its dates; revoked is a finding) — [docs/tls.md](docs/tls.md) |
| v0.65 ✅ | The doctor compared with when it worked: `hoplens doctor --save FILE` keeps a run, `--compare FILE` adds what changed since — interfaces (IPv4, IPv6 /64), VPN, gateway, DNS servers, proxy, provider (AS), public addresses, the clock, and every layer whose result changed (text, `-r` table, `--json` `changes`); MCP `doctor` takes `baseline` — [docs/doctor.md](docs/doctor.md#compared-with-when-it-worked) |
| v0.66 ✅ | Which process holds a connection or port: `hoplens sockets` — this computer's TCP and UDP sockets, listening ones first, with the local and remote address, the TCP state and the process holding each (PID and name; `-v` the executable's path and the user); filters for an address, a network or a host name, `-p` ports, `-l` listening, `-t` / `-u`, `-4` / `-6`, `-P` a process; TIME_WAIT counted (`-a` lists it). No root: Linux reads /proc (other users' processes unnamed, their user shown), macOS libproc (other users' processes counted), Windows the IP Helper tables (every PID and name); it says what it could not see and suggests sudo. `--json` (`hoplens-sockets/1`), exit status 1 when nothing matches; MCP tool `local_sockets` — [docs/cli.md](docs/cli.md#sockets) |
| v0.67 ✅ | TLS check in the app: Tools › TLS check, a target's Ports tab and a port scan's TLS ports — the certificate, trust for the public web, interception, revocation from a stapled OCSP answer, Certificate Transparency, STARTTLS, the connection and times, shared as `hoplens-tls/1`; the same targets as `hoplens tls` (URLs with their schemes, through `hoplens_tls::Target`); a port scan asks its open web and TLS ports what they are (`Server`, the certificate) — [docs/tls.md](docs/tls.md#in-the-app) |
| v0.67.1 ✅ | `hoplens tls` chooses STARTTLS and the HTTP request as the app does (core's `Target::options`): an HTTP request on every web port the app asks — 443, 4443, 5001, 6443, 8443, 9443 — not only 443 and 8443 — [docs/tls.md](docs/tls.md) |
| v0.68 | Small tools: a **subnet calculator** (IPv4 and IPv6: network, mask, wildcard, broadcast, host range and count, kind of address, reverse-DNS zone, split into longer prefixes; starts with this device's network) and **Wake-on-LAN** on Android (the magic packet to every local broadcast or through a router, then ping until the computer answers; devices saved by name). Core: `hoplens_scan::wake` — [docs/lookup.md](docs/lookup.md#subnet-calculator), [docs/scanning.md](docs/scanning.md#wake-on-lan) |
| v0.69 | The **network doctor** in the app: Tools › Network doctor and Overview › Why doesn't it work? — interfaces, router, internet, DNS, the web (captive portal, clock, HTTPS interception), IPv6, path MTU and an optional host, the first layer that breaks named with what to do; **Save as when it worked** and what changed since. Core: the report's JSON (`hoplens_doctor::json`) and the comparison (`hoplens_doctor::baseline`) move from the CLI into the core for both; DNS servers from the platform (`Options::dns_servers`); an untrusted certificate is a warning when the device's trust cannot be read — [docs/doctor.md](docs/doctor.md#in-the-app) |
| v0.70 | iPad: between 600 and 840 pt (11" and mini upright) the **tab bar at the top**, as iPadOS 18 has it — over a section's first page, gone on the pages opened from it; **pointer effects** — rows light up under a trackpad or mouse, bar buttons get a highlight, the main button lifts, the sidebar's rows too — [docs/ux/screen-sizes.md](docs/ux/screen-sizes.md), [docs/ux/tablet-review.md](docs/ux/tablet-review.md) §1 |
| v0.71 | **Workspace** (Tools › Workspace): up to four pinned hosts pinged every second side by side, each with its last round trip, loss, average, p95 and two minutes of bars — two a row on a tablet, one on a phone; kept between launches, favourites offered to pin; Pause, Share — [docs/running.md](docs/running.md#workspace-since-v071) |
| v0.72 | The TLS check asks **this phone's own certificate check** too (iOS `SecTrust`, Android's trust manager, through `rustls-platform-verifier`): a company or profile CA reads as trusted by this phone only, not "not trusted"; the port scan's TLS answers and the Network doctor use it as well. The phone's check may ask the CA about revocation online (privacy policy). Core: `Trust::device` / `Trust::with_device`, `check_trusting`, `web_answers_trusting`, the doctor's `Options::trust` — [docs/tls.md](docs/tls.md#in-the-app) |
| v0.73 | Network doctor, next: **the phone's own proxy** as a fact (Android's for the network or its global one, iOS's per-network HTTP/HTTPS/SOCKS/PAC/WPAD), in the JSON and the comparison; **a saved run per network** (the kind of connection and provider, and the router — ten at most), a check compared with its own network's; **Saved runs**, each opening as its report; **a run from a computer** (`hoplens doctor --save`) opened from a file or pasted, read and compared with on the phone. Bridge: `doctor_open` — [docs/doctor.md](docs/doctor.md#in-the-app) |
| v0.74 | LAN scan: **IPv6 neighbours** on Android — an all-nodes ping (ff02::1) from the link-local address and from every global or unique-local /64 of the interface; one device per interface identifier, the MAC of an EUI-64 address, names from the network's DNS and matched to the IPv4 devices by name; an **IPv6** section, the share's rows and JSON. Core: `hoplens_probe::all_nodes_v6`, `hoplens_scan::ipv6_neighbours` / `match_ipv4` / `eui64_mac`; netns test on the jumbo LAN — [docs/scanning.md](docs/scanning.md#ipv6-neighbours) |
| v0.75 | iPad keyboard: **⌘R and Esc listed by iPadOS** — the menu bar (iPadOS 26) or the overlay shown while ⌘ is held — as native `UIKeyCommand`s in a Measurement menu, named after the page in front's action ("Check again", "Stop") and enabled only when it applies; chosen from the menu or pressed, they run it through Dart — [docs/ux/screen-sizes.md](docs/ux/screen-sizes.md) |
| v0.76 | Network doctor: **Open in HopLens** — a run `hoplens doctor --save` wrote opens straight from AirDrop, Files, a file manager or a messenger (an iOS document type for JSON, Android `VIEW` / `SEND` intents), is kept with the saved runs and shown as its report — [docs/doctor.md](docs/doctor.md#in-the-app) |
| v0.77 | TLS check: **versions and ciphers** a server accepts — SSL 3.0 to TLS 1.3 and every cipher suite, graded (strong, CBC, no forward secrecy, weak) with the server's own order, from hand-built ClientHellos in `core/tls` (no raw sockets), on a tap — [docs/tls.md](docs/tls.md#versions-and-ciphers) |
| v0.78 | TLS check: **revocation from the CA** — its OCSP responder, else its CRL, at the addresses in the certificate, the answer's signature checked against the issuer (`hoplens_tls::revocation`); a signed *revoked* is the verdict — and the **SCTs of a TLS 1.2 handshake** (`handshake_scts`); asked once the check is done — [docs/tls.md](docs/tls.md#revocation-from-the-ca) |
| v0.79 | iOS 26 **Liquid Glass app icon**: an Icon Composer file (`ios/Runner/AppIcon.icon`) with the lens, the path and the target hop as glass layers over the brand teal; the asset catalog's icons stay for iOS 15–18 — [docs/store/listing.md](docs/store/listing.md#graphics) |
| v0.80 | TLS check: **signatures checked** — each SCT by its log's key from Chromium's CT log list, with Chrome's policy (two or three valid, two operators), and the stapled OCSP answer by its CA; **delta and partitioned CRLs** in the revocation check — [docs/tls.md](docs/tls.md#transparency-and-ocsp) |
| v0.81 | TLS check: the **key exchange groups** a server accepts in TLS 1.3 — post-quantum X25519MLKEM768 and the other ML-KEM hybrids, the curves, FFDHE — and the one it prefers, each asked with a hello without a key share (the HelloRetryRequest names it), in Versions and ciphers — [docs/tls.md](docs/tls.md#key-exchange-groups) |
| v0.82 | A **map of a trace**: each hop in the country its address is registered in (DB-IP Lite, CC BY 4.0) on a Natural Earth world map, lines in hop order, zoomed to the path, a sentence for screen readers; offline, shipped with the app; `country` per hop in the JSON — [docs/trace-map.md](docs/trace-map.md) |
| v0.85 | `hoplens sockets`, next: **other users' sockets on macOS without sudo** — the kernel's socket lists that `netstat` reads (`net.inet.tcp.pcblist_n`, `net.inet.udp.pcblist_n`) give every socket with its user and the process that last used it, merged with libproc's exact holders; TIME_WAIT counted as on the other systems; **the services behind `svchost.exe`** on Windows — `svchost.exe (Dnscache)`, for any process that runs services, from the Service Control Manager without administrator rights; `services` in the JSON, `-P` matches a service — [docs/cli.md](docs/cli.md#sockets) |

## Backlog

Ideas and follow-ups not yet scheduled into a release. When one is picked
up, it moves into a release row above. ⛔ = likely to fail App Store / Google
Play review if left undone. UX items come from the
[UX review](docs/ux/ux-review.md) (§ numbers refer to it).

**On real devices** — needs the phones: an iPhone 13 Pro (iOS 27), a
MacBook (Apple silicon), a Huawei Y9s (Android 10); the checklist:
[docs/testing.md](docs/testing.md#what-only-a-real-phone-shows)

- [ ] The release build on a physical Android phone and iPhone: the device
      tests, then the manual checks in [docs/testing.md](docs/testing.md#what-only-a-real-phone-shows)
- [ ] On a real iPhone: the first LAN scan while the Local Network question
      is still open, and names via mDNS — [docs/scanning.md](docs/scanning.md)
- [ ] On real phones: Bandwidth › Servers nearby finds an `xfr serve` on the
      same Wi-Fi (iOS and Android), and says so when Local Network is off —
      [docs/bandwidth.md](docs/bandwidth.md)
- [ ] Test on a real IPv6-only network with NAT64 (macOS Internet Sharing
      "Create NAT64 Network" reproduces App Review's setup) and confirm iOS
      delivers ICMPv6 Time Exceeded to datagram sockets —
      [docs/probing.md](docs/probing.md)
- [ ] On a real iPhone and an iPad: the share sheet with all three formats,
      Save Image (the Add to Photos question) and where the iPad popover
      points (the page's top right, not the Share button itself) —
      [docs/sharing.md](docs/sharing.md)
- [ ] On real phones (v0.73): a Wi-Fi with a manual proxy and one with a
      PAC URL show under the Network doctor's This device; Saved runs ›
      Open a file picks a `hoplens doctor --save` file AirDropped to the
      iPhone and one sent to the Huawei by a messenger —
      [docs/doctor.md](docs/doctor.md#in-the-app)
- [ ] On the MacBook (the iPad app on Apple silicon) or an iPad (v0.75): the
      Measurement menu names ⌘R after the page's action, ⌘R and Esc run it,
      and Esc still closes a sheet when nothing is measuring —
      [docs/ux/screen-sizes.md](docs/ux/screen-sizes.md)
- [ ] On real phones (v0.76): a `hoplens doctor --save` file AirDropped
      to the iPhone offers HopLens and opens as its report, from Files too,
      with the app closed and running; on the Huawei, the same file from a
      messenger (Telegram's Open with, and Share) and from Files —
      [docs/doctor.md](docs/doctor.md#in-the-app)
- [ ] On real phones (v0.77): Versions and ciphers for a public site, the
      router's web interface and a mail server's STARTTLS port, on Wi-Fi and
      mobile data (a carrier's middlebox may answer old hellos itself) —
      [docs/tls.md](docs/tls.md#versions-and-ciphers)
- [ ] On real phones (v0.78): Revocation, from its CA for a Let's Encrypt
      site (CRL only), a DigiCert or Sectigo one (OCSP), and revoked.badssl.com
      (revoked), on Wi-Fi and mobile data —
      [docs/tls.md](docs/tls.md#revocation-from-the-ca)
- [ ] On the iPhone (v0.79): the Liquid Glass icon on the Home Screen in
      the default, dark, tinted and clear looks, and in Icon Composer's
      preview on the Mac; tune `AppIcon.icon` there if it reads poorly —
      [docs/store/listing.md](docs/store/listing.md#graphics)
- [ ] On real phones (v0.80): the Certificate Transparency row for a few
      public sites (logs named, signatures checking, Chrome's policy met)
      and a stapled OCSP answer "signed by its CA" (a DigiCert site) —
      [docs/tls.md](docs/tls.md#transparency-and-ocsp)
- [ ] On real phones (v0.82): the map of a trace to a far host (from
      Almaty to example.com or 1.1.1.1), in both modes and themes; how long
      the first map takes to appear — [docs/trace-map.md](docs/trace-map.md)
- [ ] On real phones (v0.81): Key exchange (TLS 1.3) for Cloudflare and
      Google sites (post-quantum expected), a router and a mail server —
      [docs/tls.md](docs/tls.md#key-exchange-groups)
- [ ] On the Huawei Y9s (v0.74): the LAN scan's IPv6 section on a Wi-Fi
      with IPv6 — Android's ping socket sends to ff02::1 and the neighbours
      answer — [docs/scanning.md](docs/scanning.md#ipv6-neighbours)
- [ ] On a real iPhone: the Local Network alert and the "access is off"
      message for ICMP probes (v0.6 maps `EHOSTUNREACH`) —
      [docs/store/compliance.md](docs/store/compliance.md)
- [ ] Predictive back and edge-to-edge on a physical Android 15+ device
      (enabled in v0.4, so far verified only in tests; the Huawei Y9s has
      Android 10) — [docs/testing.md](docs/testing.md#what-only-a-real-phone-shows)
- [ ] VoiceOver / TalkBack pass on a physical phone (200 % text, chart
      descriptions and labels are tested since v0.18) —
      [docs/accessibility.md](docs/accessibility.md)
- [ ] iPhone 13 Pro and Huawei Y9s with Display Zoom / the largest
      Display size; the iPad app on the MacBook (Apple silicon) —
      [docs/ux/screen-sizes.md](docs/ux/screen-sizes.md)
- [ ] On a real iPhone: Don't Fragment on ICMP datagram sockets and delivery
      of "Fragmentation Needed" / "Packet Too Big" to them; on an iPad or Mac
      with jumbo Ethernet, the link MTU read from `getifaddrs` —
      [docs/probing.md](docs/probing.md)
- [ ] On an iPhone behind a NAT that drops ICMP identifier 0 (the
      provider's network where the Mac found it): ping, path MTU and the LAN
      scan answer since v0.54.1 — [docs/probing.md](docs/probing.md)

**Platform guidelines and store readiness**

- [ ] Android 17: with the move to target API 37 (Flutter's default is 36),
      declare and request `ACCESS_LOCAL_NETWORK`, explain `EPERM` / timeouts
      as on iOS, add an API 37 emulator to the device tests. Not before:
      Google asks apps targeting 36 not to declare or request it —
      [docs/scanning.md](docs/scanning.md)
- [ ] Wake-on-LAN on iOS: ask Apple for the multicast entitlement
      (`com.apple.developer.networking.multicast`, a request form in the
      developer account, by Ruslan), add it to the app's entitlements and
      list the tool on iOS too; the LAN scan's IPv6 all-nodes ping needs it
      as well — [docs/scanning.md](docs/scanning.md#wake-on-lan)
- [ ] France: after ANSSI's attestation is uploaded to App Store Connect, add
      Apple's code to `Info.plist` as `ITSEncryptionExportComplianceCode` —
      [docs/store/encryption.md](docs/store/encryption.md)

**Screen sizes: small and large phones, foldables, tablets** —
[docs/ux/screen-sizes.md](docs/ux/screen-sizes.md)

- [ ] ⛔ Tablet screenshots into the stores: the 13" iPad set to App Store
      Connect, the 10" set to Play (both rendered in
      `docs/screenshots/store/`), and Play's large-screen app quality
      checklist — [docs/store/listing.md](docs/store/listing.md)

**Features**

- [ ] Bandwidth: keep an xfr pre-shared key in the iOS Keychain / Android
      Keystore (needs a decision: platform encryption and the export
      declarations) — [docs/bandwidth.md](docs/bandwidth.md)
- [ ] Public iperf3 servers: refresh the list in the app between releases
      (its host would see the user's IP: update the privacy policy) —
      [docs/bandwidth.md](docs/bandwidth.md)
- [ ] Bug reports without a GitHub account: an in-app form → a relay (e.g. a
      Cloudflare Worker with an Issues-only token) that opens the issue.
      **Needs a decision**: the app would send data to the developer (privacy
      policy, App Store label, Play data safety) — [docs/feedback.md](docs/feedback.md)
- [ ] Android foreground service, so measurements keep running with the
      screen locked (iOS does not allow this; FGS type must be justified in
      Play Console). **Plans only: waits for the decision, do not start** —
      [docs/running.md](docs/running.md)
- [ ] LAN scan: IPv6 neighbours on iOS (needs Apple's multicast entitlement,
      as Wake-on-LAN), and link-local addresses with their interface zone
      (`%wlan0`) through the tools, so a link-local-only neighbour opens as
      a target — [docs/scanning.md](docs/scanning.md#ipv6-neighbours)
- [ ] `hoplens lan`: the IPv6 neighbours too (`hoplens_scan::ipv6_neighbours`,
      in the core since v0.74) — [docs/scanning.md](docs/scanning.md#ipv6-neighbours)

**Ideas from other apps** — what they have and HopLens does not yet:
[docs/competitors.md](docs/competitors.md#ideas)

- [ ] Home-screen widgets on iOS and Android (this network, the last check,
      a monitor running) and a Live Activity for a running monitor on iOS —
      [docs/competitors.md](docs/competitors.md#ideas)
- [ ] The map of a trace in a shared image and in History (they show the
      hop table), and countries in `hoplens trace` —
      [docs/trace-map.md](docs/trace-map.md#not-yet)
- [ ] Hosts and web pages watched over time (up or down, latency, HTTP
      status), with a notification when one goes down; needs the app to run
      in the background (the Android foreground service, iOS's limits) —
      [docs/competitors.md](docs/competitors.md#ideas)
- [ ] A Wi-Fi analyzer on Android: nearby networks, channels, signal
      (Android asks for location to list them; iOS has no such API) —
      [docs/competitors.md](docs/competitors.md#ideas)
- [ ] A notification when a new device joins the home network (background,
      as above) — [docs/competitors.md](docs/competitors.md#ideas)
- [ ] Ping from elsewhere in the world through an open network of probes (a
      third-party service: the privacy policy changes) —
      [docs/competitors.md](docs/competitors.md#ideas)
- [ ] A DNS-leak and VPN check: whether DNS queries leave the tunnel (needs
      a server that sees them) — [docs/competitors.md](docs/competitors.md#ideas)
- [ ] Apple Watch: a running monitor at a glance (a native watchOS target,
      Flutter does not run there) —
      [docs/competitors.md](docs/competitors.md#ideas)

**Desktop and command line** — plan and decisions:
[docs/desktop.md](docs/desktop.md); the CLI: [docs/cli.md](docs/cli.md)

- [ ] Spike: the monitoring console's screen in Tauri 2 and in egui
      (size, RAM / CPU with 10 targets, start-up, tray, ease for agents) —
      the winner becomes the console; Flutter desktop traceroute and monitor
      screens on macOS and Windows — [docs/desktop.md](docs/desktop.md)
- [ ] Windows probe backend, the rest: raw sockets with UAC for UDP and
      Paris traces, check `TCP_ICMP_ERROR_INFO` for a TCP trace without
      admin; path MTU and traceroute through real routers checked on a
      Windows PC (CI runners filter ICMP beyond the host) —
      [docs/probing.md](docs/probing.md#windows), [docs/desktop.md](docs/desktop.md)
- [ ] CLI on Windows: winget, a native ARM64 build (ring needs clang
      there), VPN adapters recognised by their driver, not only by name —
      [docs/cli.md](docs/cli.md)
- [ ] Bandwidth tests on Windows (before a `hoplens` bandwidth command or
      HopLens desktop there): xfr's UDP at a fixed rate reaches about 4 of
      50 Mbit/s on Windows (its pacing sleeps; the timer is coarse there —
      the test is skipped on Windows), and the computer's own RTT and
      retransmissions need `SIO_TCP_INFO` — [docs/bandwidth.md](docs/bandwidth.md)
- [ ] TLS check, next: SCTs in a TLS 1.3 handshake (needs the key);
      post-quantum key exchange in hoplens' own handshake once rustls'
      ring provider has it (the server's groups are asked since v0.81); service
      profiles with these URL schemes — [docs/tls.md](docs/tls.md)
- [ ] CLI: `hoplens wake <mac>` over `hoplens_scan::wake` (the app's
      Wake-on-LAN since v0.68), with `--to` and `--port` —
      [docs/scanning.md](docs/scanning.md#wake-on-lan)
- [ ] CLI: `hoplens tls --revocation` over `hoplens_tls::revocation` and
      `check_addr_chain` (the app asks the CA since v0.78), the SCTs checked
      by `hoplens_tls::transparency` with the handshake's
      (`handshake_sct_list`) in `--chain`, and `stapled_signed` on the OCSP
      line (the app since v0.80) —
      [docs/tls.md](docs/tls.md#revocation-from-the-ca)
- [ ] CLI: `hoplens tls --versions` over `hoplens_tls::accepts` (the
      app's Versions and ciphers since v0.77), with the `accepts` object in
      `--json` — [docs/tls.md](docs/tls.md#versions-and-ciphers)
- [ ] CLI: `hoplens ports` asks open web and TLS ports what they are, as
      the app does (`hoplens_scan::web_answers`) —
      [docs/tls.md](docs/tls.md#in-the-app)
- [ ] CLI: a live TUI for `trace` and `ping` (ratatui), UDP and all-paths
      traces, LAN scan and bandwidth commands; an AUR package and an APT
      repository for the `.deb` —
      [docs/cli.md](docs/cli.md)
- [ ] `hoplens agent` (a remote vantage point for reverse traces), and
      for `hoplens mcp` the Streamable HTTP transport (an agent on another
      machine) — [docs/cli.md](docs/cli.md), [docs/mcp.md](docs/mcp.md)
- [ ] HopLens desktop: the Flutter app on macOS and Windows (macos_ui /
      fluent_ui, tray, launch at login); macOS via Developer ID +
      notarization → cask in `rusnino/homebrew-tap`, Mac App Store later;
      Windows via MSIX → Microsoft Store — [docs/desktop.md](docs/desktop.md)
- [ ] Monitoring console (macOS, Windows): tray / menu bar, background
      monitoring of several targets, history in SQLite, alerts (notification,
      webhook, Telegram) — [docs/desktop.md](docs/desktop.md)
- [ ] HelpDesk, the rest: which proxy a PAC file picks —
      [docs/doctor.md](docs/doctor.md), [docs/desktop.md](docs/desktop.md)
- [ ] `hoplens sockets`, next: on macOS the app a system daemon's socket
      works for (`so_e_pid`, netstat -v's `epid`); on Windows, in an
      `svchost.exe` that runs several services, the one that opened the
      socket (`GetOwnerModuleFromTcpEntry`, as an administrator) —
      [docs/cli.md](docs/cli.md#sockets)
- [ ] Service profiles, next: plain `http://` pages, the proxy or PAC file
      for each service, a Kerberos ticket for a service, a profile fetched
      from a URL, a Markdown report for a ticket, profiles in the app (MDM
      managed configuration) — [docs/profiles.md](docs/profiles.md)
- [ ] Desktop-only probing that needs privileges (TCP SYN traceroute,
      LLDP / CDP neighbours): an option of the desktop tools, never in
      `core/` — [docs/desktop.md](docs/desktop.md)

**Platform and tooling**

- [ ] iOS: build the Rust bridge via Swift Package Manager instead of
      CocoaPods — decided to wait for cargokit / flutter_rust_bridge to
      support it (checked at each dependency update); the prebuilt
      XCFramework plan stays ready: [docs/ios-swiftpm.md](docs/ios-swiftpm.md)
- [ ] Report upstream: rcgen 0.14.12 breaks xfr's QUIC certificate (pinned
      to 0.14.10) — [docs/bandwidth.md](docs/bandwidth.md)
- [ ] Device tests of pull requests use iOS 26.5, the newest simulator
      runtime on `macos-latest` in December 2026; `main` and tags run them
      on iOS 27.3 on the owner's Mac since 2026-12-21 — move pull requests
      to iOS 27 when the runner image has it —
      [docs/testing.md](docs/testing.md#device-tests)
- [ ] Agent-driven smoke flows and store screenshots with tester-army/e2e —
      [docs/testing.md](docs/testing.md)

**Release** — steps in [docs/release.md](docs/release.md)

- [ ] Before the first submission: run the app-store-compliance guard
      again (external tool, not vendored) and walk the store-side
      checklist — privacy URL, App Privacy / Data safety, age ratings,
      export compliance and France (ANSSI), Play trader status, developer
      verification — [docs/store/compliance.md](docs/store/compliance.md)
- [ ] Android upload key in GitHub secrets (made by Ruslan, never through
      an agent) — [docs/release.md](docs/release.md)
- [ ] Self-hosted runner on the owner's Mac for the macOS jobs of `main`
      and `v*` tags (pull requests stay on GitHub's runners): ready in the
      repository — routing by the variable `MAC_RUNNER`, a root-owned guard
      that lets a job start only for a commit `main` contains, rulesets so
      that only the owner changes `main`, a standard user `hoplens-ci` for
      the runner; left to do on the Mac and switch on —
      [docs/self-hosted-runner.md](docs/self-hosted-runner.md). It frees the
      tag too, which waits for macOS: `tag-release` needs `core` (its macOS
      leg) and `ios` green, and v0.61.1 waited over three hours on 2026-12-17
      — the iOS build got no runner three times, past `requeue`'s two
      re-runs. The other way, without a Mac: tag on Linux, Windows and
      Android and check macOS and iOS after the tag, at the price of a
      release whose iOS build is not checked yet —
      [docs/release.md](docs/release.md)
- [ ] ⛔ Real-device screenshots for both platforms and a Play feature
      graphic (1024×500) — [docs/store/listing.md](docs/store/listing.md#graphics)
- [ ] Google Play: Play Console account, internal testing, closed test
      (12 testers × 14 days), automated uploads via a service account —
      [docs/release.md](docs/release.md)
- [ ] iOS: Apple Developer Program, signing with `fastlane match`, TestFlight
      — [docs/release.md](docs/release.md)

Not planned in the app: TCP SYN traceroute (needs raw sockets, unavailable to
mobile apps); on the desktop it is in the backlog above.

## Done outside a release

From the backlog, finished without a release of their own (CI, tooling,
dependencies):

- CI check that fails when the set of crypto crates in the app changes,
  so the encryption inventory and the ANSSI declaration stay accurate —
  [docs/store/encryption.md](docs/store/encryption.md)
- RustSec advisories in CI: `cargo deny check advisories` on the
  shipped crates daily and on dependency changes; a scheduled hit opens an
  issue (workflow `advisories`, `app/rust/deny.toml`)
- Dependabot alerts on (Cargo, pub, GitHub Actions)
- Advisories for the Dart packages in CI: OSV-Scanner on
  `app/pubspec.lock`, same workflow and issues
- Dependabot version updates for GitHub Actions (weekly, grouped); Rust
  and Dart are updated by the weekly task, which regenerates licences
- Pin the toolchains (`FLUTTER_VERSION`, `RUST_VERSION` in the
  workflows) and bump them in the monthly dependency release
- Weekly dependency update by a scheduled agent run (Mondays 08:59
  Almaty) as a pull request to merge; on the first Monday of a month it
  also bumps the patch version — [docs/dependencies.md](docs/dependencies.md)
- Device tests: Flutter `integration_test` with the real Rust core on
  Android emulators (API 29, 35) and an iOS simulator in CI, also runnable
  on phones — [docs/testing.md](docs/testing.md)
- Device tests: bandwidth runs against a real `iperf3 -s` (TCP, UDP)
  and an xfr server (TCP, QUIC, pre-shared key) on the CI host —
  [docs/testing.md](docs/testing.md)
- Netns CI flake: IPv6 multipath test sometimes lost one path's
  probes at hop 2 — neighbour caches now warmed when the topology comes
  up — [docs/testing.md](docs/testing.md)
- Traceroute: checked what a flow id held by another socket does — the
  bind succeeds and the path holds, but the newest socket takes the
  replies; new flows now avoid the ids the app's open sockets hold
  (v0.33.1) — [docs/probing.md](docs/probing.md)
- CI check that 64-bit native libraries stay 16 KB-aligned (Play
  requirement), in the Android and release builds —
  [docs/store/compliance.md](docs/store/compliance.md)
- `tag-release` starts the `release` build for a new tag once the upload
  key is in the secrets, so the signed APK is attached without a manual
  run — [docs/release.md](docs/release.md)
- `requeue` re-runs CI jobs that GitHub cancelled for want of a macOS
  runner and then starts `tag-release`; `cli-release` builds both Mac
  binaries on one runner — [docs/release.md](docs/release.md)
- `cli-release` without waiting for macOS: the Linux and Windows
  archives, the `.deb` packages and the Scoop manifest go out as soon as
  their builds are done, the Mac archives and the Homebrew formula (it
  names the Mac archives) once the macOS build is; a cancelled macOS build
  re-run by `requeue` delays Homebrew alone (v0.60.1 waited half an hour
  for a runner). One composite action with the build steps —
  [docs/release.md](docs/release.md)
- `main` protected by "require a pull request" (no approval, no bypass)
  instead of "restrict updates" with an admin bypass: merges need no
  "bypass rules" tick box, so the GitHub mobile app merges again; direct
  pushes stay refused to everyone — [docs/self-hosted-runner.md](docs/self-hosted-runner.md)
- `requeue` for a `cli-release` that a workflow started: when its macOS
  build is cancelled for want of a runner, `cli-release` starts `requeue`
  with its run id at once (`workflow_dispatch`), instead of waiting hours
  for the scheduled sweep — [docs/release.md](docs/release.md#jobs-that-get-no-runner-requeue)
- Device tests on the Pixel Tablet and Pixel Fold emulators (AVD profiles
  `pixel_tablet`, `pixel_fold`, API 35), with a test of the whole app at
  the device's own size (the rail or the bottom bar, a tool, no overflow);
  not yet holding back a release — [docs/testing.md](docs/testing.md#device-tests)
- An iPad simulator for the device tests where the iOS jobs run on the
  owner's Mac (`main`, `v*` tags; pull requests keep the iPhone only), not
  yet holding back a release; every simulator shut down after the tests, so
  none stays booted on the Mac — [docs/testing.md](docs/testing.md#device-tests)
- iOS device tests on the owner's Mac on iOS 27.3, an iPhone 18 Pro and an
  iPad mini (A20 Pro), 36 of 36 each (2026-12-21); the simulators need the
  runner user's session on screen, which the jobs check first; Flutter from
  the runner's tool cache — [docs/self-hosted-runner.md](docs/self-hosted-runner.md)
- CI against Maven's 429: a build that fails on a download is built again
  after 60 and 120 s (device tests and the APK), and caches are saved from
  `main` only so pull requests no longer push its Gradle cache out —
  [docs/testing.md](docs/testing.md#device-tests)
- The iPad's device tests on the Mac hold back a release like the iPhone's
  (no more `continue-on-error`), after six green runs of `main` in a row —
  [docs/testing.md](docs/testing.md#device-tests)
- The Mac's runner guard checks that `main` contains a job's commit with
  git (main's commits only) instead of GitHub's compare API, whose 60
  requests an hour without a token ran out on 2026-12-23 and refused two
  jobs — [docs/self-hosted-runner.md](docs/self-hosted-runner.md)
