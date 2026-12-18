import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:shared_preferences/shared_preferences.dart';

/// A computer the user wakes: their name for it, its MAC address and,
/// optionally, its address (to wait until it answers) and where to send the
/// packet when not to this network's broadcast.
@immutable
class WakeDevice {
  const WakeDevice({
    required this.name,
    required this.mac,
    this.host = '',
    this.sendTo = '',
    this.port = 9,
  });

  final String name;

  /// Normalised: `00:1a:2b:3c:4d:5e`.
  final String mac;
  final String host;
  final String sendTo;
  final int port;

  Map<String, Object?> toJson() => {
    'name': name,
    'mac': mac,
    if (host.isNotEmpty) 'host': host,
    if (sendTo.isNotEmpty) 'sendTo': sendTo,
    if (port != 9) 'port': port,
  };

  static WakeDevice? fromJson(Object? j) {
    if (j is! Map) return null;
    final name = j['name'], mac = j['mac'];
    if (name is! String || mac is! String || mac.isEmpty) return null;
    final port = j['port'];
    return WakeDevice(
      name: name,
      mac: mac,
      host: j['host'] is String ? j['host'] as String : '',
      sendTo: j['sendTo'] is String ? j['sendTo'] as String : '',
      port: port is int && port > 0 && port < 65536 ? port : 9,
    );
  }
}

/// The Wake-on-LAN tool's devices, in the order saved (newest last), kept
/// in app settings on the phone (excluded from Android backup, see
/// docs/privacy.md). A device is known by its MAC address.
class WakeDevices extends ChangeNotifier {
  WakeDevices._();

  static final instance = WakeDevices._();

  static const max = 30;

  /// Longest name kept (a name is a label, not a note).
  static const maxName = 40;
  static const _key = 'wakeDevices';

  List<WakeDevice> _devices = const [];
  Future<void>? _loading;

  List<WakeDevice> get devices => List.unmodifiable(_devices);

  WakeDevice? byMac(String mac) =>
      _devices.where((d) => d.mac == mac).firstOrNull;

  /// Reads the stored list once; later calls wait for the same read.
  Future<void> load() => _loading ??= () async {
    final prefs = await SharedPreferences.getInstance();
    final stored = prefs.getString(_key);
    var list = const <WakeDevice>[];
    if (stored != null) {
      try {
        final j = jsonDecode(stored);
        if (j is List) list = [...j.map(WakeDevice.fromJson).nonNulls];
      } on FormatException {
        // Unreadable: start empty rather than fail the screen.
      }
    }
    _devices = list;
    notifyListeners();
  }();

  /// Forget what was loaded (tests start each case from the mock prefs).
  @visibleForTesting
  void reset() {
    _loading = null;
    _devices = const [];
  }

  /// Adds [d], or replaces the device with its MAC address in place.
  Future<void> save(WakeDevice d) async {
    await load();
    final name = d.name.trim();
    final device = WakeDevice(
      name: name.length > maxName ? name.substring(0, maxName) : name,
      mac: d.mac,
      host: d.host.trim(),
      sendTo: d.sendTo.trim(),
      port: d.port,
    );
    final i = _devices.indexWhere((x) => x.mac == d.mac);
    if (i < 0) {
      _devices = [..._devices, device].take(max).toList();
    } else {
      _devices = [..._devices]..[i] = device;
    }
    await _store();
  }

  Future<void> remove(String mac) async {
    await load();
    _devices = [..._devices.where((d) => d.mac != mac)];
    await _store();
  }

  Future<void> _store() async {
    notifyListeners();
    final prefs = await SharedPreferences.getInstance();
    if (_devices.isEmpty) {
      await prefs.remove(_key);
    } else {
      await prefs.setString(
        _key,
        jsonEncode([for (final d in _devices) d.toJson()]),
      );
    }
  }
}
