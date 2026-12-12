# Probing without root

Desktop tools (`ttl`, `mtr`, `traceroute`) use raw sockets, which require root
or `CAP_NET_RAW`. Mobile apps never get those, so HopLens probes with ICMP
**datagram** sockets (`socket(AF_INET, SOCK_DGRAM, IPPROTO_ICMP)`, and
`socket(AF_INET6, SOCK_DGRAM, IPPROTO_ICMPV6)` for IPv6).

## Platform behaviour

| | iOS / macOS (Darwin) | Android / Linux |
|---|---|---|
| Allowed for apps | Yes | Yes if GID is in `net.ipv4.ping_group_range` (Android: yes) |
| Received packet | Includes IPv4 header | Bare ICMP, no IP header |
| ICMP identifier | Sent as written | Rewritten by the kernel |
| Echo Reply | `recvfrom` | `recvfrom` |
| Time Exceeded (traceroute) | Delivered to the socket | Only via error queue: `IP_RECVERR` + `recvmsg(MSG_ERRQUEUE)` |
| IPv6 | ICMPv6 without IPv6 header; kernel fills the checksum | Same; errors via `IPV6_RECVERR`, offender in a `sockaddr_in6`; allowed by the same `ping_group_range` |

`hoplens-probe::parse_reply` (IPv4) and `parse_reply_v6` handle both packet
layouts and match replies by sequence number only, because Linux rewrites the
identifier.

## Choosing the address (IPv4, IPv6, NAT64)

`hoplens_probe::resolve` turns what the user typed into the address to probe:

- **Names** go through the system resolver (`getaddrinfo`). Its order follows
  RFC 6724 for the networks the device actually has, so a dual-stack phone
  may trace over IPv6; on iOS and DNS64 networks it also synthesizes IPv6
  addresses for IPv4-only hosts. The first address with a route wins (a UDP
  `connect` tells, without sending anything).
- **IPv4 literals** on a network without IPv4 are translated through the
  network's NAT64 prefix, discovered from `ipv4only.arpa` (RFC 7050). This is
  the case App Review tests: an IPv6-only network with NAT64/DNS64. Only /96
  prefixes (e.g. `64:ff9b::/96`) are supported.
- Socket errors become plain language in the bridge: "This network has no
  IPv4 route. Try a host name or an IPv6 address."

The first-hop probe (Overview, Network info) goes to 1.1.1.1 and falls back
to 2606:4700:4700::1111 when there is no IPv4. Lookups add Cloudflare's and
Google's IPv6 resolvers after the IPv4 ones.

## Milestones

1. **Done:** Echo Request/Reply, TTL control, Time Exceeded / Unreachable parsing (Darwin layout).
2. **Done:** Linux/Android error-queue reader (`IP_RECVERR` + `MSG_ERRQUEUE`) and
   `traceroute_v4`. Tested in CI against real Linux routers built from network
   namespaces (`core/probe/tests/netns-topology.sh`).
3. **Done:** `probe_hop` — probes of one TTL run in parallel (a silent hop
   costs one timeout, not N); the app drives the TTL loop so it can show hops
   live and stop between them.
4. **Next:** verify ping/traceroute on a physical iPhone and Android phone.
5. **Done (v0.5):** IPv6 — ICMPv6 datagram sockets, `IPV6_RECVERR` on Linux,
   NAT64 for IPv4 literals; tested in CI on an IPv6 copy of the netns path
   (`fd99:1::/64` … `fd99:3::/64`). Darwin delivery of ICMPv6 Time Exceeded to
   datagram sockets is still to be confirmed on a device.
6. UDP probes for Paris traceroute (fixed flow ID) where the platform allows.

## Testing traceroute locally (Linux, root)

```bash
cd core
sudo ./probe/tests/netns-topology.sh up     # client → r1 → r2 → server
sudo ip netns exec hl-client env HOPLENS_NETNS=1 cargo test -p hoplens-probe --test netns
sudo ./probe/tests/netns-topology.sh down
```

Linux routers rate-limit ICMP errors per source (an `inet_peer` token
bucket), so a fresh peer may get its first Unreachable suppressed. Real
routers do the same — the app must treat a missing reply as "no answer", not
as "no router".

## Known limits

- TCP SYN traceroute needs raw sockets — not planned on mobile.
- iOS suspends apps in the background, so continuous monitoring runs only in
  the foreground there. Android can use a foreground service.
