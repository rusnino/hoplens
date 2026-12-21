# Store listing (draft)

Shared by Google Play and the App Store. Limits are noted per field.

## App name

- Google Play title (≤ 30): **HopLens: Ping & Traceroute**
- App Store name (≤ 30): **HopLens: Ping & Traceroute**
- App Store subtitle (≤ 30): **Network diagnostics toolkit**

## Short description — Google Play (≤ 80)

Ping, traceroute, LAN and port scan, MTU, iperf3, DNS and WHOIS. Open source.

## Full description (≤ 4000)

HopLens is a free, open-source network diagnostics toolkit for engineers,
admins and anyone curious about how their traffic travels.

NETWORK DOCTOR
• Why it does not work: every layer checked, the cause named and what to
  do about it
• What changed since it worked on this network

PING
• One probe per second with live loss, min/avg/max, jitter, standard
  deviation and p95
• Latency chart with lost probes highlighted

TRACEROUTE
• Every hop on the path, discovered live
• Single path (Paris traceroute) or all paths through load balancers
• Parallel probes per hop, so silent routers cost one timeout, not three
• Router names (reverse DNS) and the network (ASN) that owns each hop

PATH MONITOR
• Every hop of a path watched continuously, as in mtr or PingPlotter
• Loss and latency per hop over time; route changes marked
• Pause and resume; follows one path through load balancers

PATH MTU
• The largest packet that reaches a host unfragmented, to the byte
• The router that reported the limit, the TCP MSS and the likely cause
  (PPPoE, WireGuard, tunnels); warns about MTU black holes

LAN SCAN
• The devices on your Wi-Fi network or VPN, also those that ignore ping
• Names from your router, from Windows machines and from what devices
  announce (AirPlay, printers, Home Assistant…), open service ports and a
  hint of what each device is (router, printer, iPhone, NAS…)

BANDWIDTH
• Download and upload speed against about 145 free public iperf3 servers
  worldwide, your own iperf3 server or an xfr server
• TCP or UDP, up to 8 parallel streams; RTT, loss and jitter

PORT SCAN
• Open TCP ports of a host with the service and its banner
• Web and TLS ports say what they are: the server and its certificate
• Common ports, 1–1024 or your own list; gentle rate limits
• Scan only networks and hosts you own or may test

TLS CHECK
• The certificate a server sends, how long it is valid and who issued it
• Whether the public web and this phone trust it, and HTTPS
  interception by an antivirus or a proxy
• Mail, LDAP, FTP and PostgreSQL ports through STARTTLS

SMALL TOOLS
• Subnet calculator for IPv4 and IPv6

DNS / WHOIS / ASN
• A, AAAA, CNAME, MX, NS, TXT, PTR, SOA, CAA and SRV records
• Origin AS, prefix and holder of any public IP
• WHOIS for domains, IP addresses and AS numbers, following referrals from
  IANA to the registry
• Ask public DNS, your network's own servers (where public DNS is blocked)
  or any server you choose; follow a record to its addresses or owner in a tap

NETWORK INFO
• Behind NAT, carrier-grade NAT or a public address? Does IPv6 work? In a
  sentence
• Your public IPv4 and IPv6 address and the network they belong to
• Your first-hop router
• Local interfaces and addresses, labelled private, carrier NAT, global…

HISTORY
• Every finished run kept on your device, with the network it ran on
• Two runs of the same target side by side: where the path changed and
  what got slower
• Favourite targets, named and in your order

KEEPS RUNNING
• Start a ping, a trace or a monitor and look at something else: it keeps
  measuring and stays in sight
• HopLens tells you when a measurement ends
• The screen stays on while ping, monitor and speed tests run

ON A TABLET
• Navigation at the side and the list beside what you opened
• A workspace: up to four hosts pinged side by side, each with its graph
• A dashboard of what is measuring, with live charts

SHARE
• Any result or comparison as mtr-style text, an image or a JSON file —
  ready for your provider's support
• Report a problem: the bug form on GitHub, with the version and device
  filled in

ACCESSIBILITY
• Large text up to 200 %, charts described in words for VoiceOver and
  TalkBack

PRIVACY
No accounts, no ads, no analytics, no tracking. Results stay on your device.
The source code is public under the MIT / Apache-2.0 licenses:
https://github.com/rusnino/hoplens

Works without root or special permissions.

