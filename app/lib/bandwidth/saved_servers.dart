import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../net/net_engine.dart' show BwServer;

/// A bandwidth server the user saved: which kind and where ("nas.lan",
/// "192.168.1.10:5201"). The pre-shared key is not part of it: keeping a
/// secret needs the system keychain, which is a decision of its own
/// (docs/bandwidth.md).
@immutable
class SavedServer {
  const SavedServer(this.kind, this.address);

  final BwServer kind;
  final String address;

  String get kindName => kind == BwServer.iperf3 ? 'iperf3' : 'xfr';

  Map<String, Object?> toJson() => {'kind': kindName, 'address': address};

  static SavedServer? fromJson(Object? j) {
    if (j is! Map) return null;
    final address = j['address'];
    if (address is! String || address.trim().isEmpty) return null;
    final kind = switch (j['kind']) {
      'iperf3' => BwServer.iperf3,
      'xfr' => BwServer.xfr,
      _ => null,
    };
    return kind == null ? null : SavedServer(kind, address.trim());
  }

  bool same(BwServer k, String a) =>
      kind == k && address.toLowerCase() == a.trim().toLowerCase();

  @override
  bool operator ==(Object other) =>
      other is SavedServer && other.same(kind, address);

  @override
  int get hashCode => Object.hash(kind, address.toLowerCase());
}

/// The Bandwidth tool's saved servers, newest first, kept in app settings
/// on the phone (excluded from Android backup, see docs/privacy.md).
class SavedServers extends ChangeNotifier {
  SavedServers._();

  static final instance = SavedServers._();

  static const max = 20;
  static const _key = 'bandwidthServers';

  List<SavedServer> _servers = const [];
  Future<void>? _loading;

  List<SavedServer> get servers => List.unmodifiable(_servers);

  bool isSaved(BwServer kind, String address) =>
      _servers.any((s) => s.same(kind, address));

  /// Reads the stored list once; later calls wait for the same read.
  Future<void> load() => _loading ??= () async {
    final prefs = await SharedPreferences.getInstance();
    final stored = prefs.getString(_key);
    var list = const <SavedServer>[];
    if (stored != null) {
      try {
        final j = jsonDecode(stored);
        if (j is List) list = [...j.map(SavedServer.fromJson).nonNulls];
      } on FormatException {
        // Unreadable: start empty rather than fail the screen.
      }
    }
    _servers = list;
    notifyListeners();
  }();

  /// Forget what was loaded (tests start each case from the mock prefs).
  @visibleForTesting
  void reset() {
    _loading = null;
    _servers = const [];
  }

  Future<void> save(BwServer kind, String address) async {
    final a = address.trim();
    if (a.isEmpty) return;
    await load();
    _servers = [
      SavedServer(kind, a),
      ..._servers.where((s) => !s.same(kind, a)),
    ].take(max).toList();
    await _store();
  }

  Future<void> remove(SavedServer server) async {
    await load();
    _servers = [..._servers.where((s) => s != server)];
    await _store();
  }

  Future<void> _store() async {
    notifyListeners();
    final prefs = await SharedPreferences.getInstance();
    if (_servers.isEmpty) {
      await prefs.remove(_key);
    } else {
      await prefs.setString(
        _key,
        jsonEncode([for (final s in _servers) s.toJson()]),
      );
    }
  }
}
