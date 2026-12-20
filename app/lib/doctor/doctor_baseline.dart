import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:shared_preferences/shared_preferences.dart';

/// A doctor run saved while the network worked: its `hoplens-doctor/1`
/// JSON, when it ran, and the network it was on — "Wi-Fi · KAZTELECOM-AS"
/// (the kind of connection and the provider, [RunNetwork]) and its router —
/// or, for a run opened from a file, the computer that saved it. An app
/// cannot read the Wi-Fi's name without the location permission, so the
/// provider and the router tell networks apart.
@immutable
class SavedRun {
  const SavedRun({
    required this.network,
    required this.json,
    required this.time,
    this.kind = '',
    this.gateway = '',
    this.file = false,
  });

  /// "Wi-Fi · KAZTELECOM-AS", "Mobile data", or for a file the computer's
  /// name ("ruslans-mac"); empty when unknown.
  final String network;

  /// "Wi-Fi", "Mobile data"…; empty for a file or when unknown.
  final String kind;

  /// The router's address; empty when there was none.
  final String gateway;
  final String json;
  final DateTime time;

  /// Opened from a file (`hoplens doctor --save` on a computer).
  final bool file;

  Map<String, Object?> toJson() => {
    'network': network,
    'kind': kind,
    'gateway': gateway,
    'json': json,
    'time': time.toIso8601String(),
    if (file) 'file': true,
  };

  static SavedRun? fromJson(Object? j) {
    if (j is! Map) return null;
    final json = j['json'], time = DateTime.tryParse('${j['time']}');
    if (json is! String || time == null) return null;
    String text(String key) => j[key] is String ? j[key] as String : '';
    return SavedRun(
      network: text('network'),
      kind: text('kind'),
      gateway: text('gateway'),
      json: json,
      time: time,
      file: j['file'] == true,
    );
  }
}

/// The doctor runs saved while the network worked, one per network (as
/// `hoplens doctor --save` keeps one file per name), kept in app settings
/// on the phone (excluded from Android backup, see docs/privacy.md).
class DoctorBaseline extends ChangeNotifier {
  DoctorBaseline._();

  static final instance = DoctorBaseline._();

  static const _key = 'doctorRuns';

  /// Before v0.73 one run was kept under these.
  static const _oldJsonKey = 'doctorBaseline';
  static const _oldTimeKey = 'doctorBaselineTime';

  /// A run is a few kilobytes; more is not one.
  static const maxLength = 256 * 1024;

  /// Networks kept; the oldest saved goes first.
  static const max = 10;

  List<SavedRun> _runs = const [];
  Future<void>? _loading;

  /// Newest first.
  List<SavedRun> get runs => List.unmodifiable(_runs);

  /// The phone's run to compare a check on [network] ([kind], router
  /// [gateway]) with: that network's with the same router, else that
  /// network's, else one with the same router on the same kind of
  /// connection, then the same router, then the same kind, else the newest.
  /// A provider unknown at the time (no internet) still finds its router's
  /// run. A computer's run is compared only when chosen.
  SavedRun? forNetwork({
    String network = '',
    String kind = '',
    String gateway = '',
  }) {
    final own = _runs.where((r) => !r.file);
    bool same(String a, String b) => a.isNotEmpty && a == b;
    return own
            .where((r) => same(r.network, network) && same(r.gateway, gateway))
            .firstOrNull ??
        own.where((r) => same(r.network, network)).firstOrNull ??
        own
            .where((r) => same(r.kind, kind) && same(r.gateway, gateway))
            .firstOrNull ??
        own.where((r) => same(r.gateway, gateway)).firstOrNull ??
        own.where((r) => same(r.kind, kind)).firstOrNull ??
        own.firstOrNull;
  }

  /// The phone's run of exactly this network and router, which saving
  /// replaces.
  SavedRun? exactly({String network = '', String gateway = ''}) => _runs
      .where((r) => !r.file && r.network == network && r.gateway == gateway)
      .firstOrNull;

  /// Reads the stored runs once; later calls wait for the same read.
  Future<void> load() => _loading ??= () async {
    final prefs = await SharedPreferences.getInstance();
    var runs = <SavedRun>[];
    final stored = prefs.getString(_key);
    if (stored != null) {
      try {
        final j = jsonDecode(stored);
        if (j is List) runs = [...j.map(SavedRun.fromJson).nonNulls];
      } on FormatException {
        // Unreadable: start empty rather than fail the screen.
      }
    }
    // The single run of v0.69–v0.72 becomes one of the list.
    final old = prefs.getString(_oldJsonKey);
    final oldTime = DateTime.tryParse(prefs.getString(_oldTimeKey) ?? '');
    if (old != null && oldTime != null && old.length <= maxLength) {
      runs = [
        ...runs,
        SavedRun(
          network: '',
          gateway: _gatewayOf(old),
          json: old,
          time: oldTime,
        ),
      ];
      await prefs.remove(_oldJsonKey);
      await prefs.remove(_oldTimeKey);
    }
    runs.sort((a, b) => b.time.compareTo(a.time));
    _runs = runs.take(max).toList();
    if (old != null) await _store();
    notifyListeners();
  }();

  /// Forget what was loaded (tests start each case from the mock prefs).
  @visibleForTesting
  void reset() {
    _loading = null;
    _runs = const [];
  }

  /// Keeps [json] as the run of [network] and [gateway], replacing that
  /// one's (a computer's run: replacing the same computer's of that time).
  Future<SavedRun?> save(
    String json,
    DateTime time, {
    String network = '',
    String kind = '',
    String gateway = '',
    bool file = false,
  }) async {
    if (json.length > maxLength) return null;
    await load();
    final run = SavedRun(
      network: network,
      kind: kind,
      gateway: gateway,
      json: json,
      time: time,
      file: file,
    );
    bool replaced(SavedRun r) =>
        r.file == file &&
        r.network == network &&
        (file ? r.time == time : r.gateway == gateway);
    _runs = [run, ..._runs.where((r) => !replaced(r))].take(max).toList();
    await _store();
    return run;
  }

  Future<void> forget(SavedRun run) async {
    await load();
    _runs = [..._runs.where((r) => !identical(r, run))];
    await _store();
  }

  Future<void> _store() async {
    notifyListeners();
    final prefs = await SharedPreferences.getInstance();
    if (_runs.isEmpty) {
      await prefs.remove(_key);
    } else {
      await prefs.setString(
        _key,
        jsonEncode([for (final r in _runs) r.toJson()]),
      );
    }
  }
}

/// The router in a run's JSON ("192.168.1.1"); empty when it has none.
String _gatewayOf(String json) {
  try {
    final j = jsonDecode(json);
    final g = j is Map && j['facts'] is Map
        ? (j['facts'] as Map)['gateway']
        : null;
    return g is String ? g : '';
  } on FormatException {
    return '';
  }
}
