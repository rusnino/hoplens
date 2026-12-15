/// A server that announced itself on the local network over DNS-SD
/// (Bonjour / mDNS), such as `xfr serve` does with `_xfr._tcp`.
class NearbyServer {
  const NearbyServer({
    required this.name,
    required this.host,
    required this.port,
  });

  /// The service instance name it announced.
  final String name;

  /// Its address (IPv4 when it has one).
  final String host;
  final int port;

  /// What to type into a server field: the host, with the port unless it
  /// is the default 5201; IPv6 in brackets.
  String get address {
    if (port == 5201) return host;
    return host.contains(':') ? '[$host]:$port' : '$host:$port';
  }

  /// One entry of the platform's answer (`hoplens/net` `browse`).
  static NearbyServer? fromMap(Object? m) {
    if (m is! Map) return null;
    final name = m['name'];
    final host = m['host'];
    final port = m['port'];
    if (name is! String || host is! String || port is! int) return null;
    if (host.isEmpty || port <= 0 || port > 65535) return null;
    return NearbyServer(name: name, host: host, port: port);
  }

  @override
  bool operator ==(Object other) =>
      other is NearbyServer &&
      other.name == name &&
      other.host == host &&
      other.port == port;

  @override
  int get hashCode => Object.hash(name, host, port);
}

/// The DNS-SD service type xfr servers announce.
const xfrServiceType = '_xfr._tcp';
