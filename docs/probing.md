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

Because Darwin sends the identifier as written, it is never 0: ping, the LAN
sweep and path MTU use one random non-zero identifier per process
(`echo_id`), flows their flow id. Some NATs drop Echo Requests with
identifier 0. Found with the CLI on a Mac behind an internet provider's IPv4 NAT: until
v0.54.1 every ping timed out there while `/sbin/ping` and the same packet
with another identifier got replies (IPv6 and the local network, without
NAT, were fine). Linux never puts 0 on the wire (the kernel picks the
identifier), so the CI tests could not show it.

## Windows

Windows (the CLI; HopLens desktop later) has no ICMP datagram sockets, and
raw sockets need an administrator. Without one, the IP Helper API sends
Echo Requests for the program: `IcmpSendEcho2` (IPv4) and `Icmp6SendEcho2`
(IPv6) in `core/probe/src/windows.rs`, with the TTL / hop limit and the
Don't Fragment flag in `IP_OPTION_INFORMATION`. The call returns the
answer's status, its source and the round trip, not the packet:

| Status | `Outcome` |
|---|---|
| `IP_SUCCESS` | Echo Reply |
| `IP_TTL_EXPIRED_TRANSIT`, `IP_TTL_EXPIRED_REASSEM`, `IP_HOP_LIMIT_EXCEEDED` | Time Exceeded |
| `IP_DEST_NET_UNREACHABLE` … `IP_DEST_PORT_UNREACHABLE`, `IP_PACKET_TOO_BIG`, `IP_DEST_PROHIBITED` | Unreachable with the ICMP (v4) or ICMPv6 code |
| `IP_REQ_TIMED_OUT` (also as the call's error) | Timeout |

When no reply comes back the status is the call's error (`GetLastError`),
read before the ICMP handle closes: closing it can reset the error to 0,
which is `IP_SUCCESS`, and v0.58.0 then took a timeout for a reply from the
target. A call without any reply is never an answer now: a timeout, or the
system's own refusal (no route, a size it will not send) as an error.

Each call blocks a thread until its answer or the timeout, so everything
that sends many probes at once makes one call per probe on its own thread:

- **Traceroute** (since v0.59): a round of the path monitor (and so
  `hoplens trace`) probes every TTL in parallel, one call each; so do
  `probe_hop_flows` and the all-paths trace. Windows picks the identifier
  and the sequence number itself, so no flow can be fixed: Paris traceroute
  keeps the checksum constant through them, which `IcmpSendEcho2` does not
  let us choose. A Windows trace is a classic ICMP traceroute
  (`paris_flows()` is false; `hoplens trace` says "ICMP" instead of the
  flow, the JSON's `flow` is `null`), and per-flow load balancers may send
  its probes different ways. UDP traces stay Linux / Android only.
- **Path MTU** (since v0.59): Echo Requests of a given size with Don't
  Fragment in `IP_OPTION_INFORMATION`. The API returns no next-hop MTU, but
  Windows keeps one: its path cache (`GetIpPathTable`, `PathMtu` per
  destination) starts at the link's MTU and drops to what a router reports.
  Measured on a Windows runner: a Don't Fragment size above the cached value
  fails at once with `IP_PACKET_TOO_BIG` and nothing is sent (an adapter
  set to 1400 refused 1401 in 0.4 ms). So a size above the cache is not
  sent: "known" when the cache is below the link's MTU (a router reported
  it), "larger than this computer's own link" otherwise, and a probe that
  meets "too big" reads the cache for the MTU the router reported. The
  same rule covers IPv6, which the API would fragment at the source (it has
  no Don't Fragment there), as on Darwin. Jumbo frames: the link MTU comes
  from `GetBestInterfaceEx` and `GetIpInterfaceEntry`.
- **LAN sweep** (since v0.59): one call per address, 64 at a time, started
  2 ms apart like the socket sweep.

Loopback ignores its MTU on Windows (`netsh … mtu=1400` on the loopback
pseudo-interface changed nothing), so the CI tests cover trace rounds, path
MTU and the sweep over loopback, and the local refusal toward a
documentation address on the runner's own link.

The TCP connect scan on Windows turns off SYN retransmissions per socket
(`SIO_TCP_INITIAL_RTO`, Windows 10 1709+): otherwise Windows answers a
reset by sending its SYN again, twice, and a closed port takes about two
seconds to refuse — longer than the scan waits, so it would show as
filtered.

## Choosing the address (IPv4, IPv6, NAT64)

`hoplens_probe::resolve_with(host, family)` turns what the user typed into
the address to probe. The target screen has an **IP version** action for a
host name (an address has its own version): Automatic, IPv4 or IPv6. The
choice applies to every tool on that screen, restarts them, and is kept for
the host while it is a recent target or a favourite (app settings, see
[privacy.md](privacy.md)).

Since v0.46 the Tools tab's Ping, Traceroute, Path monitor, Path MTU and
Port scan, and Bandwidth, have the same action for the host or server typed
there (`app/lib/target/ip_version.dart`), for that screen only: the field
says "Over IPv6 only" under it, and the action waits while a measurement
runs. On a target's screen the tools take the target's choice instead.
Bandwidth then connects to the address of that version (NAT64 for an IPv4
server over IPv6), for xfr as for iperf3, and a server without one is an
error before the test starts.

- **Automatic** (`resolve`): names go through the system resolver
  (`getaddrinfo`). Its order follows RFC 6724 for the networks the device
  actually has, so a dual-stack phone may trace over IPv6; on iOS and DNS64
  networks it also synthesizes IPv6 addresses for IPv4-only hosts. The first
  address with a route wins (a UDP `connect` tells, without sending
  anything). When none has a route, an IPv4 address is translated through
  the network's NAT64 prefix (below), for a resolver that does not
  synthesize; without NAT64 the first address goes on and the probe explains
  the failure.
- **IPv4**: the first IPv4 address with a route. A name without one, or a
  network without IPv4, is an error that says so and points to the IP
  version action.
- **IPv6**: the first IPv6 address with a route; for a name with IPv4
  addresses only (or an IPv4 literal), the first IPv4 address through the
  network's NAT64 prefix. Errors as for IPv4.
- **NAT64 prefix**: discovered from `ipv4only.arpa` (RFC 7050) — the case
  App Review tests: an IPv6-only network with NAT64/DNS64. All the prefix
  lengths of RFC 6052 §2.2 are understood (/32, /40, /48, /56, /64, /96;
  bits 64–71 skipped below /96). The synthesized address must embed
  192.0.0.170 or .171 with a zero u-octet and suffix, as RFC 6052 asks;
  that leaves one layout that can match. A NAT64 that puts other bits in
  the suffix is not recognized (none known).
- Socket errors become plain language in the bridge: "This network has no
  IPv4 route. Try a host name or an IPv6 address." With an IP version
  chosen, resolve errors end with "Choose another IP version for this
  target."

The first-hop probe (Overview, Network info) goes to 1.1.1.1 and falls back
to 2606:4700:4700::1111 when there is no IPv4. Lookups add Cloudflare's and
Google's IPv6 resolvers after the IPv4 ones.

## Paris traceroute and multipath (ECMP)

Routers that balance traffic over several equal-cost paths pick the path per
*flow*, by hashing header fields. For ICMP many hash the first four bytes of
the ICMP header (type, code, checksum), some the identifier too. A classic
traceroute changes the sequence number, and so the checksum, with every
probe: its probes take different paths and the hops it shows can mix routers
of different paths (false links, false loops).

HopLens fixes both fields per flow (`core/probe/src/flow.rs`):

- the **identifier** is the flow id. Linux and Android rewrite it with the
  ping socket's bound "port", so each flow's socket is bound to the flow id;
  Darwin sends it as written. Binding an id another ping socket already
  holds does **not** fail on Linux (checked on 6.18 in the netns tests):
  both sockets send it, so the flow keeps its path — but the kernel
  delivers the replies to the newest socket only, and the older one loses
  them. So the app keeps a list of the ids its open sockets hold
  (`flows_in_use`), and new flows avoid them: the path monitor's session id
  (`random_flow`) and a traceroute's flow or block of 32
  (`random_flow_block`, taken through the bridge's `random_flow_base`).
  Other apps' sockets are out of reach; with 28 232 ids a clash is rare.
  A bind the security policy refuses leaves an ephemeral id that the
  flow's probes still share. Flow ids come from the usual ephemeral range
  (32768–60999): binding outside it is checked against Android's SELinux
  policy;
- a **compensation word** after the payload marker, `!seq`, keeps the
  checksum constant while the sequence number changes (`seq + !seq` is the
  same in ones'-complement arithmetic for every `seq`). Replies are still
  matched by sequence number.

The **Path monitor** keeps one flow for a whole session (`PathFlow`): one
socket, bound once to a random flow id, probes every TTL of every round,
setting the TTL before each send. Because the socket stays open, even a
failed bind cannot change the identifier between rounds. See
docs/monitor.md.

Two modes in the Traceroute tool (both drawn on a map below the hops since
v0.82, each hop in its address's country: [trace-map.md](trace-map.md)):

- **Single path** (Paris traceroute): one random flow for the whole trace, so
  every hop is on one consistent path. Several routers at one hop now mean
  per-packet balancing or a route change, not per-flow ECMP.
- **All paths**: one probe per flow at each TTL, with the same flows at every
  TTL, until the Multipath Detection Algorithm's stopping rule is met for the
  routers seen so far: 6 probes while one router answers, 11 for two, 16 for
  three, … (95 % confidence of having found every next hop; Veitch et al.,
  2009), at most 32. Each router is shown with the share of flows that went
  through it. A flow seen at two consecutive hops links their routers: the
  **Paths** graph above the hop list draws them (since v0.28), each hop's
  routers side by side, lines between routers that flows went through one
  after the other, thicker for more flows — a load-balanced hop shows as a
  "diamond" (`app/lib/trace/path_graph.dart`). MDA probes 6 flows at a
  single-router hop and more only at wider ones, so a flow not probed at a
  hop with one node (one router, or "*") is drawn through that node: it is
  the only way. A flow lost at a hop with several routers links across it.
  The graph appears only when some hop has more than one router; screen
  readers hear where the path splits and meets again. Tapping a router
  opens its hop actions, as in the list (since v0.29): each router's cell,
  its share of the hop's row, is the touch target (`GraphLayout`); screen
  readers use the list, which has the same actions. The shared image draws
  the graph above the router table (since v0.31, as tall as the path needs);
  the text keeps the table; History rebuilds the graph from the stored JSON
  (`storedPathGraph`), so a saved result and its image show it too.

**UDP traces** (Android, since v0.37; `core/probe/src/udp.rs`): the
Traceroute tool's ICMP / UDP choice sends the same flows as UDP datagrams
from an ordinary UDP socket, which gets the ICMP errors it causes on its
error queue (`IP_RECVERR`): no raw socket. Some networks treat UDP apart
from ICMP — load balancers hash its ports, firewalls have their own rules,
and games, calls and QUIC travel over it.

- A flow is the source port (the flow id), with destination port 33434
  (traceroute's base port, closed on nearly every host): every probe of a
  flow has the same five-tuple. The payload starts with the sequence number
  and its complement, so the UDP checksum stays the same too. A port another
  socket holds leaves an ephemeral one for that hop's probes, which still
  share it. A home router's NAT keeps the same outside port for the same
  inside port while its mapping lives, so the flow holds beyond it.
- Matching: routers quote the probe after its UDP header (RFC 1812 asks for
  as much as fits), which gives the sequence number back. A router that
  quotes only the 8-byte header (old RFC 792 behaviour) answers the oldest
  probe still waiting: the probes of one hop share a TTL, so the hop is
  right either way; a late answer from the previous hop could be taken for
  this one's.
- The target answers a closed port with Port Unreachable (ICMP type 3 code
  3, ICMPv6 type 1 code 4): that counts as its reply, so verdicts and
  "reached in N hops" read as for ICMP. A datagram back from an open port
  counts too. Other unreachable codes (a firewall's "administratively
  prohibited") stay unreachable.
- iOS gives UDP sockets no Time Exceeded, so there the choice is not shown
  and traces stay ICMP (`udp_trace_supported`).

**Dublin traceroute** is not possible in an app: it reads the IP ID of the
packets quoted in ICMP errors to find NAT, which needs raw sockets.

Linux's own ECMP (`fib_multipath_hash_policy`) does not hash ICMP echo by
identifier or checksum, so the netns tests emulate a hashing router with
nftables on r1: flows with an odd checksum go to r2b, the rest to r2; UDP
flows with an odd source port. The Paris and all-paths tests run over both
protocols, and a UDP trace checks that the server's Port Unreachable ends
it (the server's ICMP rate limit is off, like the routers').

## Path MTU discovery

`hoplens_probe::path_mtu` (`core/probe/src/pmtu.rs`) finds the largest packet
that reaches the target unfragmented, without raw sockets:

- Echo Requests of a given size with **Don't Fragment** set, from the same
  ICMP datagram socket as ping. Linux / Android: `IP_MTU_DISCOVER =
  IP_PMTUDISC_PROBE` (and `IPV6_MTU_DISCOVER`), which sets DF and ignores
  the kernel's cached path MTU so larger sizes can be retried; Darwin:
  `IP_DONTFRAG`.
- Darwin over IPv6: apps may not set `IPV6_DONTFRAG` on ICMPv6 sockets
  (EPERM, seen on the iOS simulator). The system would then fragment a probe
  larger than the path MTU it has cached from an earlier "Packet Too Big" at
  the source, and the probe would seem to pass. HopLens reads that cached
  value (`IPV6_PATHMTU` on a connected UDP socket, which sends nothing) and
  does not send larger sizes; the log shows them as "not sent". IPv6 routers
  never fragment, so sizes up to the cached value are tested as usual.
- A router that cannot forward a size answers "Fragmentation Needed"
  (ICMP 3/4, IPv4) or "Packet Too Big" (ICMPv6 2) with the MTU of its next
  link. Linux puts it on the error queue (`ee_info`); Darwin delivers the
  message to the socket, the MTU is in its header. HopLens shows which router
  reported it. A size larger than the device's own link fails locally
  (`EMSGSIZE`).
- Search: the smallest size first (does the target answer pings at all?),
  then the largest (1500, or the link MTU for jumbo frames, below), a
  reported MTU as soon as one arrives, common link MTUs (9216, 9000, 4470,
  4352 for jumbo frames; 1500, 1492 PPPoE, 1480, 1472, 1460, 1440, 1420
  WireGuard, 1400, 1380, 1340, 1300, 1280, 1006, 576). When one of them
  passes, one byte more is tried next, which settles the usual case; else
  bisection to the byte. Each size gets two tries before it counts as lost;
  at most 24 probes.
- **Jumbo frames** (since v0.36): toward a target on the local network
  (private, unique-local or link-local address), when the device's own link
  toward it takes more than 1500 bytes — an Ethernet adapter set to 9000 —
  sizes up to that link MTU (at most 9216) are tried too. The link MTU is
  read without sending anything: `IP_MTU` / `IPV6_MTU` of a connected UDP
  socket on Linux and Android, the route's interface from `getifaddrs`
  (`if_data.ifi_mtu`) on iOS. A switch without jumbo frames drops larger
  frames silently, so that shows as a black hole at the jumbo sizes, with
  its own explanation ("Jumbo frames do not get through"). Sizes above 1500
  wait ten round trips of the first reply (at least 300 ms) instead of the
  full timeout: a LAN answers in milliseconds, and such a search can have a
  few silent sizes. Phones' Wi-Fi and mobile links are 1500, so on a phone
  this mostly matters with a USB Ethernet adapter or on an iPad or Mac.
- **Black hole**: when larger sizes vanish without any ICMP error (filtered
  ICMP), the limit is still found by timeouts and flagged — TCP connections
  over such a path can hang after the handshake. The TCP MSS shown is the MTU
  minus 40 bytes (IPv4) or 60 (IPv6).
- **Where the black hole is** (since v0.30, `locate_black_hole`): right after
  the search, every TTL from 1 to 30 gets two Don't Fragment probes — the
  largest size that passed and the smallest that vanished — all TTLs in
  parallel, one socket each. A router answers a probe whose TTL runs out
  at it (Time Exceeded) only if the probe got there, so the last hop that
  answers the large probe and the next hop that answers only the small one
  bracket the link that drops large packets: "Packets of 1429 bytes reach
  10.20.0.1 (hop 2) and vanish before hop 4". Silent routers in between
  widen the bracket, and the screen says so. Each hop is listed with its
  router (tap for the hop actions) and whether the large size got there.
  Not on iOS over IPv6, where apps cannot set Don't Fragment.
  Tested in the netns topology: the server's 10.99.7.1 (fd99:7::1) sits
  behind r2, whose forward filter drops packets over 1200 bytes silently;
  r1 still reports its 1400-byte link, so the search sees both a reported
  limit (1400, r1) and a silent one (1200), and the black hole is found
  after r2. Jumbo frames: the client's second link (MTU 9000) sits on a
  Linux bridge with 10.99.8.1 (9000 everywhere: 9000 found in two probes)
  and 10.99.8.3 behind a 1500 bridge port, which the bridge drops larger
  frames to without a word (found as a black hole at 1504: a Linux bridge
  lets a VLAN tag's 4 bytes more through).

Limits: a target that does not answer pings gives no result; the result is
for one flow's path (ECMP paths can differ); a router that rate-limits ICMP
errors can make a size look silently dropped; jumbo sizes only toward the
local network and only when the device's own link takes them. iOS: that `IP_DONTFRAG` applies to ICMP datagram
sockets and that Darwin delivers the errors to them is still to be confirmed
on a phone (the simulator's loopback is larger than 1500).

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
6. **Done (v0.7):** Paris traceroute and multipath discovery over ICMP;
   path MTU discovery. Tested in CI through a 1400-byte link and an
   nftables per-flow balancer in the netns topology.
7. **Done (v0.37):** UDP flows for Paris traceroute on Android (iOS has no
   Time Exceeded for UDP sockets).
8. **Done (v0.34):** IP version per target and every RFC 6052 NAT64 prefix
   length. The choice among a name's addresses is unit-tested (dual-stack,
   IPv4-only and IPv6-only networks, with and without NAT64) and run in CI
   on the netns topology, whose client namespace resolves `hl-server` (both
   versions) and `hl-server4` (IPv4 only) from `/etc/netns/hl-client/hosts`.

## Testing traceroute locally (Linux, root)

```bash
cd core
sudo ./probe/tests/netns-topology.sh up     # client → r1 → r2 / r2b → server
sudo ip netns exec hl-client env HOPLENS_NETNS=1 cargo test -p hoplens-probe --test netns
sudo ./probe/tests/netns-topology.sh down
```

Linux routers rate-limit ICMP errors per source (an `inet_peer` token
bucket), so a fresh peer may get its first Unreachable suppressed. Real
routers do the same — the app must treat a missing reply as "no answer", not
as "no router".

## Known limits

- TCP SYN traceroute and Dublin traceroute need raw sockets — not planned on
  mobile.
- iOS suspends apps in the background, so continuous monitoring runs only in
  the foreground there. Android can use a foreground service.
