# DNS, ASN and WHOIS

`core/lookup` is blocking and needs no async runtime, so it runs on a plain
worker thread behind flutter_rust_bridge.

## DNS

- Own stub resolver on top of `hickory-proto` (encoding/decoding only):
  UDP, retried over TCP when the reply is truncated; replies with a foreign
  ID are ignored.
- Servers are explicit: **1.1.1.1, then 8.8.8.8** by default, or one server
  given in the UI. Mobile platforms have no `/etc/resolv.conf`, and the
  system resolver only answers A/AAAA — not MX, TXT, NS, SOA, CAA, SRV or PTR.
- Host names for ping/traceroute still go through the system resolver
  (`getaddrinfo`), so they follow VPN / Private DNS settings.
- PTR on an IP input is converted to its `in-addr.arpa` / `ip6.arpa` name.

Networks that block outbound DNS to public resolvers will fail these lookups;
a "use system DNS server" option is a known follow-up.

## ASN

Team Cymru's DNS interface: `<reversed-ip>.origin.asn.cymru.com TXT` gives
origin AS, prefix, country and registry; `AS<n>.asn.cymru.com TXT` gives the
AS name. DNS instead of WHOIS/43 because it is fast, cacheable and rarely
blocked. Private, CGNAT, documentation and other reserved ranges are never
looked up.

Traceroute hops are enriched with reverse DNS and ASN in parallel; results
are cached per address for the session and failures are silent.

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
