/// IPv4 and IPv6 subnet arithmetic for the subnet calculator: what a
/// prefix holds, its first and last addresses, the kind of address, the
/// reverse-DNS zone and the subnets it splits into. Pure calculation, no
/// network: it lives in Dart, beside the screen that shows it.
library;

/// A parsed `address/prefix` (or `address mask`).
class Subnet {
  Subnet._(this.v6, this.address, this.prefix);

  /// Bits in an address: 32 or 128.
  int get bits => v6 ? 128 : 32;

  final bool v6;

  /// The address as typed, as a number.
  final BigInt address;

  /// Prefix length, 0–32 or 0–128.
  final int prefix;

  static final _one = BigInt.one;

  BigInt get _all => (_one << bits) - _one;
  BigInt get mask => _all ^ ((_one << (bits - prefix)) - _one);
  BigInt get network => address & mask;
  BigInt get last => network | (_all ^ mask);

  /// Addresses in the prefix: 2^(bits − prefix).
  BigInt get size => _one << (bits - prefix);

  /// Parses `192.168.1.10/24`, `192.168.1.10 255.255.255.0`,
  /// `192.168.1.10/255.255.255.0`, `2001:db8::1/64` (an IPv6 zone such as
  /// `%en0` is dropped). Throws [FormatException] with a sentence to show.
  static Subnet parse(String text) {
    final t = text.trim();
    if (t.isEmpty) {
      throw const FormatException('Enter an address with its prefix');
    }
    final parts = t.split(RegExp(r'\s*/\s*|\s+'));
    if (parts.length != 2 || parts[1].isEmpty) {
      throw FormatException(
        t.contains(':')
            ? 'Add the prefix length: $t/64'
            : 'Add the prefix length or the mask: $t/24',
      );
    }
    final addr = parts[0].split('%').first;
    final v6 = addr.contains(':');
    final BigInt ip;
    try {
      ip = v6
          ? _bytes(Uri.parseIPv6Address(addr))
          : _bytes(Uri.parseIPv4Address(addr));
    } on FormatException {
      throw FormatException('$addr is not an IP${v6 ? 'v6' : 'v4'} address');
    }
    final bits = v6 ? 128 : 32;
    final p = parts[1];
    int? prefix = int.tryParse(p);
    if (prefix == null && !v6 && p.contains('.')) {
      prefix = _maskPrefix(p);
    }
    if (prefix == null || prefix < 0 || prefix > bits) {
      throw FormatException(
        '$p is not a prefix length (0–$bits)'
        '${v6 ? '' : ' or a mask such as 255.255.255.0'}',
      );
    }
    return Subnet._(v6, ip, prefix);
  }

  /// 255.255.240.0 → 20; throws for a mask whose ones are not contiguous.
  static int? _maskPrefix(String mask) {
    final BigInt m;
    try {
      m = _bytes(Uri.parseIPv4Address(mask));
    } on FormatException {
      return null;
    }
    final s = m.toRadixString(2).padLeft(32, '0');
    final ones = s.contains('0') ? s.indexOf('0') : 32;
    if (s.substring(ones).contains('1')) {
      throw FormatException(
        '$mask is not a netmask: its ones are not contiguous',
      );
    }
    return ones;
  }

  static BigInt _bytes(List<int> bytes) =>
      bytes.fold(BigInt.zero, (n, b) => (n << 8) | BigInt.from(b));

  /// The address in the usual notation (IPv6 compressed, RFC 5952).
  String format(BigInt n) => v6 ? _formatV6(n) : _formatV4(n);

  static String _formatV4(BigInt n) =>
      [for (var i = 3; i >= 0; i--) ((n >> (i * 8)) & BigInt.from(255)).toInt()]
          .join('.');

  static String _formatV6(BigInt n) {
    final groups = [
      for (var i = 7; i >= 0; i--)
        ((n >> (i * 16)) & BigInt.from(0xffff)).toInt(),
    ];
    // The longest run of two or more zero groups becomes "::".
    var best = -1, bestLen = 1;
    for (var i = 0; i < 8;) {
      if (groups[i] != 0) {
        i++;
        continue;
      }
      var j = i;
      while (j < 8 && groups[j] == 0) {
        j++;
      }
      if (j - i > bestLen) {
        best = i;
        bestLen = j - i;
      }
      i = j;
    }
    String hex(Iterable<int> g) => g.map((x) => x.toRadixString(16)).join(':');
    if (best < 0) return hex(groups);
    return '${hex(groups.take(best))}::${hex(groups.skip(best + bestLen))}';
  }

  /// `2001:0db8:0000:…` — every group in four digits.
  String expanded(BigInt n) => [
    for (var i = 7; i >= 0; i--)
      ((n >> (i * 16)) & BigInt.from(0xffff))
          .toInt()
          .toRadixString(16)
          .padLeft(4, '0'),
  ].join(':');

  /// `192.168.1.0/24`.
  String get cidr => '${format(network)}/$prefix';

  /// IPv4: `11000000.10101000.00000001.00001010`.
  String binary(BigInt n) {
    final s = n.toRadixString(2).padLeft(32, '0');
    return [for (var i = 0; i < 32; i += 8) s.substring(i, i + 8)].join('.');
  }

