import 'package:flutter/foundation.dart';
import 'package:shared_preferences/shared_preferences.dart';

/// Which DNS server Lookup asks.
enum DnsServerMode {
  /// 1.1.1.1, then 8.8.8.8 (the same answers everywhere).
  public,

  /// The servers of the network the phone is on (what apps normally use);
  /// works where public resolvers are blocked.
  network,

  /// An address the user typed.
  custom,
}

/// The DNS server choice, kept in app settings on the device so it holds
/// across launches and for pivots (docs/lookup.md, docs/privacy.md).
class DnsSettings extends ChangeNotifier {
  DnsSettings._();

  static final instance = DnsSettings._();

  static const _modeKey = 'dnsServerMode';
  static const _customKey = 'dnsCustomServer';

  DnsServerMode _mode = DnsServerMode.public;
  String _custom = '';
  Future<void>? _loading;

  DnsServerMode get mode => _mode;

  /// What the user typed for [DnsServerMode.custom], as typed.
  String get custom => _custom;

  /// Reads the stored choice once; later calls wait for the same read.
  Future<void> load() => _loading ??= () async {
    final prefs = await SharedPreferences.getInstance();
    _mode =
        DnsServerMode.values.asNameMap()[prefs.getString(_modeKey)] ??
        DnsServerMode.public;
    _custom = prefs.getString(_customKey) ?? '';
    notifyListeners();
  }();

  /// Forget what was loaded (tests start each case from the mock prefs).
  @visibleForTesting
  void reset() {
    _loading = null;
    _mode = DnsServerMode.public;
    _custom = '';
  }

  Future<void> setMode(DnsServerMode mode) async {
    await load();
    _mode = mode;
    notifyListeners();
    final prefs = await SharedPreferences.getInstance();
    await prefs.setString(_modeKey, mode.name);
  }

  Future<void> setCustom(String server) async {
    await load();
    final s = server.trim();
    if (s == _custom) return;
    _custom = s;
    notifyListeners();
    final prefs = await SharedPreferences.getInstance();
    await prefs.setString(_customKey, s);
  }
}
