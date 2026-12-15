# Bandwidth tests (xfr, iperf3)

The Bandwidth screen measures throughput against two kinds of server:

- **xfr** — a server you run yourself. HopLens uses
  [xfr](https://github.com/lance0/xfr) (MIT OR Apache-2.0) as a library
  (`core/bandwidth`, pinned to xfr 0.15.1).
- **iperf3** — your own `iperf3 -s`, or one of the free public servers
  bundled with the app. xfr speaks its own protocol and cannot test against
  iperf3 servers, so HopLens has its own iperf3 client
  (`core/bandwidth/src/iperf3.rs`).

HopLens never contacts a server of its own.

## xfr

Any xfr ≥ 0.9.11 with protocol 1.x works. With the
[docker-xfr](https://github.com/rusnino/docker-xfr) image:

```sh
docker run --rm -p 5201:5201/tcp -p 5201:5201/udp ghcr.io/rusnino/xfr serve
# with a pre-shared key
docker run --rm -p 5201:5201/tcp -p 5201:5201/udp ghcr.io/rusnino/xfr serve --psk mysecret
```

UDP and QUIC use the UDP socket on the same port, so open both TCP and UDP.

## iperf3

Any iperf3 3.x server: `iperf3 -s` (port 5201). Download is iperf3's
reverse mode (`-R`); Both is `--bidir`, which needs iperf3 ≥ 3.7 on the
server.

The client is written from the protocol, not from iperf3's source (iperf3
is BSD-licensed and is used only as the test peer):

- **Control connection**: a 37-byte cookie, one-byte states, the test
  parameters and results as JSON with a 4-byte length.
- **TCP**: one connection per stream, 128 KiB writes.
- **UDP**: datagrams with iperf3's header (send time and a 32-bit sequence
  number) and 1200-byte payloads, which fit common VPN and IPv6 paths
  without fragmenting. The rate you set is the total, split across the
  streams. Loss comes from sequence gaps and what the sender counted;
  jitter is computed as in RFC 3550.
- **Busy servers**: an iperf3 server tests one client at a time and turns
  others away. HopLens then tries the next port of the server's range —
  public servers usually listen on 5 to 10 ports — up to 12 ports. A port
  that does not answer at all ends the search (the host is down or
  filtered).
- **Stop** ends the test early and keeps the partial result, as with xfr.
- **NAT64**: on IPv6-only networks an IPv4 server is reached through the
  network's NAT64 prefix, like the other tools.

### Public servers

