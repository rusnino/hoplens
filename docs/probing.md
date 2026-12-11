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

1. **Done:** Echo Request/Reply, TTL control, Time Exceeded parsing (Darwin layout).
2. **Next:** Linux/Android error-queue reader for Time Exceeded → traceroute on Android.
3. Verify traceroute on a physical iPhone (Darwin socket path).
4. IPv6 (`ICMPV6` datagram sockets).
5. UDP probes for Paris traceroute (fixed flow ID) where the platform allows.

## Known limits

- TCP SYN traceroute needs raw sockets — not planned on mobile.
- iOS suspends apps in the background, so continuous monitoring runs only in
  the foreground there. Android can use a foreground service.
