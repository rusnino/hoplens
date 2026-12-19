# DNS, ASN and WHOIS

`core/lookup` is blocking and needs no async runtime, so it runs on a plain
worker thread behind flutter_rust_bridge.

## DNS

- Own stub resolver on top of `hickory-proto` (encoding/decoding only):
  UDP, retried over TCP when the reply is truncated; replies with a foreign
  ID are ignored.
- Servers are explicit: **1.1.1.1, 8.8.8.8, then their IPv6 addresses**
  (2606:4700:4700::1111, 2001:4860:4860::8888, so lookups work on IPv6-only
  networks — an unreachable family fails fast) by default. Mobile platforms
  have no `/etc/resolv.conf`, and the system resolver only answers A/AAAA —
  not MX, TXT, NS, SOA, CAA, SRV or PTR.
- Host names for ping/traceroute still go through the system resolver
  (`getaddrinfo`), so they follow VPN / Private DNS settings.
- PTR on an IP input is converted to its `in-addr.arpa` / `ip6.arpa` name.

### DNS server

The **DNS server** row picks who answers, kept in app settings
(`lib/lookup/dns_settings.dart`):

| Choice | Servers | When |
|---|---|---|
| Public (default) | 1.1.1.1, 8.8.8.8, their IPv6 addresses | Same answers everywhere |
| This network | What the phone uses now: Android `LinkProperties.getDnsServers()` of the active network (`ACCESS_NETWORK_STATE`, a normal permission with no prompt); iOS `res_9_getservers` from libresolv, loaded at run time | Networks that block public resolvers; split-horizon names (`nas.lan`) |
| Custom | One address the user types (`9.9.9.9`, `[2001:db8::53]:5353`) | Testing a specific resolver |

The bridge takes a comma-separated list and tries the servers in order, so
every server of the network is used. Link-local servers (`fe80::…`) are left
out: they need an interface scope. When public resolvers time out, Lookup
offers **Use this network's DNS server** next to the error.

Limits: queries go out as plain DNS on port 53 to those addresses. With
Android Private DNS (DNS over TLS), iCloud Private Relay or a VPN that
filters port 53, the phone's own answers may come from elsewhere; the
network's servers can then refuse or time out — pick Public or Custom. On
iOS the servers come from the system resolver library; if it reports none,
Lookup asks for a Custom address.

### Pivots

Each answer leads on with one tap, on a new page (Back returns):

- A / AAAA → the address's origin AS;
- NS, CNAME, PTR, MX, SRV, SOA (primary server) → that name's A records
  (`dnsPivot` in `lookup_screen.dart`; a null MX `0 .` leads nowhere);
- an ASN result → **WHOIS for AS…** and **WHOIS for** the address.

## ASN

Team Cymru's DNS interface: `<reversed-ip>.origin.asn.cymru.com TXT` gives
origin AS, prefix, country and registry; `AS<n>.asn.cymru.com TXT` gives the
AS name. DNS instead of WHOIS/43 because it is fast, cacheable and rarely
blocked. Private, CGNAT, documentation and other reserved ranges are never
looked up.

Traceroute hops are enriched with reverse DNS and ASN in parallel; results
are cached per address for the session and failures are silent.

## Public IP

Asked over DNS, no HTTP service involved:

1. `o-o.myaddr.l.google.com TXT` sent straight to ns1.google.com
   (216.239.32.10 / 2001:4860:4802:32::a) — the answer is the querier's address;
2. fallback: `myip.opendns.com A/AAAA` at resolver1.opendns.com
   (208.67.222.222 / 2620:119:35::35).

Querying the IPv6 server addresses also answers "does IPv6 work at all":
an error there is shown as "no IPv6 connectivity". The ASN of the public
address comes from the same Team Cymru lookup.

## Local interfaces and first hop

`core/netinfo` reads interfaces with `getifaddrs` (iOS; Android API 24+ =
our minSdk) and classifies each address (global, private, carrier NAT,
link-local, loopback). MAC addresses are not read — both platforms hide them.
The default gateway is not readable from an app sandbox, so the app finds
the first-hop router with a TTL 1 probe instead.

