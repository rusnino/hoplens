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

## WHOIS

TCP/43, starting at `whois.iana.org` and following `refer:` / `whois:`
(IANA), `Registrar WHOIS Server:` (thin gTLD registries) and
`ReferralServer:` (ARIN) — at most 3 servers, 256 KB per reply. A failed
referral keeps the earlier answers. Port 43 is blocked on some mobile and
corporate networks.

## Tests

- `cargo test -p hoplens-lookup` — parsers plus in-process DNS (UDP, TCP
  fallback, NXDOMAIN, dead server failover) and WHOIS referral servers on
  loopback. No internet needed.
- `HOPLENS_LIVE=1 cargo test -p hoplens-lookup --test live` — real 1.1.1.1,
  Team Cymru and IANA. Runs in CI.
