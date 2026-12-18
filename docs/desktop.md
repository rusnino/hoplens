# HopLens on the desktop — plan

Decisions so far (December 2026) for HopLens on macOS, Windows and Linux.
What is built: the command-line tool ([cli.md](cli.md)). The rest is in the
backlog of [ROADMAP.md](../ROADMAP.md).

## What gets built

The Rust core is already cross-platform, so the desktop needs new
front ends and a Windows probe backend, not a new app. One repository
(`rusnino/hoplens`), one Rust workspace, one version:

```
core/      Rust core (as today) — stays usable inside a phone's sandbox
cli/       hoplens: CLI and `hoplens mcp` (docs/mcp.md); later a TUI and `hoplens agent`
app/       Flutter: iOS, Android — and macOS, Windows (HopLens desktop)
console/   the monitoring console (after the spike below)
```

| Piece | Platforms | Stack |
|---|---|---|
| Command-line tool | macOS, Linux, Windows (since v0.58; traceroute, path MTU and the LAN sweep on `IcmpSendEcho2` since v0.59) | Rust (clap; ratatui for a TUI) |
| HopLens desktop: the app on a large screen | macOS, Windows | Flutter, the same screens (macos_ui / fluent_ui, tray, launch at login) |
| Monitoring console: tray / menu bar, background monitoring of several targets, history, alerts | macOS, Windows | Tauri 2 or egui — decided by the spike |

Linux gets the command-line tool only.

## Spike before the GUIs

- The same console screen (timeline of several targets, tray) in Tauri 2
  and in egui; compare binary size, RAM / CPU with 10 targets every second,
  start-up, the tray and menu bar, and how easily an agent extends the code.
  The winner becomes the console; the other prototype is dropped.
- Flutter desktop: the traceroute and monitor screens on macOS and Windows.
- Windows: no unprivileged ICMP datagram sockets. Without admin,
  `IcmpSendEcho2` (ping, ICMP traceroute); with admin (UAC), raw sockets for
  UDP / Paris; check whether `TCP_FAIL_CONNECT_ON_ICMP_ERROR` /
  `TCP_ICMP_ERROR_INFO` with a TTL gives a TCP traceroute without admin.

## Distribution

| | Now | Later |
|---|---|---|
| CLI | GitHub Releases archives, `brew install rusnino/tap/hoplens`, `.deb`, `scoop install hoplens` ([release.md](release.md)) | winget, AUR |
| HopLens desktop, console — macOS | Developer ID + notarization → casks in `rusnino/homebrew-tap` (Homebrew disables casks that fail Gatekeeper) | Mac App Store |
| HopLens desktop, console — Windows | MSIX → Microsoft Store (free for individual developers; the Store signs) | winget |

Signing Windows `.exe` outside the Store: Azure Artifact Signing takes
individual developers only from the USA and Canada; SignPath Foundation
signs open-source projects for free, with a manual approval per release and
no "hacking tools" (the port scan may need explaining).

## HelpDesk features (chosen for the backlog)

- **"Why doesn't it work"**: one button checks link → IP address (DHCP or
  169.254.x.x) → gateway → DNS (system vs 1.1.1.1) → HTTPS → captive portal
  → proxy and VPN, and says at which step it breaks; a ticket report (the
  configuration and the results in one file, addresses hidden on request, a
  comparison with a snapshot from when it worked). **In the CLI since
  v0.56** as `hoplens doctor` (checks in `core/doctor`, ready for the app),
  with the TLS check since v0.61 and the snapshot comparison
  (`--save` / `--compare`) since v0.65 — [doctor.md](doctor.md).
- **Corporate service profiles**: a JSON profile from IT (MDM / GPO) checks
  AD, mail, file server and VPN in one go — DNS, ports (88, 389/636, 445,
  3389, 443, 993/587) and TLS; clock skew against NTP (Kerberos breaks past
  5 minutes); which proxy or PAC file applies to an address; TLS
  interception (who issued the certificate). **In the CLI since v0.63** as
  `hoplens check` (names, ports, TLS and STARTTLS, the clock against the
  domain controller), without proxy / PAC yet — [profiles.md](profiles.md).
- **Which process holds a connection or port** (`hoplens sockets` since
  v0.66: listening ports and connections with their process, filtered by
  address, port or program; MCP `local_sockets` — [cli.md](cli.md#sockets)),
  and a **hosts file check** (`hoplens hosts` since v0.56, [cli.md](cli.md)).