Interfaces get friendly names from their system names
(`interfaceKind` in `lib/net/network_verdict.dart`): `en0` / `wlan*` Wi-Fi,
`pdp_ip*` / `rmnet*` / `ccmni*` / `clat*` mobile data, `utun*` / `tun*` /
`ipsec*` VPN or tunnel, `bridge*` / `swlan*` hotspot, `awdl*` / `llw*` /
`p2p*` Wi-Fi peer-to-peer, `rndis*` / `usb*` USB tethering, `eth*` / `en*`
Ethernet. iOS also has system interfaces (`anpi*`, `ipsec*` for its own
services) that keep their system name. The system name stays next to the
friendly one.

## Connection verdict

Network info opens with two sentences (`judgeNetwork`):

- **IPv4 / NAT.** The active IPv4 address is the one whose subnet holds the
  first hop, else Wi-Fi or Ethernet, else mobile data (phones keep mobile
  data up on Wi-Fi). Then: that address is the public one → no NAT; it is in
  100.64.0.0/10, it is a private address on mobile data, or the first hop is
  in 100.64.0.0/10 → carrier-grade NAT; the hop past the router (a TTL 2
  probe toward 1.1.1.1) is in 100.64.0.0/10 → CGNAT behind the router; that
  hop is private → "possibly twice" (providers also number core links
  privately, so this stays a hint); otherwise NAT at the router.
- **IPv6.** The public IPv6 was detected → works (and no NAT when the phone
  has a global address); no IPv6 → said plainly; IPv6 but no IPv4 →
  IPv6-only network with NAT64.

The router's own WAN address is not visible from the phone, so a CGNAT
whose next hop answers from a public address is not caught. The verdict
waits for all four checks.

## Overview search field

The field names its input as you type (`classifyTarget` in
`lib/net/target_kind.dart`): IPv4, IPv6, host name (letters of any script,
underscores), AS number, or "not a host name, IP address or AS number"
(`1.1.1.256`, `example..com`). A pasted link opens its host; `[v6]` brackets
are dropped. Pseudo-targets: **router** / **gateway** opens the first hop
(probing it if Overview has not found it yet), **my IP** / **me** opens the
public address.

## WHOIS

TCP/43, starting at `whois.iana.org` and following `refer:` / `whois:`
(IANA), `Registrar WHOIS Server:` (thin gTLD registries) and
`ReferralServer:` (ARIN) — at most 3 servers, 256 KB per reply. A failed
referral keeps the earlier answers. Port 43 is blocked on some mobile and
corporate networks.

## Subnet calculator

Since v0.68: Tools › Subnet calculator, on iOS and Android. It starts with
this device's own address and prefix on its network and recalculates as you
type `10.0.0.5/22`, `192.168.1.10 255.255.255.0`, `192.168.1.10/255.255.255.0`
or `2001:db8::/48` (an IPv6 zone such as `%en0` is dropped). Pure arithmetic
on the phone, in Dart (`app/lib/subnet/subnet.dart`, with `BigInt` for
IPv6), so nothing is sent and it needs no network.

- **IPv4**: network, netmask, wildcard (as in Cisco ACLs), broadcast, the
  host range and count — without the network and broadcast addresses up to
  /30; both addresses of a /31 (point-to-point, RFC 3021); the one of a
  /32 — the address and the mask in binary.
- **IPv6**: network (RFC 5952 compression), the range, the number of
  addresses (2^n, and in words past a trillion), how many /64 networks a
  shorter prefix holds, the address written out in full.
- **Both**: the kind of address (RFC 1918 private, carrier-grade NAT
  100.64/10, link-local, documentation, multicast, unique local, NAT64,
  6to4, Teredo, global), the reverse-DNS zone on an octet or nibble
  boundary, and the split into longer prefixes (up to 8 bits more, the
  first 64 listed).

A mask whose ones are not contiguous (`255.0.255.0`) is refused with that
reason; an address without a prefix asks for one. A tap copies a value;
Share gives the result as text, an image or JSON (`subnet`).

## Tests

- `cargo test -p hoplens-lookup` — parsers plus in-process DNS (UDP, TCP
  fallback, NXDOMAIN, dead server failover) and WHOIS referral servers on
  loopback. No internet needed.
- `HOPLENS_LIVE=1 cargo test -p hoplens-lookup --test live` — real 1.1.1.1,
  Team Cymru and IANA. Runs in CI.
- `app/test/subnet_test.dart` — the calculator: masks, /31 and /32, kinds,
  reverse zones, IPv6 compression, splits, counts and the error sentences.
