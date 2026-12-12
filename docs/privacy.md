# HopLens privacy policy

_Effective: 12 December 2026 (updated for v0.6)_

HopLens is an open-source network diagnostics app
(<https://github.com/rusnino/hoplens>). This policy explains what the app does
with data. In short: **the developer collects nothing.** There are no
accounts, analytics, advertising, tracking or crash reporting, and the app
does not send any data to servers run by the developer.

## Data stored on your device

HopLens keeps results (pings, traceroutes, lookups) only in memory while the
screen is open. The only thing it writes to storage is one setting on iOS:
that it has already explained the Local Network permission (below), so the
explanation is not repeated. No personal data is stored.

## Network traffic the app sends

HopLens is a network tool, so the diagnostics you start send traffic over
the internet. Each recipient sees your IP address and the request itself,
and handles it under its own privacy policy:

| What you do | Who receives what |
|---|---|
| Ping / traceroute | The host you enter and every router on the path receive ICMP Echo Requests from your address. |
| Enter a host name | Your device's normal (system) DNS resolver receives the name. On a network without IPv4 it also receives a query for `ipv4only.arpa`, used to reach IPv4 addresses through the network's NAT64. |
| DNS lookup | Cloudflare (1.1.1.1, or 2606:4700:4700::1111 on IPv6-only networks) or, as a fallback, Google (8.8.8.8 / 2001:4860:4860::8888) receive the name and record type — or the DNS server you enter instead. |
| ASN lookup, and router names / ASNs shown next to traceroute hops | Cloudflare / Google DNS and Team Cymru (asn.cymru.com) receive the IP addresses being looked up. |
| WHOIS | IANA (whois.iana.org) and the registry or registrar it refers to receive the domain, IP or AS number. |
| Bandwidth test | The xfr server you enter receives test traffic (TCP, UDP or QUIC) and, if you set one, your pre-shared key is used to authenticate. HopLens does not provide or contact any server of its own. |
| Network info | Google (ns1.google.com) or Cisco OpenDNS (resolver1.opendns.com) receive a DNS query from which they see your public IP address; Cloudflare / Google DNS and Team Cymru receive that address to look up its ASN. A probe is also sent toward 1.1.1.1 (2606:4700:4700::1111 on IPv6-only networks) with a TTL of 1, which reaches only your first router. |

These requests are made only when you open a tool or press Start / Search.

## Permissions

- Android: `INTERNET` — required to send the diagnostics above.
- iOS: **Local Network** — iOS asks once before the app can reach devices on
  your local network (for example pinging your router or testing against an
  xfr server at home). HopLens explains this just before iOS asks. Declining
  only blocks local addresses; you can change it in Settings › Privacy &
  Security › Local Network.

Links in the app (this policy, the source code, issue reports) open in your
browser; the app itself does not load web pages.

The app does not access your location, contacts, files, camera, microphone,
or hardware identifiers (MAC addresses are not read).

## Children

HopLens is a technical tool not directed at children and collects no data
from anyone.

## Changes and contact

Changes to this policy are published in this file; its history is visible in
the repository. Questions: open an issue at
<https://github.com/rusnino/hoplens/issues>.