Google Play only: under SMALL TOOLS, after the subnet calculator, add
`• Wake-on-LAN for the computers on your network` (iOS lets apps send it
only with Apple's multicast entitlement, so the App Store text leaves it
out — [scanning.md](../scanning.md#wake-on-lan)). Play's text is then about
3,980 characters.

## Keywords — App Store (≤ 100, comma-separated)

ping,traceroute,dns,whois,asn,network,ip,latency,mtr,port scan,lan,mtu,bgp,ssl,tls,iperf3,speed

## Category

- Google Play: Tools
- App Store: Utilities (secondary: Developer Tools)

## Links

- Privacy policy: https://github.com/rusnino/hoplens/blob/main/docs/privacy.md
  (App Store Connect › App Privacy › Privacy Policy URL; Play Console › Policy
  › App content › Privacy policy). The app links to it from About.
- Source / support: https://github.com/rusnino/hoplens

## Questionnaires

Answers for the store forms; see [compliance.md](compliance.md) for why.

- **App Privacy (App Store)**: Data Not Collected. **Data safety (Play)**: no
  data collected or shared — details in [data-safety.md](data-safety.md).
- **Age rating**: none of the content descriptors apply (no user-generated
  content, chat, web browsing, gambling, purchases or location sharing) →
  4+ (App Store, 2026 questionnaire) / IARC "Everyone" (Play).
- **Export compliance (App Store)**: proprietary algorithms — No; standard
  algorithms instead of, or in addition to, Apple's — Yes (TLS 1.3 / QUIC,
  ChaCha20-Poly1305 in bandwidth tests). France: see compliance.md.
- **Play Console**: trader status (EEA / UK, required from February 2027) —
  most likely non-trader for a free app with no monetisation run as a
  hobby, but it is the developer's own legal call; ads — No; target
  audience — 18+, not designed for children.

## Graphics

- Icon: `app/assets/icon/icon.png` (1024×1024; Play needs 512×512 — render
  `icon.svg` at 512). iOS 18 and later also get the Home Screen's dark and
  tinted appearances (since v0.41): `dark.svg` has no background (iOS draws
  its own) with the lens in a brighter teal, `tinted.svg` is grayscale,
  which iOS colours by lightness. Android has its themed monochrome layer
  (`monochrome.svg`). Rendering and `flutter_launcher_icons`: the comment
  above its settings in `app/pubspec.yaml`.
- Liquid Glass (iOS 26 and later, since v0.79):
  `app/ios/Runner/AppIcon.icon`, an Icon Composer file written by hand from
  the same geometry — `icon.json` and three SVG layers in `Assets/` on the
  1024 canvas: `lens.svg` (the handle and ring) in the back group,
  `path.svg` and `hop.svg` (the amber target) in the front one, glass on
  each, and the brand teal (#00897B) as the background's automatic
  gradient. iOS adds the specular edges, the depth between the groups and
  the dark, tinted and clear looks. It sits in the Runner target's
  resources (`folder.iconcomposer.icon` in `project.pbxproj`) under the
  asset catalog's name, AppIcon; `ASSETCATALOG_OTHER_FLAGS =
  --enable-icon-stack-fallback-generation=disabled` keeps the asset
  catalog's flat icons (above) for iOS 15 to 18 instead of a flattened
  glass one. To edit it, open the file in Icon Composer (Xcode › Open
  Developer Tool) on a Mac; a changed glyph means changing `glyph.svg` and
  these layers together. CI's iOS build checks that Assets.car holds both under
  AppIcon — the glass icon as IconImageStacks, the flat one as MultiSized
  Images (Xcode 26.6 compiles them so).
- Screenshots: `docs/screenshots/ios/*.png` for the App Store and
  `docs/screenshots/android/*.png` for Google Play (780×1688) are rendered from the
  real widgets with simulated data. Tablets (HopLens supports iPad, so App
  Store Connect asks for 13" iPad screenshots; Play shows tablet ones to
  tablets): `docs/screenshots/store/ipad-13/*.png` (2752×2064, a 13" iPad
  on its side) and `docs/screenshots/store/android-tablet-10/*.png`
  (2560×1600) — Overview with the sidebar or the rail, a target's All paths
  graph, Traceroute beside the Tools list, a run beside History. Rendered
  by `cd app && flutter test screenshots --update-goldens --plain-name
  store`. Before submission, replace with captures
  from a real device, which the stores expect to reflect actual use.
- Play feature graphic (1024×500): not made yet.

## Content rating

No user-generated content, no ads, no in-app purchases, no location, no
personal data — expected rating: Everyone / 4+.