  /// The addresses hosts can use: without the network and broadcast
  /// addresses up to /30; both of a /31 (point-to-point, RFC 3021); the one
  /// of a /32. IPv6 has no broadcast: every address.
  (BigInt first, BigInt last, BigInt count) get hosts {
    if (v6 || prefix >= 31) return (network, last, size);
    return (network + _one, last - _one, size - BigInt.two);
  }

  /// The reverse-DNS zone of the prefix, on an octet (IPv4) or nibble
  /// (IPv6) boundary: `1.168.192.in-addr.arpa`; null between boundaries.
  String? get reverseZone {
    if (!v6) {
      if (prefix % 8 != 0 || prefix == 0) return null;
      final octets = format(network).split('.').take(prefix ~/ 8);
      return '${octets.toList().reversed.join('.')}.in-addr.arpa';
    }
    if (prefix % 4 != 0 || prefix == 0) return null;
    final nibbles = network.toRadixString(16).padLeft(32, '0');
    return '${nibbles.substring(0, prefix ~/ 4).split('').reversed.join('.')}'
        '.ip6.arpa';
  }

  /// IPv6 prefixes up to /64: how many /64 networks they hold.
  BigInt? get networks64 => v6 && prefix <= 64 ? _one << (64 - prefix) : null;

  /// What kind of address the typed one is.
  String get kind => v6 ? _kindV6() : _kindV4();

  bool _in(String cidr) {
    final s = Subnet.parse(cidr);
    return s.v6 == v6 && (address & s.mask) == s.network;
  }

  String _kindV4() {
    for (final (cidr, name) in const [
      ('127.0.0.0/8', 'Loopback'),
      ('10.0.0.0/8', 'Private (RFC 1918)'),
      ('172.16.0.0/12', 'Private (RFC 1918)'),
      ('192.168.0.0/16', 'Private (RFC 1918)'),
      ('100.64.0.0/10', 'Shared by the provider: carrier-grade NAT (RFC 6598)'),
      ('169.254.0.0/16', 'Link-local: self-assigned, no DHCP answer'),
      ('192.0.2.0/24', 'Documentation (TEST-NET-1)'),
      ('198.51.100.0/24', 'Documentation (TEST-NET-2)'),
      ('203.0.113.0/24', 'Documentation (TEST-NET-3)'),
      ('198.18.0.0/15', 'Benchmarking (RFC 2544)'),
      ('224.0.0.0/4', 'Multicast'),
      ('255.255.255.255/32', 'Limited broadcast'),
      ('240.0.0.0/4', 'Reserved'),
      ('0.0.0.0/8', '“This network” (not routed)'),
    ]) {
      if (_in(cidr)) return name;
    }
    return 'Public';
  }

  String _kindV6() {
    for (final (cidr, name) in const [
      ('::1/128', 'Loopback'),
      ('::/128', 'Unspecified'),
      ('::ffff:0:0/96', 'IPv4-mapped'),
      ('64:ff9b::/96', 'NAT64 (IPv4 through IPv6)'),
      ('fe80::/10', 'Link-local'),
      ('fc00::/7', 'Unique local (private)'),
      ('ff00::/8', 'Multicast'),
      ('2001:db8::/32', 'Documentation'),
      ('3fff::/20', 'Documentation'),
      ('2002::/16', '6to4'),
      ('2001::/32', 'Teredo'),
      ('2000::/3', 'Global unicast (public)'),
    ]) {
      if (_in(cidr)) return name;
    }
    return 'Reserved';
  }

  /// The subnets of length [into] this one splits into, at most [max].
  List<Subnet> split(int into, {int max = 64}) {
    if (into <= prefix || into > bits) return const [];
    final step = _one << (bits - into);
    final n = _one << (into - prefix);
    final count = n > BigInt.from(max) ? max : n.toInt();
    return [
      for (var i = 0; i < count; i++)
        Subnet._(v6, network + step * BigInt.from(i), into),
    ];
  }

  /// 2^[n] spelled for a person: "256", "16,777,216", "2^64 (18.4 quintillion)".
  static String countText(BigInt n) {
    if (n < BigInt.from(1000000000000)) return _grouped(n);
    final exp = n.bitLength - 1;
    final exact = n == _one << exp;
    final big = [
      (BigInt.from(10).pow(36), 'undecillion'),
      (BigInt.from(10).pow(33), 'decillion'),
      (BigInt.from(10).pow(30), 'nonillion'),
      (BigInt.from(10).pow(27), 'octillion'),
      (BigInt.from(10).pow(24), 'septillion'),
      (BigInt.from(10).pow(21), 'sextillion'),
      (BigInt.from(10).pow(18), 'quintillion'),
      (BigInt.from(10).pow(15), 'quadrillion'),
      (BigInt.from(10).pow(12), 'trillion'),
    ];
    for (final (unit, name) in big) {
      if (n >= unit) {
        final v = (n * BigInt.from(10) ~/ unit).toInt() / 10;
        final words = '${v.toStringAsFixed(v < 100 ? 1 : 0)} $name';
        return exact ? '2^$exp ($words)' : words;
      }
    }
    return _grouped(n);
  }

  static String _grouped(BigInt n) {
    final s = n.toString();
    final out = StringBuffer();
    for (var i = 0; i < s.length; i++) {
      if (i > 0 && (s.length - i) % 3 == 0) out.write(',');
      out.write(s[i]);
    }
    return out.toString();
  }
}