The **Public servers** list comes from the
[Public iPerf3 Serverlist](https://github.com/R0GGER/public-iperf3-servers)
(<https://iperf3serverlist.net>, MIT License, Copyright (c) 2022 R0GGER).
Its maintainer checks every server every 15 minutes and drops servers that
fall below 90% uptime over 30 days; the checks run from one place
(Amsterdam), so a listed server can still be unreachable or slow from your
network.

- The app ships a snapshot, `app/assets/iperf3/servers.json`, and never
  downloads the list itself. `python3 app/tool/iperf3_servers.py` refreshes
  it from the list's hourly JSON export (it refuses an export with fewer
  than 20 usable servers and prints what changed). The weekly dependency
  task runs it, so a changed list ships with the next patch release
  (`docs/dependencies.md`).
- The picker groups servers by continent and searches city, country,
  provider and host. **Find the nearest** pings every listed server once
  (12 at a time, ICMP, so the iperf3 service itself is not touched) and
  shows the five with the shortest round trip; servers that drop pings
  are left out of that ranking but stay in the list. Each entry shows its ports, link speed and what it
  supports; options a server does not offer (UDP, download) are hidden
  after picking it.
- The servers belong to their providers, who run them for free. A test
  moves hundreds of megabytes, which the app points out before you start;
  on mobile data it counts against your plan.
- Attribution is in the app's Open-source licenses screen (section Data).

## What the app offers

| Option | Values |
|---|---|
| Server | `host`, `host:port`, `[ipv6]:port` (default port 5201); for iperf3 also the public list |
| Protocol | TCP, UDP (fixed rate, default 100 Mbit/s), QUIC (TLS 1.3, xfr only) |
| Direction | Download (server → phone), Upload, Both |
| Streams | 1, 4, 8 |
| Duration | 5, 10, 30 s — Stop ends early and keeps the partial result |
| PSK | optional, for xfr servers started with `--psk` |

Live: throughput per interval. Result: average (per direction for Both),
bytes, duration, and TCP RTT / retransmits (measured on the phone on
Android, below) or UDP loss / jitter.

## Servers nearby (xfr)

`xfr serve` announces itself over DNS-SD as `_xfr._tcp` unless started with
`--no-mdns`. **Servers nearby** (under the xfr server field, since v0.40)
looks for them for 4 seconds and lists each with its name and address; a
tap fills the field. Raw multicast is out of reach for apps (iOS grants it
only with an entitlement), so the system browses:

- **iOS**: `NWBrowser` for `_xfr._tcp`, which `NSBonjourServices` in
  Info.plist declares (iOS refuses undeclared types); the Local Network
  question comes first, with HopLens' explanation. NWBrowser gives a
  service, not an address: a TCP connection over IPv4 to it (closed as soon
  as it is ready) gives the address. Local Network turned off is named as
  such.
- **Android**: `NsdManager` (`discoverServices`, then `resolveService` one
  at a time, which works from API 24); the system service does the
  multicast, so no `MulticastLock`. An IPv4 address is preferred.

Code: `app/lib/bandwidth/nearby_servers.dart`, `NetEngine.nearbyServers`,
the `browse` method of the `hoplens/net` channel (`NearbyBrowser` in
`MainActivity`'s package and in `AppDelegate.swift`).

## Saved servers

☆ in the toolbar saves the server in the field: its kind (xfr or iperf3)
and address as typed, port included ("nas.lan", "192.168.1.10:5201"). The
saved ones are listed under the field, newest first, at most 20; a tap
fills the field and picks the kind, ★ (in the list or in the toolbar) or a
swipe removes one (`app/lib/bandwidth/saved_servers.dart`, app setting
`bandwidthServers`). They stay on the phone, out of Android backup.

The **pre-shared key is not saved**: keeping a secret belongs in the iOS
Keychain / Android Keystore, which uses the platform's encryption and has
to be weighed against the export-compliance declarations
(docs/store/encryption.md) — backlog.

## TCP RTT and retransmits (iperf3)

On Android (and Linux) the iperf3 client reads the phone's own `TCP_INFO`
of every data connection once a second (`core/bandwidth/src/tcpinfo.rs`,
since v0.38): the stack's smoothed RTT (`tcpi_rtt`) and the segments it
retransmitted (`tcpi_total_retrans`).

- **RTT**: the mean over the connections, sampled each second; the result
  is the mean of the samples — the RTT under load, which is what queues
  (bufferbloat) show in. Without `TCP_INFO` (iOS) it is the time to open
  the control connection.
- **Retransmits** count where data was sent: the phone's own for Upload,
  the server's for Download (if it reports them), both added for Both.
  They also go to the server in iperf3's results exchange
  (`sender_has_retransmits: 1`), so its own output shows them.
- The connections are read through a duplicate of their socket, so one a
  task has dropped is never confused with a newer socket.

## How it runs

`BandwidthTest::run` starts a small Tokio runtime on the calling (worker)
thread and returns the result; `cancel` stops it from another thread. With
xfr it forwards xfr's progress channel and uses xfr's own cancel path; with
iperf3 it runs the client above and sends iperf3's end-of-test message on
cancel. The bridge exposes this to Dart as a stream of events ending with
the result.

## Tests

`cargo test -p hoplens-bandwidth`:

- starts a real xfr server in-process on loopback (IPv4 only, since some
  CI/sandbox kernels have no IPv6) and runs TCP download/upload/both, UDP at
  50 Mbit/s, QUIC, PSK accept/reject, an unreachable server and
  cancellation;
- with `HOPLENS_IPERF3=1`, runs the iperf3 client against a local
  `iperf3 -s`: TCP in all three directions, parallel streams, the busy-port
  fallback, stopping early and UDP in all three directions. CI installs
  iperf3 on Linux and macOS for this;
- always checks the explanations for a busy server and for a port that is
  not an iperf3 server, against fake servers.

The device tests (`app/integration_test`) run the iperf3 client on Android
emulators and the iOS simulator against busy fake servers. No internet
needed for any of these.

## Known issues

- **rcgen 0.14.12 breaks xfr's QUIC**: the self-signed certificate it
  generates fails the handshake (`NoSignatureSchemesInCommon`). Only the
  server side generates certificates; `core/bandwidth` pins `rcgen = 0.14.10`
  (what xfr itself locks) so the in-process test server works. Worth
  reporting upstream.
- **Servers nearby** finds xfr servers by DNS-SD only on this network
  segment: a router that drops multicast, or a server on another network,
  needs the address typed in. Not yet tried on a real phone (the device
  tests only check the call returns).
- **iperf3, TCP on iOS**: RTT is the time to open the connection, and
  retransmits are shown only for Download and Both, as the server reports
  them (Linux servers do): iOS has no public `TCP_INFO`. Android reads it,
  below.
- **Public servers**: the list is as fresh as the app; a server that went
  away since then fails with "did not answer". The nearest by ping is not
  always the fastest for throughput.
- Results are not saved yet.
