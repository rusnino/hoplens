import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:shared_preferences/shared_preferences.dart';

/// Targets the user opened recently and the ones they starred, kept on the
/// device only (app settings; excluded from Android backup, see
/// docs/privacy.md). Hosts, IP addresses or AS numbers, as typed; a
/// favourite may also carry a name of the user's ("Club router").
class SavedTargets extends ChangeNotifier {
  SavedTargets._();

  static final instance = SavedTargets._();

  static const maxRecent = 10;

  /// Longest name kept; longer ones are cut (a name is a label, not a note).
  static const maxName = 40;
  static const _recentKey = 'recentTargets';
  static const _favouriteKey = 'favouriteTargets';
  static const _namesKey = 'favouriteNames';

  List<String> _recent = const [];
  List<String> _favourites = const [];
  Map<String, String> _names = const {};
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

  /// Reads the stored lists once; later calls wait for the same read.
  Future<void> load() => _loading ??= () async {
    final prefs = await SharedPreferences.getInstance();
    _recent = prefs.getStringList(_recentKey) ?? const [];
    _favourites = prefs.getStringList(_favouriteKey) ?? const [];
    _names = _readNames(prefs.getString(_namesKey));
    notifyListeners();
  }();

  /// Forget what was loaded (tests start each case from the mock prefs).
  @visibleForTesting
  void reset() {
    _loading = null;
    _recent = const [];
    _favourites = const [];
    _names = const {};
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
    notifyListeners();
    final prefs = await SharedPreferences.getInstance();
    await prefs.setStringList(_recentKey, _recent);
    await prefs.setStringList(_favouriteKey, _favourites);
    if (_names.isEmpty) {
      await prefs.remove(_namesKey);
    } else {
      await prefs.setString(_namesKey, jsonEncode(_names));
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

  /// Hosts compare without case; AS numbers as "AS13335".
  static String _key(String target) {
    final t = target.trim();
    return RegExp(r'^as\d+$', caseSensitive: false).hasMatch(t)
        ? t.toUpperCase()
        : t.toLowerCase();
  }
}
