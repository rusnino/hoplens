import 'net_engine.dart';
import 'path_verdict.dart';

/// What an interface is, from its name: names differ by platform and vendor
/// (iOS `en0` / `pdp_ip0`, Android `wlan0` / `rmnet_data0` / `ccmni0`).
enum InterfaceKind {
  wifi('Wi-Fi'),
  mobile('Mobile data'),
  ethernet('Ethernet'),
  hotspot('Hotspot'),
  vpn('VPN or tunnel'),
  usb('USB tethering'),
  peer('Wi-Fi peer-to-peer'),
  loopback('Loopback'),
  other('Other');

  const InterfaceKind(this.label);

  final String label;
}

InterfaceKind interfaceKind(String name) {
  final n = name.toLowerCase();
  bool p(String prefix) => n.startsWith(prefix);
  if (n == 'en0' || p('wlan') || p('wlp') || p('wifi')) {
    return InterfaceKind.wifi;
  }
  if (p('pdp_ip') ||
      p('rmnet') ||
      p('rev_rmnet') ||
      p('v4-') ||
      p('ccmni') ||
      p('clat') ||
      p('wwan') ||
      p('seth_')) {
    return InterfaceKind.mobile;
  }
  if (p('swlan') ||
      p('softap') ||
      p('bridge') ||
      RegExp(r'^ap\d').hasMatch(n)) {
    return InterfaceKind.hotspot;
  }
  if (p('utun') || p('tun') || p('ipsec') || p('ppp') || p('wg') || p('tap')) {
    return InterfaceKind.vpn;
  }
  if (p('rndis') || p('usb') || p('ncm')) return InterfaceKind.usb;
  if (p('awdl') || p('llw') || p('p2p')) return InterfaceKind.peer;
  if (p('eth') || p('en')) return InterfaceKind.ethernet;
  if (p('lo')) return InterfaceKind.loopback;
  return InterfaceKind.other;
}

/// 100.64.0.0/10 (RFC 6598): addresses operators use behind their NAT.
bool isCarrierNat(String ip) {
  final o = _octets(ip);
  return o != null && o[0] == 100 && o[1] >= 64 && o[1] < 128;
}

/// RFC 1918 private IPv4.
bool isPrivateIpv4(String ip) {
  final o = _octets(ip);
  if (o == null) return false;
  return o[0] == 10 ||
      (o[0] == 172 && o[1] >= 16 && o[1] < 32) ||
      (o[0] == 192 && o[1] == 168);
}

List<int>? _octets(String ip) {
  final parts = ip.split('.');
  if (parts.length != 4) return null;
  final o = parts.map(int.tryParse).toList();
  if (o.any((v) => v == null || v < 0 || v > 255)) return null;
  return o.cast<int>();
}

bool _inSubnet(String ip, IfAddress a) {
  final x = _octets(ip), y = _octets(a.ip);
  if (x == null || y == null || a.prefixLen <= 0 || a.prefixLen > 32) {
    return false;
  }
  int n(List<int> o) => (o[0] << 24) | (o[1] << 16) | (o[2] << 8) | o[3];
  final mask = (0xffffffff << (32 - a.prefixLen)) & 0xffffffff;
  return n(x) & mask == n(y) & mask;
}

/// The IPv4 address traffic most likely leaves from: the one whose subnet
/// holds the first hop, else Wi-Fi or Ethernet, else mobile data.
({NetInterface iface, IfAddress address})? activeIpv4(
  List<NetInterface> ifaces, {
  String? firstHop,
}) {
  final candidates = [
    for (final i in ifaces)
      if (i.up && !i.loopback)
        for (final a in i.addresses)
          if (!a.isIpv6 && !a.ip.startsWith('169.254.')) (iface: i, address: a),
  ];
  if (candidates.isEmpty) return null;
  if (firstHop != null) {
    for (final c in candidates) {
      if (_inSubnet(firstHop, c.address)) return c;
    }
  }
  int rank(NetInterface i) => switch (interfaceKind(i.name)) {
    InterfaceKind.wifi || InterfaceKind.ethernet => 0,
    InterfaceKind.mobile => 1,
    _ => 2,
  };
  return (candidates..sort((a, b) => rank(a.iface) - rank(b.iface))).first;
}

