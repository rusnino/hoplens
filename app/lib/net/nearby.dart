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

/// A service a device on the local network announces over DNS-SD (Bonjour /
/// mDNS): what a LAN scan names devices by (docs/scanning.md).
class LocalService {
  const LocalService({
    required this.type,
    required this.name,
    required this.host,
    required this.port,
    this.friendlyName,
  });

  /// "_airplay._tcp".
  final String type;

  /// The instance name it announced: "Living Room", "Ruslan's iPhone".
  final String name;

  /// Its address (IPv4 when it has one).
  final String host;
  final int port;

  /// A friendlier name from its TXT record: Google Cast's `fn`.
  final String? friendlyName;

  /// What a person would call the device: the TXT name, else the instance
  /// name without what is not a name — AirPlay's and Sonos's "MAC@" prefix,
  /// Google Cast's hex id, avahi's "[MAC address]".
  String get deviceName {
    final fn = friendlyName?.trim();
    if (fn != null && fn.isNotEmpty) return fn;
    var n = name;
    final at = n.indexOf('@');
    if (at > 0 && at < n.length - 1) n = n.substring(at + 1);
    n = n
        .replaceFirst(RegExp(r'\s*\[[0-9a-fA-F]{2}(:[0-9a-fA-F]{2}){5}\]$'), '')
        .replaceFirst(RegExp(r'-[0-9a-fA-F]{32}$'), '');
    return n.trim();
  }

  /// "AirPlay", "Printer"…: what the service says the device is.
  String? get kind => localServiceKinds[type];

  /// One entry of the platform's answer (`hoplens/net` `browse`).
  static LocalService? fromMap(Object? m) {
    if (m is! Map) return null;
    final type = m['type'];
    final name = m['name'];
    final host = m['host'];
    final port = m['port'];
    if (type is! String || name is! String || host is! String) return null;
    if (port is! int || host.isEmpty) return null;
    final txt = m['txt'];
    final fn = txt is Map ? txt['fn'] : null;
    return LocalService(
      type: type.endsWith('.') ? type.substring(0, type.length - 1) : type,
      name: name,
      host: host,
      port: port,
      friendlyName: fn is String ? fn : null,
    );
  }

  @override
  bool operator ==(Object other) =>
      other is LocalService &&
      other.type == type &&
      other.name == name &&
      other.host == host &&
      other.port == port;

  @override
  int get hashCode => Object.hash(type, name, host, port);
}

/// The DNS-SD types a LAN scan looks for, in the order their names are
/// preferred, with what each says a device is. Nine: Android allows an app
/// ten requests at once (nine discoveries and one resolution); iOS needs
/// each one declared in `Info.plist` (`NSBonjourServices`).
const localServiceKinds = {
  '_companion-link._tcp': 'Apple device',
  '_airplay._tcp': 'AirPlay',
  '_googlecast._tcp': 'Google Cast',
  '_spotify-connect._tcp': 'Spotify Connect',
  '_ipp._tcp': 'Printer',
  '_hap._tcp': 'HomeKit accessory',
  '_home-assistant._tcp': 'Home Assistant',
  '_smb._tcp': 'File sharing',
  '_ssh._tcp': 'SSH',
};
