import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../net/net_engine.dart' show IpFamily;

/// Targets the user opened recently and the ones they starred, kept on the
/// device only (app settings; excluded from Android backup, see
/// docs/privacy.md). Hosts, IP addresses or AS numbers, as typed; a
/// favourite may also carry a name of the user's ("Club router"), and a
/// recent or favourite host the IP version chosen for it.
class SavedTargets extends ChangeNotifier {
  SavedTargets._();

  static final instance = SavedTargets._();

  static const maxRecent = 10;

  /// Longest name kept; longer ones are cut (a name is a label, not a note).
  static const maxName = 40;
  static const _recentKey = 'recentTargets';
  static const _favouriteKey = 'favouriteTargets';
  static const _namesKey = 'favouriteNames';
  static const _familiesKey = 'targetFamilies';

  List<String> _recent = const [];
  List<String> _favourites = const [];
  Map<String, String> _names = const {};
  Map<String, IpFamily> _families = const {};
  Future<void>? _loading;

  /// Newest first, without the favourites.
  List<String> get recent => [
    for (final t in _recent)
      if (!isFavourite(t)) t,
  ];

  /// In the user's order; a newly starred target goes last.
  List<String> get favourites => List.unmodifiable(_favourites);

  bool isFavourite(String target) => _favourites.contains(_key(target));

  /// The user's name for a favourite, or null.
  String? nameOf(String target) => _names[_key(target)];

  /// The name if there is one, else the target itself.
  String labelOf(String target) => nameOf(target) ?? target;

  /// The IP version chosen for a host; automatic unless the user picked one.
  IpFamily familyOf(String target) => _families[_key(target)] ?? IpFamily.auto;

  /// Reads the stored lists once; later calls wait for the same read.
  Future<void> load() => _loading ??= () async {
    final prefs = await SharedPreferences.getInstance();
    _recent = prefs.getStringList(_recentKey) ?? const [];
    _favourites = prefs.getStringList(_favouriteKey) ?? const [];
    _names = _readNames(prefs.getString(_namesKey));
    _families = _readFamilies(prefs.getString(_familiesKey));
    notifyListeners();
  }();

  /// Forget what was loaded (tests start each case from the mock prefs).
  @visibleForTesting
  void reset() {
    _loading = null;
    _recent = const [];
    _favourites = const [];
    _names = const {};
    _families = const {};
  }

  Future<void> addRecent(String target) async {
    final t = _key(target);
    if (t.isEmpty) return;
    await load();
    _recent = [t, ..._recent.where((r) => r != t)].take(maxRecent).toList();
    await _save();
  }

  Future<void> removeRecent(String target) async {
    await load();
    _recent = [..._recent.where((r) => r != _key(target))];
    await _save();
  }

  Future<void> clearRecent() async {
    await load();
    _recent = const [];
    await _save();
  }

  Future<void> toggleFavourite(String target) async {
    final t = _key(target);
    await load();
    if (isFavourite(t)) {
      _favourites = [..._favourites.where((f) => f != t)];
      _names = {..._names}..remove(t);
    } else {
      _favourites = [..._favourites, t];
    }
    await _save();
  }

  /// Names a favourite; an empty name goes back to the target itself.
  Future<void> rename(String target, String name) async {
    final t = _key(target);
    await load();
    if (!isFavourite(t)) return;
    var n = name.trim().replaceAll(RegExp(r'\s+'), ' ');
    if (n.length > maxName) n = n.substring(0, maxName).trimRight();
    _names = {..._names}..remove(t);
    if (n.isNotEmpty && n != t) _names[t] = n;
    await _save();
  }

  /// Remembers the IP version for a host (kept while the host is recent
  /// or a favourite).
  Future<void> setFamily(String target, IpFamily family) async {
    final t = _key(target);
    if (t.isEmpty) return;
    await load();
    _families = {..._families}..remove(t);
    if (family != IpFamily.auto) _families[t] = family;
    await _save();
  }

  /// Moves the favourite at [from] so that it ends up at index [to]
  /// (as `ReorderableListView.onReorderItem` reports it).
  Future<void> moveFavourite(int from, int to) async {
    await load();
    if (from < 0 || from >= _favourites.length || from == to) return;
    final list = [..._favourites];
    final item = list.removeAt(from);
    list.insert(to.clamp(0, list.length), item);
    _favourites = list;
    await _save();
  }

  Future<void> _save() async {
    // A choice goes with its target: once the target is neither recent nor
    // a favourite, nothing shows it any more.
    _families = {
      for (final e in _families.entries)
        if (_recent.contains(e.key) || _favourites.contains(e.key))
          e.key: e.value,
    };
    notifyListeners();
    final prefs = await SharedPreferences.getInstance();
    await prefs.setStringList(_recentKey, _recent);
    await prefs.setStringList(_favouriteKey, _favourites);
    if (_names.isEmpty) {
      await prefs.remove(_namesKey);
    } else {
      await prefs.setString(_namesKey, jsonEncode(_names));
    }
    if (_families.isEmpty) {
      await prefs.remove(_familiesKey);
    } else {
      await prefs.setString(
        _familiesKey,
        jsonEncode({for (final e in _families.entries) e.key: e.value.name}),
      );
    }
  }

  /// Names stored as one JSON object; anything unreadable is dropped
  /// rather than taking the favourites down with it.
  static Map<String, String> _readNames(String? stored) {
    if (stored == null) return const {};
    try {
      final map = jsonDecode(stored);
      if (map is! Map) return const {};
      return {
        for (final e in map.entries)
          if (e.key is String && e.value is String)
            e.key as String: e.value as String,
      };
    } on FormatException {
      return const {};
    }
  }

  /// Stored as {"host": "v4" | "v6"}; unknown values are dropped.
  static Map<String, IpFamily> _readFamilies(String? stored) {
    if (stored == null) return const {};
    try {
      final map = jsonDecode(stored);
      if (map is! Map) return const {};
      return {
        for (final e in map.entries)
          if (e.key is String)
            if (IpFamily.values.asNameMap()[e.value] case final f?)
              if (f != IpFamily.auto) e.key as String: f,
      };
    } on FormatException {
      return const {};
    }
  }

  /// Hosts compare without case; AS numbers as "AS13335".
  static String _key(String target) {
    final t = target.trim();
    return RegExp(r'^as\d+$', caseSensitive: false).hasMatch(t)
        ? t.toUpperCase()
        : t.toLowerCase();
  }
}
