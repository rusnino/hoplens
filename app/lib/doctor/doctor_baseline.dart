import 'package:flutter/foundation.dart';
import 'package:shared_preferences/shared_preferences.dart';

/// The doctor run the user saved while the network worked, to say later
/// what changed since: its `hoplens-doctor/1` JSON and when it ran, kept
/// in app settings on the phone (excluded from Android backup, see
/// docs/privacy.md). One run, as `hoplens doctor --save` keeps one file.
class DoctorBaseline extends ChangeNotifier {
  DoctorBaseline._();

  static final instance = DoctorBaseline._();

  static const _jsonKey = 'doctorBaseline';
  static const _timeKey = 'doctorBaselineTime';

  /// A run is a few kilobytes; more is not one.
  static const maxLength = 256 * 1024;

  String? _json;
  DateTime? _time;
  Future<void>? _loading;

  String? get json => _json;
  DateTime? get time => _time;

  /// Reads the stored run once; later calls wait for the same read.
  Future<void> load() => _loading ??= () async {
    final prefs = await SharedPreferences.getInstance();
    final json = prefs.getString(_jsonKey);
    final time = DateTime.tryParse(prefs.getString(_timeKey) ?? '');
    if (json != null && json.length <= maxLength && time != null) {
      _json = json;
      _time = time;
    }
    notifyListeners();
  }();

  /// Forget what was loaded (tests start each case from the mock prefs).
  @visibleForTesting
  void reset() {
    _loading = null;
    _json = null;
    _time = null;
  }

  Future<void> save(String json, DateTime time) async {
    if (json.length > maxLength) return;
    await load();
    _json = json;
    _time = time;
    notifyListeners();
    final prefs = await SharedPreferences.getInstance();
    await prefs.setString(_jsonKey, json);
    await prefs.setString(_timeKey, time.toIso8601String());
  }

  Future<void> forget() async {
    await load();
    _json = null;
    _time = null;
    notifyListeners();
    final prefs = await SharedPreferences.getInstance();
    await prefs.remove(_jsonKey);
    await prefs.remove(_timeKey);
  }
}
