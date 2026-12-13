import 'package:flutter/foundation.dart';
import 'package:shared_preferences/shared_preferences.dart';

/// Targets the user opened recently and the ones they starred, kept on the
/// device only (app settings; excluded from Android backup, see
/// docs/privacy.md). Hosts, IP addresses or AS numbers, as typed.
class SavedTargets extends ChangeNotifier {
  SavedTargets._();

  static final instance = SavedTargets._();

  static const maxRecent = 10;
  static const _recentKey = 'recentTargets';
  static const _favouriteKey = 'favouriteTargets';

  List<String> _recent = const [];
  List<String> _favourites = const [];
  Future<void>? _loading;

  /// Newest first, without the favourites.
  List<String> get recent => [
    for (final t in _recent)
      if (!isFavourite(t)) t,
  ];

  /// In the order they were starred.
  List<String> get favourites => List.unmodifiable(_favourites);

  bool isFavourite(String target) => _favourites.contains(_key(target));

  /// Reads the stored lists once; later calls wait for the same read.
  Future<void> load() => _loading ??= () async {
    final prefs = await SharedPreferences.getInstance();
    _recent = prefs.getStringList(_recentKey) ?? const [];
    _favourites = prefs.getStringList(_favouriteKey) ?? const [];
    notifyListeners();
  }();

  /// Forget what was loaded (tests start each case from the mock prefs).
  @visibleForTesting
  void reset() {
    _loading = null;
    _recent = const [];
    _favourites = const [];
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
    _favourites = isFavourite(t)
        ? [..._favourites.where((f) => f != t)]
        : [..._favourites, t];
    await _save();
  }

  Future<void> _save() async {
    notifyListeners();
    final prefs = await SharedPreferences.getInstance();
    await prefs.setStringList(_recentKey, _recent);
    await prefs.setStringList(_favouriteKey, _favourites);
  }

  /// Hosts compare without case; AS numbers as "AS13335".
  static String _key(String target) {
    final t = target.trim();
    return RegExp(r'^as\d+$', caseSensitive: false).hasMatch(t)
        ? t.toUpperCase()
        : t.toLowerCase();
  }
}
