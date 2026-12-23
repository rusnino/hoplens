# HopLens privacy policy

_Effective: 23 December 2026 (updated for v0.82)_

HopLens is an open-source network diagnostics app
(<https://github.com/rusnino/hoplens>). This policy explains what the app does
with data. In short: **the developer collects nothing.** There are no
accounts, analytics, advertising, tracking or crash reporting, and the app
does not send any data to servers run by the developer.

## Data stored on your device

HopLens keeps the **results of finished runs** — pings, traceroutes, path
monitor sessions, scans and bandwidth tests — in a History on your phone:
one file per result in the app's own folder, the last 200, so you can open,
share or repeat them. Each holds what the screen showed: targets, addresses,
host names, AS numbers and timings, and the **network it ran on**: the kind
of connection (Wi-Fi, mobile data, Ethernet; whether a VPN was up) and the
provider of your public address as its AS number and registry name (for
example "AS9198 KAZTELECOM-AS"). Not your public IP address, and not the
Wi-Fi name. Swipe one away in History to delete it, or use Clear history;
deleting the app removes them too. Lookups and network info are not kept. When you share a result as an image or a JSON file, the
file is written to the app's temporary folder for the share sheet, which the
system clears.

In its own settings on your phone, HopLens also stores:

- the last 10 targets you opened (host names, IP addresses or AS numbers)
  and the ones you starred as favourites, in your order and with any name
  you gave them, shown on Overview, and for a host name the IP version you
  chose for it (IPv4 or IPv6), kept as long as the target is recent or a
  favourite. Swipe one away to remove it, or long-press › Clear all recent
  targets; deleting the app removes them too;
- which DNS server Lookup asks (Public, This network or Custom) and the
  address you typed for Custom;
- the Bandwidth servers you saved with ☆: their kind and address, never a
  pre-shared key;
- the Network doctor runs you saved with **Save as when it worked** (one
  per network, ten at most) and the runs from a computer you opened in
  **Saved runs** or with **Open in HopLens** from another app: their results and what they saw — the device's interface
  addresses, router, DNS servers, proxy settings, public addresses,
  provider and the clock — and, for a run of this phone, the kind of
  connection and the provider it was saved on, until you save that
  network's run again or tap **Forget this run**;
- the hosts you pinned to the Workspace (at most four), until you unpin
  them;
- the computers you saved in Wake-on-LAN (Android): the name you gave each,
  its MAC address and, if you entered them, its address and where to send
  the packet;
- whether Path monitor draws its graphs on one scale or one per hop;
- that you accepted the notice shown before the first scan, that it has
  asked once whether to notify you when a measurement ends, and on iOS that
  it has already explained the Local Network permission (below), so none of
  these is repeated.

None of this leaves your phone through HopLens. Android's backup excludes
the app's data. On iOS the History folder is excluded from iCloud and
computer backups; app settings (the targets above) are part of your device's
own backup, as for every app.

## Network traffic the app sends

HopLens is a network tool, so the diagnostics you start send traffic over
the internet. Each recipient sees your IP address and the request itself,
and handles it under its own privacy policy:

| What you do | Who receives what |
|---|---|
| Ping / traceroute | The host you enter and every router on the path receive ICMP Echo Requests from your address. |
| Enter a host name | Your device's normal (system) DNS resolver receives the name. On a network without IPv4 it also receives a query for `ipv4only.arpa`, used to reach IPv4 addresses through the network's NAT64. |
| DNS lookup | Cloudflare (1.1.1.1, or 2606:4700:4700::1111 on IPv6-only networks) or, as a fallback, Google (8.8.8.8 / 2001:4860:4860::8888) receive the name and record type. If you choose **This network** under DNS server, your network's own DNS servers (usually your router, mobile operator or company) receive them instead; with **Custom**, the server you enter. |
| ASN lookup, and router names / ASNs shown next to traceroute hops | Cloudflare / Google DNS and Team Cymru (asn.cymru.com) receive the IP addresses being looked up. Names of private addresses (your own network) are asked from your device's normal resolver instead, usually your router. |
| LAN scan | Every address of the range you scan (your local subnet or your VPN's, at most 254 around your device, or 1,022 if you pick the wider range) receives ICMP Echo Requests and TCP connection attempts to a few common ports (22, 53, 80, 443, 445, 554, 631, 3389, 7000, 8008, 8080, 8123, 8291, 8728, 9100, 62078). Each device found receives a NetBIOS name request (UDP port 137), which Windows machines and file servers answer with their computer and workgroup names. Your device's normal resolver, usually your router, receives the addresses of the devices found, to look up their names. Devices on your local network also receive multicast DNS (mDNS) queries for the services devices announce — AirPlay, Google Cast, printers, HomeKit, Home Assistant, file sharing, SSH and the like — sent by the system (Bonjour on iOS, Android's network service discovery) for a few seconds; the names and kinds they announce label the devices found. On iOS each service found also receives a TCP connection that is closed at once, which is how iOS gives its address. A name a device announces in a form that carries its hardware address ("[aa:bb:…]") is shown without it. On Android, since v0.74, every device on the same Wi-Fi or Ethernet link also receives two IPv6 Echo Requests sent to the link's all-nodes group (ff02::1), from each of your device's IPv6 prefixes; the addresses that answer, with a hardware address an address may carry, are shown and kept in the scan's result, and the resolver receives the global ones to look up their names. Nothing leaves your local network. |
| Port scan | The host you enter receives TCP connection attempts to the ports you choose (at most 4096, at most 250 per second). Once the scan is done, its open web and TLS ports (80, 443, 8080, 993 and the like) receive one HTTP request (`GET /`, with the app's name and version as User-Agent) or a TLS handshake, to show the server's name and certificate. |
| TLS check | The host you enter receives a TCP connection and a TLS handshake on the port you choose; an HTTPS port also receives one HTTP request (`GET /`, with the app's name and version as User-Agent), and a mail, LDAP, FTP or PostgreSQL port the plain-text greeting that asks it to start TLS (STARTTLS). Nothing is logged in to and no mail is sent. Since v0.77, when you tap **Check which versions and ciphers it accepts**, the same host and port also receive some 30 to 60 more connections, each with one TLS ClientHello (SSL 3.0 to TLS 1.3, offering the cipher suites the app knows, and since v0.81 one TLS 1.3 key exchange group at a time), STARTTLS first where the check does it; each is closed after the server's first answer. Since v0.78, after each check the same server also receives one more TLS ClientHello (TLS 1.2, asking for the Certificate Transparency timestamps it may send in its first answer), and the certificate's CA receives a request about it ([Certificate checks](#network-traffic-the-app-sends), below). |
| Wake-on-LAN (Android) | Every device on your local network receives the magic packet (UDP, port 9 or 7, to the network's broadcast address): the MAC address of the computer to wake, repeated. If you enter **Send to**, that address receives it instead; if you enter the computer's address, it receives a ping every 2 seconds until it answers, for at most 2 minutes. |
| Network doctor | Reads the phone's proxy settings for the network it is on (Android's and iOS's own, no permission), shown and kept in the run; they are not sent anywhere. The checks of Network info (above) and, in order: 1.1.1.1 and 8.8.8.8 (on IPv6, Cloudflare's and Google's IPv6 addresses) receive TCP connections to port 443 and two pings; your device's normal resolver and 1.1.1.1 / 8.8.8.8 receive a DNS query for `example.com`; Google (connectivitycheck.gstatic.com) receives one HTTP request, to tell a captive portal; Cloudflare (time.cloudflare.com) or Google (time.google.com) receive one time request (NTP); www.google.com receives a TLS handshake, to tell HTTPS interception; probes toward 1.1.1.1 find the path MTU. The host you enter, if any, receives a DNS lookup of its name and a TCP connection to its port, with a TLS handshake on a TLS port. |
| Workspace | Each host you pin receives an ICMP Echo Request every second while the Workspace page is open (Pause stops them); a host name is first resolved by your device's normal resolver. |
| Certificate checks (TLS check, port scan, Network doctor) | Since v0.72, a certificate is also checked by your phone's own certificate check, as its other apps' connections are. That check may ask the certificate authority that issued it — at the address written in the certificate (OCSP or CRL) — whether it was revoked, and on iOS may download a missing CA certificate: the authority receives your IP address and learns which certificate was checked. Since v0.78, after a **TLS check** the app also asks that CA itself, at the addresses written in the certificate: its OCSP responder (one HTTP request naming the certificate's serial number), else it downloads the CA's revocation list (CRL), and on a missing intermediate certificate downloads that from the CA. The CA receives your IP address and learns which certificate was checked; nothing else is sent. |
| Subnet calculator | Nobody: it is calculated on the phone. It reads your device's own address on the network to start with. |
| Map of a trace | Nobody: the countries of the hops' addresses (DB-IP's free database) and the world map (Natural Earth) come with the app and are looked up on the phone. |
| WHOIS | IANA (whois.iana.org) and the registry or registrar it refers to receive the domain, IP or AS number. |
| Bandwidth test | The xfr or iperf3 server you enter or pick receives test traffic (TCP, UDP or QUIC) from your address. An iperf3 server also receives the app's name and version and the test's own figures (bytes, loss), as the iperf3 protocol exchanges results. With an xfr pre-shared key, the key is used to authenticate. |
| Bandwidth › Servers nearby | Devices on your local network receive multicast DNS (mDNS) queries for xfr servers (`_xfr._tcp`), sent by the system (Bonjour on iOS, Android's network service discovery) only while the page is open. On iOS each server found also receives a TCP connection that is closed at once, which is how iOS gives its address. Nothing leaves your local network. |
| Public iperf3 servers | Run by their providers (the app names the provider of each server), who handle test traffic under their own policies. The list is part of the app, taken from the Public iPerf3 Serverlist (iperf3serverlist.net); the app does not download it, and HopLens does not provide or contact any server of its own. **Find the nearest** sends one ping (ICMP Echo Request) to each listed server, and resolves their names with your device's resolver, only when you tap it. |
| Network info, and saving a result to History | Google (ns1.google.com) or Cisco OpenDNS (resolver1.opendns.com) receive a DNS query from which they see your public IP address; Cloudflare / Google DNS and Team Cymru receive that address to look up its ASN. For History this happens at most every 10 minutes on the same network. Probes are also sent toward 1.1.1.1 (2606:4700:4700::1111 on IPv6-only networks) with a TTL of 1 and 2, which reach only your first router and the one after it (your provider's), to judge NAT. |

These requests are made only when you open a tool or press Start / Scan /
Search / Check; a scan never starts by itself.

**Sharing results.** Share (in Ping, Traceroute, Path monitor, the scans,
Bandwidth and Compare) hands the result — as text, an image or a JSON file — to the app or person
you pick in your phone's share sheet, and to no one else. A shared result
contains what the screen shows: addresses, names and timings, including
your public and local IP addresses where the tool shows them, and the
network it ran on (Wi-Fi or mobile data, and your provider's AS number and
name). A shared comparison holds both runs it compares, each with its time
and network.

## Permissions

- Android: `INTERNET` — required to send the diagnostics above.
- Android: `ACCESS_NETWORK_STATE` — lets Lookup read the DNS servers of the
  network you are on (DNS server › This network). It gives no access to your
  data, and Android does not ask for it.
- iOS: **Local Network** — iOS asks once before the app can reach devices on
  your local network (for example pinging your router, scanning your network
  or testing against a bandwidth server at home). HopLens explains this just before iOS asks. Declining
  only blocks local addresses; you can change it in Settings › Privacy &
  Security › Local Network.
- iOS: **Add to Photos** — asked only if you share a result image and
  choose Save Image; HopLens cannot read your photos.
- **Notifications** (Android 13+: `POST_NOTIFICATIONS`; iOS) — optional.
  HopLens asks the first time you leave a running measurement with Back,
  after explaining why. If you allow it, a notification appears when a
  measurement ends while the app is in the background, with what the
  measurement's line shows: the tool, the host you entered and the result
  (for example "Traceroute · example.com — 93.184.215.14 reached in 7
  hops"). It is made on your phone: HopLens has no server and uses no push
  service (no Firebase Cloud Messaging, no Apple Push Notification service),
  so nothing about it leaves the phone. As with any notification, its text
  may show on the lock screen, depending on your phone's settings. Change it
  in About › When a measurement ends or the system settings; on Android 12
  and older notifications are allowed unless you turn them off there.
- iOS: while a measurement runs and you switch to another app, HopLens asks
  iOS for the short time it gives an app to finish what you started (about
  30 seconds), so the measurement can end in the background.
- Ping, Path monitor and bandwidth tests keep the screen from turning off
  while they run (no permission needed), so the phone does not pause them.

Links in the app (this policy, the source code, issue reports) open in your
browser; the app itself does not load web pages.

**Reporting a problem.** About › Report a problem, and Share › Report a
problem on a result, open a new report (an issue) on GitHub in your browser
with the HopLens version, your system's version (for example "Android 15")
and the phone's model (for example "Pixel 7" or "iPhone14,2", not anything
that identifies your phone) filled in. From a result, the result is also
copied to the clipboard for you to paste. Nothing is sent until you submit
the report on GitHub, where you can change or remove anything first. Reports
there are public and need a GitHub account; GitHub handles them under its
own privacy policy.

The app does not access your location, contacts, files, camera, microphone,
or hardware identifiers (MAC addresses are not read). A file you open in
HopLens from another app (since v0.76: AirDrop, Files, a file manager or a
messenger) or pick in **Saved runs** is the only file it receives; it is
read on your device, kept only if it is a Network doctor run, and the copy
the system handed over is removed.

## Children

HopLens is a technical tool not directed at children and collects no data
from anyone.

## Changes and contact

Changes to this policy are published in this file; its history is visible in
the repository. Questions: open an issue at
<https://github.com/rusnino/hoplens/issues>.
