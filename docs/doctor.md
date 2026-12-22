# "Why doesn't it work" (`hoplens doctor`)

One run checks the network layer by layer and names the first layer that
breaks, with what to do about it — the question a help desk asks first,
answered before the ticket is written. The checks live in `core/doctor`
(`hoplens-doctor`): unprivileged and blocking (ping sockets, TCP connects, DNS
and SNTP over UDP, plain HTTP, TLS through rustls), so the app runs them on a
phone too ([In the app](#in-the-app)); so do the report's JSON
(`hoplens_doctor::json`) and the comparison (`hoplens_doctor::baseline`). The
command-line tool adds what only a desktop knows: proxy settings, the hosts
file, the OS and the machine's name ([cli.md](cli.md)).

```text
$ hoplens doctor example.com
hoplens doctor · 2026-12-16 19:58 +0500 · macOS 27.2.1 · hoplens 0.56.1 · 3.9 s
  ok    Interfaces  en0 192.168.212.5/24, 2a11:6c7:1104:8900::/64 (9 addresses)
  ok    Gateway     192.168.212.1: 3/3 replies, 4.1 ms
  ok    Internet    TCP 443 to 1.1.1.1 in 91 ms, 8.8.8.8 in 92 ms; ping 2/2
  ok    DNS         the system resolver (192.168.212.1) answers in 12 ms; public 1.1.1.1 9 ms, 8.8.8.8 11 ms
  ok    Web         no captive portal (HTTP 204 in 95 ms); clock in sync (+0.02 s, NTP time.cloudflare.com)
  ok    IPv6        TCP 443 to 2606:4700:4700::1111 in 96 ms
  info  Path MTU    1460 bytes, reported by 192.168.212.1 (PPPoE or a tunnel on the way)
  ok    Host        example.com: connected to 172.66.147.243:443 in 92 ms
Verdict: No problem found: this device reaches the internet and example.com.
```

## The layers, in order

The order makes the verdict the cause, not a symptom: with no way past the
gateway, DNS fails too, and the verdict names the internet.

| Layer | Checked | Fails when |
|---|---|---|
| Interfaces | connected interfaces and their addresses (IPv6 link-local left out, one /64's addresses counted); VPN tunnels (utun, wg, tun, ppp… with an address) | nothing is connected; only a self-assigned 169.254.x.x (DHCP did not answer); no address |
| Gateway | the router that answers a TTL 1 probe toward 1.1.1.1, then 3 pings to it | there is no route at all. A silent first router is a warning; loss or a slow LAN too |
| Internet | TCP 443 to 1.1.1.1 and 8.8.8.8 (IPv6 ones on an IPv6-only network), 2 pings | no TCP 443 anywhere. Ping answering, or public DNS answering, then means a firewall or a required proxy; nothing answering, a dead line |
| DNS | `example.com` through the system resolver (its servers from `/etc/resolv.conf`; on Windows those of the connected adapters) and from 1.1.1.1 and 8.8.8.8 directly | the system resolver fails: "the network's DNS fails" when public DNS answers, "DNS is blocked" when nothing does. Slow (> 1.5 s) is a warning; blocked public DNS a note (normal on company networks) |
| Web | `http://connectivitycheck.gstatic.com/generate_204`: 204 means the open web. Meanwhile the clock: one SNTP request (RFC 4330, UDP 123, an ordinary socket) to `time.cloudflare.com`, then `time.google.com`, 2 s for both, to the millisecond; when neither answers, the `Date` header of that 204 (whole seconds). The summary names the source (`NTP time.cloudflare.com`, `HTTP Date`). Then a TLS handshake with `www.google.com`, whose certificate always comes from a public CA ([tls.md](tls.md)) | any other answer: a captive portal (its sign-in address shown) or a proxy. Port 80 closed is a warning; a clock off by 5 minutes or more too (TLS and Kerberos fail), from either source — so NTP still tells the time where port 80 is closed. NTP not answering is a detail (company networks often keep UDP 123 to their own servers). HTTPS intercepted (a certificate from a CA installed on this device, or from an antivirus or proxy) is a warning, a certificate the device does not trust a failure, a handshake cut off a warning |
| IPv6 | with a global IPv6 address: TCP 443 to Cloudflare's and Google's IPv6 | never; IPv6 set up but not working is a warning (apps stall before falling back to IPv4). No IPv6 is a note |
| Path MTU | the path MTU toward 1.1.1.1 ([probing.md](probing.md)) | never; a black hole is a warning, a smaller MTU a note |
| Host | with a target: its name through the system resolver (and against 1.1.1.1), then TCP to its port (443 unless given); on a TLS port (443, 993, 636, 465, 8443…) its certificate; on a STARTTLS port (25, 587, 143, 110, 389, 21, 5432) the upgrade first ([tls.md](tls.md#starttls)) | the name does not resolve (the system's DNS only, or nowhere), the port refuses (nothing listens) or does not answer (a firewall, or the host is down); the certificate is invalid (expired, another name, untrusted) or the handshake fails. Expiring within 14 days is a warning, and so is a server without STARTTLS or a firewall that strips it |

A layer that depends on a failed one is skipped ("needs DNS and the
internet"). Without ping sockets (Linux with `net.ipv4.ping_group_range`
closed) the gateway and the MTU are skipped and the other layers still run.

The verdict is the first failing layer with its advice; with none, the
warnings by name; else "No problem found". Exit status 1 when a layer fails,
0 otherwise.

## The report for a ticket

`hoplens doctor -r` prints Markdown: a table of the configuration (time,
machine and OS, interfaces, VPN, gateway, DNS servers, proxy, public IPv4
with its AS and IPv6, the host checked), the verdict, a table of every layer
and "What to do" for each warning and failure. Paste it into the ticket or
the chat with IT.

`--hide-addresses` hides this device's public addresses — its public IPv4
and its IPv6 /64 (`37.99.x.x`, `2a11:6c7:1104::x`). Private, link-local and
carrier-NAT addresses stay, and so do the servers' addresses: they identify
no one and help the reader. `--json` gives the same as `hoplens-doctor/1`
(steps with status, summary, details, advice and time; facts; verdict). The
facts carry the clock as `clock_skew_s` (the source's time minus this
device's, whole seconds), `clock_skew_ms`, `clock_source` (`ntp` or `http`)
and `clock_server`.

## Compared with when it worked

"It worked yesterday" is the most common ticket, and what changed is the
answer. Save a run while the network works, and compare with it when it
does not:

```bash
hoplens doctor --save ~/hoplens-ok.json      # on a good day
hoplens doctor --compare ~/hoplens-ok.json   # when it breaks
```

`--save` writes the run's `hoplens-doctor/1` JSON (with its addresses, even
with `--hide-addresses`: it stays on the device and the comparison needs
them; a `--json` output saved by hand works the same). `--compare` reads one
before the checks and adds a section before the verdict:

```text
Since 2026-12-10 14:03 +05 (/tmp/old.json):
  VPN          utun4 10.8.0.2 → none
  DNS servers  192.168.1.1 → 10.255.255.53, 203.0.113.53
  Provider     AS21299 KAR-TEL-AS - Kar-Tel LLC → not found
  Web          ok: no captive portal; HTTPS as expected → WARN: HTTPS is intercepted: www.google.com's certificate comes from sandbox-egress-gateway-production Egress Gateway CA, a CA installed on this device, not a public CA; no captive portal (HTTP 204 in 22 ms); clock in sync (HTTP Date)
```

That is a real run in a sandbox (no VPN, no AS lookup, an HTTPS-intercepting
gateway), compared with a saved run edited to look like a home network with
a VPN. The gateway is missing from it because the sandbox's run could not
probe one (no ICMP for that user).

What it compares: the device's name and the host checked, each interface's
IPv4 addresses and IPv6 /64 networks (a new privacy address in the same /64
is no change; an interface that appeared or went is), VPN tunnels, the
gateway (unless one of the runs could not probe it), DNS servers and
proxies as sets, the provider (AS), the public IPv4 and the public IPv6's
/64, the clock when it moved by a minute or more, and every layer whose
status changed, with its summary then and now. The same result in other
words (times, counts) is no change. With `-r` it is a table in the report
("Then", "Now"); with `--json`, `baseline` (file, time) and `changes` (what,
before, after). `--save` and `--compare` go together too: compare with the
last good run and save this one.

## Proxy and the hosts file (desktop)

The command lists the proxies that programs on this machine use: the
`HTTPS_PROXY` / `HTTP_PROXY` / `ALL_PROXY` environment variables and, on
macOS, the system's (`scutil --proxy`: HTTP, HTTPS, SOCKS, a PAC file,
WPAD); on Windows the one in Internet Settings (`ProxyServer` when enabled,
`AutoConfigURL`). The checks themselves connect directly: when the internet layer
fails with a proxy set, the network probably allows only the proxy.

With a target, a line for it in the hosts file is shown under the host check
(`hoplens hosts` explains the whole file). For a port on this machine —
nothing listens, or another program took it — `hoplens sockets -l -p <port>`
names the process that holds it ([cli.md](cli.md#sockets)).

## In the app

Since v0.69: Tools › Network doctor, and Overview › Why doesn't it work?
(which starts at once). The same core runs the same layers in the same
order, on a worker thread behind flutter_rust_bridge; the screen lists the
layers as they run, then the verdict as a card, each layer with its status
(a tap shows what was seen, what to do and how long it took) and what this
device has: interfaces, VPN, router, DNS servers, public addresses,
provider, the clock. An optional host is checked at the end, typed as
`hoplens tls` takes it (`example.com`, `mail.example.com:993`, a URL —
`hoplens_tls::Target`). Share gives text, an image or the run's
`hoplens-doctor/1` JSON; the run is kept in History.

What a phone does differently:

- **DNS servers** come from the platform (Android's `LinkProperties`, iOS's
  resolver configuration, the channel the Lookup tool uses), passed in as
  `Options::dns_servers`: phones have no resolv.conf.
- **The proxy** is the phone's own, since v0.73: the one Android's HTTP
  stack uses for the network (`LinkProperties.getHttpProxy`, else the
  global `ConnectivityManager.getDefaultProxy`; a Wi-Fi's manual or PAC
  proxy) and iOS's for the current network (`CFNetworkCopySystemProxySettings`:
  HTTP, HTTPS, SOCKS, PAC, WPAD), worded as `hoplens doctor` words a Mac's
  (`system HTTP proxy 10.0.0.1:3128`, `system proxy auto-config (PAC) …`)
  and passed to the core's JSON header. It is a fact under This device and
  a change in the comparison; the app's own connections do not go through
  it (the core opens plain sockets), as the CLI's do not.
- **No hosts file or machine name**: the desktop's extras. The JSON has
  `host_name` null; `os` is "Android 15", "iOS 27.1".
- **HTTPS interception.** An app cannot read the phone's own trust store
  (`hoplens-tls` without `system-trust`), but since v0.72 it asks the
  phone's own certificate check (`Options::trust`, see
  [tls.md](tls.md#in-the-app)): a CA a profile installed is then known, as
  on a desktop. Where that check is missing (Android before
  `PlatformTrust.init` worked), a certificate the public web does not trust
  is a warning ("whether this device trusts it cannot be read here"), not a
  failure; the same on the host's TLS port. Known antivirus and proxy CAs
  are still named.

**Save as when it worked** keeps this run on the phone, one per network
since v0.73, as one `--save` file per name. An app cannot read the
Wi-Fi's name without the location permission, so a network is the kind of
connection and the provider ("Wi-Fi · KAZTELECOM-AS", from the same probe
History uses) together with the router's address; saving again on that
network replaces its run, ten at most (the oldest saved goes). A later
check is compared with — in this order — that network's run with the same
router, that network's, one with the same router on the same kind of
connection, one with the same router, one on the same kind of connection,
the newest. The comparison is `hoplens_doctor::baseline`, the same as
`--compare`; its header names the run and **Change** opens **Saved runs**,
where each run opens as its report (verdict, layers, what the device had)
to compare with or forget. The single run of v0.69–v0.72 becomes the first
of the list.

**A run from a computer.** `hoplens doctor --save FILE` writes the same
`hoplens-doctor/1`, so Saved runs › **Open a file** (the system's file
picker: the Storage Access Framework on Android, the document picker on
iOS — no storage permission; 256 KB at most) or **Paste a run** opens one:
send the file by AirDrop, a messenger or a cloud drive, or copy its text.
Since v0.76 the file also opens straight from another app: **Open in
HopLens** (AirDrop, Files, a file manager or a messenger's share sheet —
an iOS document type for `public.json` and Android `VIEW` / `SEND`
intents for `application/json`, read once on the device, 256 KB at
most) keeps it the same way and shows its report over Overview; the same
file opened again replaces its run. It is read back by `doctor_open` in the bridge (the same check as the
comparison, then the report the screen shows) and kept under **From a
computer**: readable on the phone, and compared with only when chosen
(**Compare with this check**) — a Mac's interfaces always differ from a
phone's.

## Not yet

In the backlog ([ROADMAP.md](../ROADMAP.md)):
which proxy a PAC file picks for an address.
