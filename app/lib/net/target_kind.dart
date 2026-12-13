/// What the Overview search field holds, shown under it as the user types.
enum TargetKind {
  empty,
  ipv4,
  ipv6,
  host,
  asn,

  /// "router" / "gateway": the first hop.
  router,

  /// "my ip" / "me": this network's public address.
  myIp,
  invalid,
}

/// The kind of [text] and the target to open: a host taken out of a pasted
/// link ("https://example.com/path" → example.com), an AS number upper-cased,
/// otherwise the trimmed text.
({TargetKind kind, String target}) classifyTarget(String text) {
  var q = text.trim();
  if (q.isEmpty) return (kind: TargetKind.empty, target: '');
  final lower = q.toLowerCase();
  if (const {'router', 'gateway'}.contains(lower)) {
    return (kind: TargetKind.router, target: lower);
  }
  if (const {'my ip', 'myip', 'my public ip', 'me'}.contains(lower)) {
    return (kind: TargetKind.myIp, target: lower);
  }
  final asn = RegExp(r'^as(\d{1,10})$').firstMatch(lower);
  if (asn != null) {
    final n = int.parse(asn.group(1)!);
    return n == 0 || n > 0xffffffff
        ? (kind: TargetKind.invalid, target: q)
        : (kind: TargetKind.asn, target: 'AS$n');
  }
  if (q.contains('://')) {
    final host = Uri.tryParse(q)?.host ?? '';
    if (host.isEmpty) return (kind: TargetKind.invalid, target: q);
    q = host;
  }
  // "[2001:db8::1]" from a link or a habit of typing brackets.
  if (q.startsWith('[') && q.endsWith(']')) q = q.substring(1, q.length - 1);
  if (_isIpv4(q)) return (kind: TargetKind.ipv4, target: q);
  if (q.contains(':')) {
    return _isIpv6(q)
        ? (kind: TargetKind.ipv6, target: q)
        : (kind: TargetKind.invalid, target: q);
  }
  return _isHostName(q)
      ? (kind: TargetKind.host, target: q)
      : (kind: TargetKind.invalid, target: q);
}

bool _isIpv4(String s) {
  if (!RegExp(r'^\d{1,3}(\.\d{1,3}){3}$').hasMatch(s)) return false;
  return s.split('.').every((p) => int.parse(p) <= 255);
}

bool _isIpv6(String s) {
  // A zone ("fe80::1%wlan0") is fine for the address itself.
  final address = s.split('%').first;
  try {
    Uri.parseIPv6Address(address);
    return true;
  } on FormatException {
    return false;
  }
}

/// RFC 1123 names, with underscores (seen in real DNS), letters of any
/// script (internationalised names) and a trailing dot.
bool _isHostName(String s) {
  final name = s.endsWith('.') ? s.substring(0, s.length - 1) : s;
  if (name.isEmpty || name.length > 253) return false;
  // All digits and dots, but not an IPv4 address: a typo, not a name.
  if (RegExp(r'^[\d.]+$').hasMatch(name)) return false;
  final label = RegExp(
    r'^[\p{L}\p{N}_]([\p{L}\p{N}\p{M}_-]{0,61}[\p{L}\p{N}\p{M}_])?$',
    unicode: true,
  );
  return name.split('.').every(label.hasMatch);
}
