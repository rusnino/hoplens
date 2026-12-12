# Bandwidth tests (xfr)

The Bandwidth screen measures throughput against a server you run yourself,
using [xfr](https://github.com/lance0/xfr) (MIT OR Apache-2.0) as a library
(`core/bandwidth`, pinned to xfr 0.15.1). HopLens never contacts a server of
its own.

## Running a server

Any xfr ≥ 0.9.11 with protocol 1.x works. With the
[docker-xfr](https://github.com/rusnino/docker-xfr) image:

```sh
docker run --rm -p 5201:5201/tcp -p 5201:5201/udp ghcr.io/rusnino/xfr serve
# with a pre-shared key
docker run --rm -p 5201:5201/tcp -p 5201:5201/udp ghcr.io/rusnino/xfr serve --psk mysecret
```

UDP and QUIC use the UDP socket on the same port, so open both TCP and UDP.

## What the app offers

| Option | Values |
|---|---|
| Server | `host`, `host:port`, `[ipv6]:port` (default port 5201) |
| Protocol | TCP, UDP (fixed rate, default 100 Mbit/s), QUIC (TLS 1.3) |
| Direction | Download (server → phone), Upload, Both |
| Streams | 1, 4, 8 |
| Duration | 5, 10, 30 s — Stop ends early and keeps the partial result |
| PSK | optional, for servers started with `--psk` |

Live: throughput per interval. Result: average (per direction for Both),
bytes, duration, and TCP RTT / retransmits or UDP loss / jitter.

## How it runs

`BandwidthTest::run` starts a small Tokio runtime on the calling (worker)
thread, forwards xfr's progress channel to a callback, and returns xfr's
result; `cancel` uses xfr's own cancel path from another thread. The bridge
exposes this to Dart as a stream of events ending with the result.

## Tests

`cargo test -p hoplens-bandwidth` starts a real xfr server in-process on
loopback (IPv4 only, since some CI/sandbox kernels have no IPv6) and runs TCP
download/upload/both, UDP at 50 Mbit/s, QUIC, PSK accept/reject, an
unreachable server and cancellation. No internet needed.

## Known issues

- **rcgen 0.14.12 breaks xfr's QUIC**: the self-signed certificate it
  generates fails the handshake (`NoSignatureSchemesInCommon`). Only the
  server side generates certificates; `core/bandwidth` pins `rcgen = 0.14.10`
  (what xfr itself locks) so the in-process test server works. Worth
  reporting upstream.
- **Server discovery (mDNS `_xfr._tcp`) is not included.** On iOS, raw
  multicast needs an entitlement Apple grants on request — Bonjour must go
  through `NWBrowser` with `NSBonjourServices`. On Android, apps need a
  `WifiManager.MulticastLock`. Both need platform code, so servers are
  entered by hand for now.
- Results are not saved yet.
