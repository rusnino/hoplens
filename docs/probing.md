# Probing without root

Desktop tools (`ttl`, `mtr`, `traceroute`) use raw sockets, which require root
or `CAP_NET_RAW`. Mobile apps never get those, so HopLens probes with ICMP
**datagram** sockets (`socket(AF_INET, SOCK_DGRAM, IPPROTO_ICMP)`).

## Platform behaviour

| | iOS / macOS (Darwin) | Android / Linux |
|---|---|---|
| Allowed for apps | Yes | Yes if GID is in `net.ipv4.ping_group_range` (Android: yes) |
| Received packet | Includes IPv4 header | Bare ICMP, no IP header |
| ICMP identifier | Sent as written | Rewritten by the kernel |
| Echo Reply | `recvfrom` | `recvfrom` |
| Time Exceeded (traceroute) | Delivered to the socket | Only via error queue: `IP_RECVERR` + `recvmsg(MSG_ERRQUEUE)` |

`hoplens-probe::parse_reply` handles both packet layouts and matches replies by
sequence number only, because Linux rewrites the identifier.

## Milestones

1. **Done:** Echo Request/Reply, TTL control, Time Exceeded / Unreachable parsing (Darwin layout).
2. **Done:** Linux/Android error-queue reader (`IP_RECVERR` + `MSG_ERRQUEUE`) and
   `traceroute_v4`. Tested in CI against real Linux routers built from network
   namespaces (`core/probe/tests/netns-topology.sh`).
3. **Done:** `probe_hop` — probes of one TTL run in parallel (a silent hop
   costs one timeout, not N); the app drives the TTL loop so it can show hops
   live and stop between them.
4. **Next:** verify ping/traceroute on a physical iPhone and Android phone.
5. IPv6 (`ICMPV6` datagram sockets).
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
