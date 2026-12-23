# LAN scan and port scan

Both run inside the app sandbox on iOS and Android: no raw sockets, no root,
no ARP table. Code: `core/scan` (with the ICMP sweep in `core/probe/src/sweep.rs`
and names in `core/lookup/src/system.rs`); bridge: `app/rust/src/api/scan.rs`.

## LAN scan

Which network: the IPv4 subnets with a private address (RFC 1918) on Wi-Fi,
Ethernet and hotspot interfaces (`en0`/`wlan*` Wi-Fi, `en1+`/`eth*` Ethernet,
`bridge*`/`ap*`/`swlan*` hotspot), then, since v0.39, a VPN's own subnet
(`utun*` on iOS, `tun*` for Android's VpnService, `wg*` WireGuard, `wt*`
NetBird, `tailscale*`, `ppp*`) when its address is private or in
100.64.0.0/10, which NetBird and Tailscale use. Cellular (`pdp_ip*`,
`rmnet*`, …) and IPv6 networks are left out: a carrier's address space is
not "your network" (100.64.0.0/10 on a cellular or Wi-Fi interface is the
carrier's NAT), and an IPv6 /64 cannot be swept (on Android the scan asks
its [IPv6 neighbours](#ipv6-neighbours) instead).

A subnet larger than a /24 is scanned in the /24 around the device (254
addresses) unless the user picks the wider range under the network list
(since v0.39): the /22 around the device (1022 addresses), or the whole
/23. That takes about half a minute — the ping rounds 2 s each, TCP on a
thousand silent addresses most of the rest. The bridge accepts at most a
/22. A VPN's peers are often spread over a /16 or more (NetBird, Tailscale),
so a scan finds those in its range only; the screen says so.

Four phases, reported as the scan goes:

1. **Ping** — one ICMP datagram socket sends an Echo Request to every
   address, 2 ms apart, then waits a second; a second round goes only to the
   silent addresses. Replies count when their sequence number and source both
   match. The socket has no `IP_RECVERR` on Linux / Android, so the "host
   unreachable" errors the kernel raises for every address nobody answers ARP
   for are dropped instead of filling the receive buffer next to the replies.
   When most sends fail outright (iOS without the Local Network permission
   refuses them all), the scan fails with that error instead of reporting an
   empty network.
2. **TCP** — addresses that ignored ping get connections to 80, 443, 22, 445
   and 62078 (web, SSH, SMB, iPhone sync). A reset ("connection refused")
   proves the device is there as much as an accepted connection: Windows
   machines and sleeping iPhones often ignore ping but answer TCP. 96
   attempts in flight, 500 ms timeout.
3. **Services** — every device found gets 16 ports checked (22, 53, 80, 443,
   445, 554, 631, 3389, 7000, 8008, 8080, 8123, 8291, 8728, 9100, 62078),
   which give a hint of what it is: 62078 an iPhone or iPad, 8291/8728 a
   MikroTik router, 8123 Home Assistant, 9100/631 a printer, 554 a camera,
   7000 an AirPlay receiver, 8008 a Google Cast device, 3389 Windows, 445 a
   computer or NAS, 53 with a web port a router. The hint is a guess.
4. **Names** — `getnameinfo` asks the system resolver, which for private
   addresses means the network's own DNS server (a router that knows its
   DHCP leases) and, on Apple platforms, multicast DNS. 16 lookups at a time,
   about 2 s each. Hop names in traceroutes use the same path for private
   addresses since v0.8 (public DNS has no names for them).
   Before that, every device found gets a **NetBIOS** Node Status request
   (RFC 1002, NBSTAT for "*") by unicast UDP to port 137, all from one
   socket, with a second for the answers (`core/scan/src/netbios.rs`, since
   v0.33). Windows machines and Samba servers answer with their name
   table: the computer name (unique, suffix 0x00; a server name, suffix
   0x20, when there is none) and the workgroup or domain (group, suffix
   0x00). The screen shows the NetBIOS name when DNS has none, with the
   workgroup, and the hint "Windows or Samba (NetBIOS)" when the ports gave
   none; JSON has both under `netbios`. An ordinary UDP datagram from an
   ephemeral port: no root, works in the app sandbox (iOS asks for Local
   Network as for the rest of the scan). Devices without NetBIOS stay
   silent or answer "port unreachable", which is ignored.

5. **Bonjour** (since v0.45) — while the probes run, the system browses
   for nine DNS-SD service types for 5 seconds (`NWBrowser` on iOS,
   `NsdManager` on Android; `lib/net/nearby.dart`, `NearbyBrowser.kt`,
   `AppDelegate.swift`), each resolved to an address:
   `_companion-link._tcp` (Apple device), `_airplay._tcp`,
   `_googlecast._tcp` (with its TXT name `fn`), `_spotify-connect._tcp`,
   `_ipp._tcp` (printer), `_hap._tcp` (HomeKit accessory),
   `_home-assistant._tcp`, `_smb._tcp` (file sharing), `_ssh._tcp`. The
   name a device announces comes first ("Living Room", "Ruslan's iPhone",
   "HP LaserJet MFP M28w"), cleaned of what is not a name (AirPlay's and
   Sonos's "MAC@" prefix, Google Cast's hex id, avahi's "[MAC address]"),
   then DNS, then NetBIOS. Its kinds say what it is when the ports gave no
   hint ("AirPlay, Apple device"; Apple device last, it says least), and
   choose the icon. A device that announces a service but drops ping and
   TCP (an Apple TV asleep) is listed too, "found by Bonjour"; answers from
   outside the scanned range are left out. JSON has them under `bonjour`
   (type, name, port).
   Nine types because Android allows an app ten NSD requests at once (nine
   discoveries and one resolution at a time); iOS needs each one declared in
   `Info.plist` (`NSBonjourServices`) — `app/test/bonjour_types_test.dart`
   checks both. iOS resolves a service by opening a TCP connection to it,
   closed at once, as for Servers nearby.

The router is the first hop toward the internet (the TTL 1 probe the
Overview already uses), and "this device" is any of the device's own
addresses.

What a mobile app cannot see: MAC addresses and vendors (iOS and Android
hide the ARP table and randomise or redact hardware addresses), devices that
drop both ping and TCP and announce nothing over Bonjour, and anything
outside the scanned range.

### IPv6 neighbours

Since v0.74, on Android; since v0.84 in `hoplens lan` on macOS and Linux.
An IPv6 /64 cannot be swept, so after the IPv4 phases the scan pings the link's all-nodes group, `ff02::1`, on the
interface of the scanned network (`hoplens_probe::all_nodes_v6`: an
ordinary ICMPv6 ping socket with `IPV6_MULTICAST_IF`, hop limit 1, no
loopback of its own request; two Echo Requests 300 ms apart, then 1.5 s for
the answers) — once from the link-local address and once from one address
of every global or unique-local /64 of the interface, because a neighbour
answers from an address of the same scope as the request's source. Who
answers is a neighbour (`hoplens_scan::ipv6_neighbours`), grouped and
labelled without the neighbour table, which Android closes to apps:

- addresses with the same interface identifier (the low 64 bits) are one
  device — EUI-64 addresses and stable identifiers; a privacy address
  stands alone;
- an EUI-64 identifier (`…ff:fe…`) carries the MAC, shown as such;
- a global or unique-local address is looked up in the network's DNS like
  the IPv4 devices, and a name both have matches the IPv6 neighbour to its
  IPv4 device ("also 192.168.1.10" there, "also IPv6" on the device), as
  does a name equal to a device's NetBIOS name (`match_ipv4`).

The list is the **IPv6** section under the devices; a global or
unique-local address opens as a target, a link-local one (fe80::) only
works with an interface zone (`%wlan0`), which the tools do not take. The
share has the neighbours as table rows and `ipv6_neighbours` in the JSON.

Not on iOS: iOS sends multicast only with Apple's
`com.apple.developer.networking.multicast` entitlement (as Wake-on-LAN,
below). Devices that drop multicast pings (some phones) are not found, and
a device without a name in the network's DNS is not matched to its IPv4
address. Tested in `core/scan/tests/netns.rs` against the jumbo LAN of the
netns topology.

On a /24 with a few devices a scan takes about 10 seconds: the ping rounds
3 s, TCP on the silent addresses most of the rest (each costs its timeout,
since nobody answers ARP for it).

### In the CLI

`hoplens lan` (since v0.84) runs the same scan on a desktop: the first
Wi-Fi or Ethernet network of the computer (`lan_candidates`, a VPN's when
there is no other), `-i en0` for an interface's, `--wide` for the /22 of a
larger subnet, or a network given (`hoplens lan 10.0.4.0/23`, at most a
/22). The router is the first hop of a TTL 1 probe toward 1.1.1.1, as the
app finds it. Then the IPv6 neighbours on the interface of that network, as
on Android (`--no-ipv6` skips them; not on Windows, which has no ping
socket for a multicast ping). The phases are written on stderr while they
run; `--json` writes the app's fields (`hoplens-lan/1`). A run in the
sandbox the CLI is developed in (its interface has no IPv6):

```text
$ hoplens lan 192.0.2.0/24
Scanning 192.0.2.0/24 on eth0: 254 addresses
Router: 192.0.2.1
Address                    Name  Looks like  Ping ms  Open ports
192.0.2.1 (router)                               0.2
192.0.2.2 (this computer)                        0.0
2 devices on 192.0.2.0/24
IPv6 neighbours: eth0 has no IPv6 address
```

The MCP tool `lan_scan` runs it for an agent ([mcp.md](mcp.md)). Not in
the CLI: the Bonjour names and kinds the app adds on Android and iOS.

## Port scan

A TCP connect scan: `connect()` per port. Accepted = **open**, reset =
**closed** (the host is up, nothing listens), no answer in time =
**no answer** (filtered by a firewall, or the host is down), an immediate
local error = **unreachable** (no route, ARP failed, or refused by the
system). Open ports show the service usually found there and, when the
service speaks first (SSH, FTP, SMTP, POP3, IMAP, MySQL…), the first
readable line it sent, read for 600 ms. Nothing is sent to the service
during the scan. Once it is done (since v0.67), the open web and TLS ports
are asked what they are: `GET /` on an HTTP port for the status and the
`Server` header, a TLS check on a TLS port for the certificate and its
verdict — [tls.md](tls.md#in-the-app). The scan's notice covers it: the
host is one the user chose to scan. `hoplens ports` asks them too since
v0.84, the answer in the table's last column and as `http` and `tls` in the
JSON (`--no-answers` skips it):

```text
$ hoplens ports 127.0.0.1 -p 22,8080,8443
Scanning 3 TCP ports of 127.0.0.1
 Port  State        Service                ms  Banner, answer
 8080  open         HTTP (alternate)      0.0  HTTP 200 · SimpleHTTP/0.6 Python/3.13.18
 8443  open         HTTPS (alternate)      0.0  HTTP 200 · not trusted · lab.test · HopLens Lab CA · 29 days left
2 open, 1 closed, 0 filtered, 0 unreachable of 3 ports
```

(`python3 -m http.server 8080` and `openssl s_server -www` with a lab CA's
certificate.)

Limits, so a scan stays gentle on the target and within the app's file
descriptors: at most 4096 ports per scan, 64 attempts in flight, 250 new
connections a second, a 1 s timeout (500 ms on the local network). Port
sets: **Common** (about 100 services, from the IANA registry and practice,
including MikroTik Winbox / API, Cisco Smart Install, NETCONF and BGP),
**1–1024**, or **Custom** (`22, 80, 443, 8000-8100`).

The open-file limit is raised toward its hard limit before a scan (iOS
starts apps at 256).

## Wake-on-LAN

Since v0.68 (Android). A sleeping computer keeps its network adapter
listening for a **magic packet**: six bytes of `FF`, then its MAC address
sixteen times (`hoplens_scan::magic_packet`; a six-byte SecureOn password
can follow, which the app does not offer). The computer has no IP address
that answers ARP while it sleeps, so `hoplens_scan::wake` sends the packet
over an ordinary UDP socket with `SO_BROADCAST` to `255.255.255.255` and to
the directed broadcast of every IPv4 network the device is on (a /24's
`.255`; not /31 or /32, not link-local), three times each, to port 9 or 7.
**Send to** replaces those with one address: a router that forwards the
port to its LAN's broadcast wakes a computer from outside. With the
computer's own address, the app then pings it every 2 s for 2 minutes and
says when it answers.

The MAC is read in the usual spellings (`00:1a:2b:3c:4d:5e`,
`00-1A-2B-3C-4D-5E`, `001a.2b3c.4d5e`, `001a2b3c4d5e`); a multicast address
(odd first byte) is refused.

`hoplens wake <mac>` (since v0.84) sends the same packets from a desktop:
`--to` for one address instead of the broadcasts, `-p 7` for the other
port, `--password` for an adapter's SecureOn password (six bytes, written
like a MAC address). It does not wait for the computer: a ping afterwards
says when it is up.

```text
$ hoplens wake 00:1a:2b:3c:4d:5e
Magic packet for 00:1a:2b:3c:4d:5e sent 3 times to 255.255.255.255, 192.0.2.255 (UDP port 9).
Nothing answers it: the computer wakes in a few seconds if its adapter has Wake-on-LAN on (BIOS / UEFI and the driver's power settings) and it is asleep, not off at the switch.
``` Saved computers (name, MAC, address, where to
send, port) stay on the phone ([privacy.md](privacy.md)).

**Not on iOS.** iOS lets an app send broadcast or multicast traffic only
with Apple's `com.apple.developer.networking.multicast` entitlement, which
the developer account asks Apple for (a form with the reason); without it
the send fails with "No route to host". The tool is left out of the Tools
list on iOS until the app has it (backlog). The LAN scan's IPv6 all-nodes
ping ([IPv6 neighbours](#ipv6-neighbours)) waits for the same entitlement.

**Android** needs no permission beyond `INTERNET` (targeting API 36; API 37
brings `ACCESS_LOCAL_NETWORK`, see Platform notes). Android cannot read the
neighbour (ARP) table since Android 10, so the LAN scan cannot fill in a
device's MAC address: it is typed, or pasted from the router's client list.

## Notice

Before the first scan (LAN or port) the app asks the user to scan only
networks and hosts they own or may test; the answer is remembered. Every
scan screen repeats the reminder under its controls, and a port scan never
starts by itself (the Ports tab waits for Scan).

## Tests

- Unit tests: port lists and parsing, banners, device hints, subnet ranges
  (the wider one included), interface selection (VPNs after the local
  networks, a carrier's 100.64.0.0/10 left out), loopback scans; which open
  ports are asked what they are, a local web server's `Server`, plain HTTP
  on an HTTPS port, a silent port (`core/scan/src/web.rs`).
- netns (`core/scan/tests/netns.rs`, Linux, CI): r1 holds a second address
  on the client's subnet that ignores ping but resets TCP (nftables), the
  server drops TCP port 81; the LAN scan must find the quiet address by TCP
  and a listener on the client, the port scan must tell open (with banner),
  closed and filtered apart; a /22 scan (10.99.0.0/22) must find the
  routers' links and the server beyond the client's /24 too, within 90 s.
  A NetBIOS stand-in on the client's port 137
  answers Node Status; the scan must read its name and workgroup, and none
  for r1.
- Device tests on emulators and the simulator: a loopback LAN scan and a
  port scan of a local listener through the real core.
- Wake-on-LAN (`wol.rs`): MAC spellings and refusals, the packet's bytes
  with and without a password, directed broadcasts per prefix, and a packet
  sent to a UDP listener on loopback arriving three times as built.

## Platform notes

- **iOS**: the first packet to the local network makes iOS ask for the Local
  Network permission (HopLens explains it first). Packets sent while the
  question is open fail, so the very first scan can end with "Local Network
  access is off"; scanning again after allowing works.
- **Android 17**: apps targeting API 37 need the `ACCESS_LOCAL_NETWORK`
  runtime permission (in the Nearby devices group) for any traffic to the
  local network: blocked UDP sends fail with `EPERM`, blocked TCP connects
  time out. HopLens targets API 36 (Flutter 3.50's default), where apps
  with `INTERNET` keep implicit access, and Google asks apps not to declare
  or request the permission before they target 37
  ([guide](https://developer.android.com/privacy-and-security/local-network-permission)).
  So the work waits for the move to 37: declare it, ask before the first
  local-network probe (with the explanation the iOS question already has),
  name the `EPERM` / timeout in errors as on iOS, and add an API 37
  emulator to the device tests (backlog).