/// IPv4: is there NAT, and whose? IPv6: does it work? In plain words, from
/// the public addresses, the interfaces and the first two hops toward
/// 1.1.1.1 (the router and what lies past it).
({PathVerdict ipv4, PathVerdict ipv6}) judgeNetwork({
  required PublicIp? v4,
  required PublicIp? v6,
  required List<NetInterface> interfaces,
  String? hop1,
  String? hop2,
}) {
  final globalV6 = [
    for (final i in interfaces)
      if (i.up && !i.loopback)
        for (final a in i.addresses)
          if (a.isIpv6 && a.scope == 'global') a.ip,
  ];

  final PathVerdict ipv6;
  if (v6 != null) {
    ipv6 = PathVerdict(
      severity: Severity.good,
      headline: 'IPv6 works',
      detail: globalV6.isEmpty
          ? 'Sites that support IPv6 are reached over it.'
          : 'Sites that support IPv6 are reached over it, and this phone has '
                'its own global address — no NAT on IPv6.',
    );
  } else {
    ipv6 = const PathVerdict(
      severity: Severity.info,
      headline: 'No IPv6 on this network',
      detail:
          'Everything goes over IPv4. Most sites still work; ask your '
          'provider or enable IPv6 on your router if you need it.',
    );
  }

  final PathVerdict ipv4;
  final active = activeIpv4(interfaces, firstHop: hop1);
  if (v4 == null) {
    ipv4 = v6 != null
        ? const PathVerdict(
            severity: Severity.info,
            headline: 'IPv6-only network',
            detail:
                'There is no IPv4 address; IPv4 sites are reached through '
                'the network’s NAT64 translator.',
          )
        : const PathVerdict(
            severity: Severity.problem,
            headline: 'No internet connection found',
            detail:
                'The public address could not be detected over IPv4 or '
                'IPv6. Check Wi-Fi or mobile data.',
          );
  } else if (active != null && active.address.ip == v4.ip) {
    ipv4 = const PathVerdict(
      severity: Severity.good,
      headline: 'Public IPv4, no NAT',
      detail:
          'This phone has the public address itself, so others can reach it '
          'directly — only its firewall stands in between.',
    );
  } else if (active != null &&
      (isCarrierNat(active.address.ip) ||
          (interfaceKind(active.iface.name) == InterfaceKind.mobile &&
              isPrivateIpv4(active.address.ip)) ||
          (hop1 != null && isCarrierNat(hop1)))) {
    ipv4 = PathVerdict(
      severity: Severity.warning,
      headline: 'Carrier-grade NAT (CGNAT)',
      detail:
          'Your operator shares the public address ${v4.ip} among many '
          'customers. Incoming connections — port forwarding, hosting, some '
          'games and calls — will not work over IPv4.',
    );
  } else if (hop2 != null && isCarrierNat(hop2)) {
    ipv4 = PathVerdict(
      severity: Severity.warning,
      headline: 'Carrier-grade NAT behind your router',
      detail:
          'The hop past your router ($hop2) is in the carrier NAT range, so '
          'your provider shares ${v4.ip} among many customers. Port '
          'forwarding on your router will not help.',
    );
  } else if (hop2 != null && isPrivateIpv4(hop2)) {
    ipv4 = PathVerdict(
      severity: Severity.info,
      headline: 'Behind NAT, possibly twice',
      detail:
          'The hop past your router ($hop2) has a private address. Your '
          'provider may put its own NAT in front of ${v4.ip}; if port '
          'forwarding does not work, ask whether you are behind CGNAT.',
    );
  } else {
    ipv4 = PathVerdict(
      severity: Severity.good,
      headline: 'Behind your router’s NAT',
      detail:
          'The usual home and office setup: devices here share ${v4.ip}. '
          'Port forwarding on the router lets others reach a device.',
    );
  }
  return (ipv4: ipv4, ipv6: ipv6);
}
