# Other network-diagnostics apps

Looked at in December 2026, from store listings and project pages: a feature
a listing does not mention may still be there. HopLens as of v0.67.1. The
question was whether HopLens has a direct counterpart. Ideas taken from them are in the backlog
of [ROADMAP.md](../ROADMAP.md) under **Ideas from other apps**.

## In short

No app was found that brings together what HopLens does: open source, one
app for iOS and Android, a per-hop monitor as in mtr, a trace of every
path through load balancers (ECMP), path MTU discovery that locates a black
hole, bandwidth tests with iperf3 and xfr, two runs compared, a TLS check
that names what intercepts the connection, and a command-line tool with an
AI-agent (MCP) server. Toolboxes of ping,
traceroute, port scan, DNS and WHOIS are many, and new iOS-only ones keep
coming.

## Mobile apps

| App | Platforms | Price | Close to HopLens | Not in its listing |
|---|---|---|---|---|
| HE.NET Network Tools (Hurricane Electric) | iOS, Android | free, no ads, collects no data | progressive traceroute with per-hop statistics, iperf 2 and 3, TLS, ARP / NDP, Bonjour, WHOIS | path MTU, ECMP paths, history |
| IT Tools – Network Analyzer (Kevin Koltzau) | iOS | $5.99; last update March 2024 | continuous traceroute as in MTR, AS per hop, hops on a map, LAN scan | path MTU, iperf |
| PingPlotter (Pingman Tools) | iOS | free, upgrade for longer timelines, hop history and alerts | latency and loss of every hop over time | reviews: the layout does not fit the iPhone, it runs only on screen |
| PingTools (StreamSoft) | Android | free; Pro $2.99 | Watcher (continuous checks), ICMP / TCP / HTTP ping, UDP / ICMP traceroute, iperf3 client and server, LAN, Wi-Fi scanner | path MTU, ECMP paths |
| Network Analyzer (Techet) | iOS | free; Pro $3.99 | LAN scan with NetBIOS, mDNS and LLMNR names, ping, traceroute over ICMP or UDP, port scan, DNS, WHOIS, speed test | monitor, path MTU, iperf |
| PingKit (Paul Snyman) | iPhone, iPad, Apple Watch | 19 tools free; a subscription (Guardian) for monitoring | MTR, a traceroute on a map, LAN, SSL, HTTP | Android, path MTU, iperf |
| Newer iOS toolkits: NetProbe, NetSleuth, NetDiag, NetMonitor Mobile, CyberTools… | iOS | free to about $5 | the usual tools; CyberTools has iPerf, a map of a trace and a Live Activity; NetMonitor plots a trace on a world map | Android, the path analysis |

## Open source

- **NetLens** (Ventoux Advisory, `github.com/bearyjd/netlens-android`) —
  Android 10 and up, AGPL-3.0, on F-Droid (1.7.0 on 10 December 2026, so
  under active work). Ping, traceroute, DNS, a LAN scan that keeps an
  inventory of devices, mDNS, port scan, Wi-Fi analyzer and audit, a VPN and
  DNS-leak test, TLS inspector, HTTP tester, speed test, an endpoint monitor
  over time, a log of network changes, history and a home-screen widget. An
  optional Pro unlocks watching the home network in the background and
  sharing; a build from source has everything. Not in its listing: a
  per-hop monitor, path MTU, iperf3, ECMP paths. Its licence rules out
  taking code from it ([CLAUDE.md](../CLAUDE.md)).
- **Vernet** (osociety, Flutter) — LAN scan, ping, ports, DNS, speed test;
  Android, macOS, Linux and Windows, iOS not yet.
- **NextTraceroute** — Android, a traceroute without root through the
  NextTrace API.

## Command line

- **trippy** — the mtr-style terminal UI, several targets at once,
  classic, Paris and Dublin ECMP strategies; Paris and Dublin need a raw
  socket, so privileges. macOS, Linux, Windows.
- **ttl** — an mtr-style terminal UI with ECMP flows, path MTU discovery
  and NAT detection; same licence as HopLens, and code taken from it keeps
  its notice. Its README runs it with `sudo`.
- **mtr** — the classic.

`hoplens` differs: no root or administrator rights on any system, and the
doctor (compared with a run from when it worked), the TLS check (URLs of
mail, LDAP and database servers, STARTTLS, OCSP), which process holds a
port (`hoplens sockets`) and the MCP server ([cli.md](cli.md)).

## Where HopLens differs

- One open-source app on iOS and Android, following each platform's
  guidelines, on phones and tablets.
- The path, not only the hops: a monitor of every hop, every ECMP path
  without privileges, path MTU with where the black hole is, two runs
  compared.
- Bandwidth against public iperf3 servers or your own iperf3 or xfr server.
- A TLS check that tells an antivirus or a company proxy from the server's
  own certificate, with revocation and Certificate Transparency; a port
  scan asks its open web and TLS ports what they are ([tls.md](tls.md)).
- No account, no ads, no data collected, no subscription.
- The same core in a terminal on three systems, and as tools for AI agents.

## Ideas

What other apps have and HopLens does not yet, each in the backlog:

- **Widgets and a Live Activity**: this network, the last check, a monitor
  running (NetLens, CyberTools).
- **A map of a trace** (IT Tools, CyberTools, NetMonitor, PingKit). Router
  locations from a GeoIP database are often wrong: show them as a hint.
  Done in v0.82, by country and offline ([trace-map.md](trace-map.md)).
- **Hosts and web pages watched over time**, with a notification when one
  goes down (PingTools' Watcher, NetLens' endpoint monitor, PingKit's
  Guardian). Needs running in the background: the foreground-service
  decision on Android and iOS's limits.
- **A Wi-Fi analyzer on Android**: nearby networks, channels, signal
  (NetLens, PingTools). Android asks for location to list networks; iOS
  has no such API.
- **New devices on the home network** announced (NetLens Pro). Background,
  as above.
- **Ping from elsewhere in the world** (PingTools' GeoPing, Network
  Utilities' World Ping) through an open network of probes; a third-party
  service, so the privacy policy changes.
- **A DNS-leak and VPN check** (NetLens): needs a server that sees the
  queries.
- **Apple Watch**: a running monitor at a glance (PingKit). Flutter does
  not run on watchOS: a native target.

The TLS check that HE.NET, NetLens and PingKit have is in the app since
v0.67 ([tls.md](tls.md#in-the-app)), and the subnet calculator and
Wake-on-LAN (HE.NET, NetProbe, PingTools) since v0.68 — Wake-on-LAN on
Android only until the app has Apple's multicast entitlement
([scanning.md](scanning.md#wake-on-lan)).
