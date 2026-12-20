import 'package:flutter/foundation.dart';
import 'package:shared_preferences/shared_preferences.dart';

/// The hosts pinned to the Workspace, in the user's order, kept in app
/// settings on the phone (excluded from Android backup, see
/// docs/privacy.md): at most [max], as PingPlotter's workspace shows a few
/// targets side by side.
class WorkspaceTargets extends ChangeNotifier {
  WorkspaceTargets._();

  static final instance = WorkspaceTargets._();

  static const max = 4;
  static const _key = 'workspaceTargets';

  List<String> _targets = const [];
  Future<void>? _loading;

  List<String> get targets => List.unmodifiable(_targets);
  bool get full => _targets.length >= max;
  bool contains(String target) => _targets.contains(_key2(target));

  /// Reads the stored list once; later calls wait for the same read.
  Future<void> load() => _loading ??= () async {
    final prefs = await SharedPreferences.getInstance();
    _targets = (prefs.getStringList(_key) ?? const []).take(max).toList();
    notifyListeners();
  }();

  /// Forget what was loaded (tests start each case from the mock prefs).
  @visibleForTesting
  void reset() {
    _loading = null;
    _targets = const [];
  }

  /// Pins [target] at the end; nothing when it is there or the set is full.
  Future<bool> add(String target) async {
    await load();
    final t = _key2(target);
    if (t.isEmpty || _targets.contains(t) || full) return false;
    _targets = [..._targets, t];
    await _store();
    return true;
  }

  Future<void> remove(String target) async {
    await load();
    _targets = [..._targets.where((t) => t != _key2(target))];
    await _store();
  }

  static String _key2(String target) => target.trim();

  Future<void> _store() async {
    notifyListeners();
    final prefs = await SharedPreferences.getInstance();
    if (_targets.isEmpty) {
      await prefs.remove(_key);
    } else {
      await prefs.setStringList(_key, _targets);
    }
  }
}
