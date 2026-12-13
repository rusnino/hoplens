import 'package:clock/clock.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

/// Keeps the screen on while a long-running tool runs (Ping, Path monitor,
/// Bandwidth), so the phone does not lock and suspend it.
///
/// Screens hold it through [KeepsScreenOn]; the screen stays on while at
/// least one holds it. Native side: `FLAG_KEEP_SCREEN_ON` on the window on
/// Android (`MainActivity.kt`), the idle timer on iOS (`AppDelegate.swift`).
/// Neither needs a permission.
abstract final class KeepAwake {
  static const channel = MethodChannel('hoplens/screen');
  static int _holders = 0;

  /// How many screens hold the screen on.
  static int get holders => _holders;

  static void acquire() {
    if (_holders++ == 0) _set(true);
  }

  static void release() {
    if (_holders == 0) return;
    if (--_holders == 0) _set(false);
  }

  /// Whether the platform keeps the screen on now (device tests).
  static Future<bool> isOn() async =>
      await channel.invokeMethod<bool>('isKeptOn') ?? false;

  static Future<void> _set(bool on) async {
    try {
      await channel.invokeMethod<void>('keepOn', on);
    } on MissingPluginException {
      // Widget tests and screenshots: no platform side.
    } on PlatformException {
      // Not worth failing a ping over.
    }
  }
}

/// A screen that keeps the screen on while its tool runs.
mixin KeepsScreenOn<T extends StatefulWidget> on State<T> {
  bool _holding = false;

  void keepScreenOn(bool on) {
    if (on == _holding) return;
    _holding = on;
    on ? KeepAwake.acquire() : KeepAwake.release();
  }

  @override
  void dispose() {
    keepScreenOn(false);
    super.dispose();
  }
}

/// Notices the app leaving the screen (another app, the lock button) and
/// coming back. Phones suspend apps in the background — iOS at once,
/// Android after a while — so results have a gap there.
class BackgroundWatch {
  BackgroundWatch({required this.onLeave, required this.onReturn}) {
    _listener = AppLifecycleListener(onHide: _hide, onShow: _show);
  }

  /// Called when the app is hidden.
  final VoidCallback onLeave;

  /// Called when it is back: when it left and for how long. Short trips
  /// (under [minimum]) are ignored.
  final void Function(DateTime left, Duration away) onReturn;

  static const minimum = Duration(seconds: 2);

  late final AppLifecycleListener _listener;
  DateTime? _hiddenAt;

  void _hide() {
    _hiddenAt = clock.now();
    onLeave();
  }

  void _show() {
    final left = _hiddenAt;
    _hiddenAt = null;
    if (left == null) return;
    final away = clock.now().difference(left);
    if (away >= minimum) onReturn(left, away);
  }

  void dispose() => _listener.dispose();
}

/// A stretch in the background while a tool ran: [after] probes or rounds
/// had arrived when the app left, [during] more arrived before it was back.
/// Screens mark it where the app came back ([awayMark]): on iOS nothing
/// arrives in the background, and on Android the line then sits above the
/// probes it describes.
typedef AwayStretch = ({DateTime left, Duration away, int after, int during});

/// How many probes or rounds had arrived when the app came back.
int awayMark(AwayStretch a) => a.after + a.during;

/// "In the background 15:02–15:04 (2 min 5 s) · no probes".
String awayLine(AwayStretch a, {required String unit}) {
  final back = a.left.add(a.away);
  final count = switch (a.during) {
    0 => 'no ${unit}s',
    1 => '1 $unit',
    final n => '$n ${unit}s',
  };
  return 'In the background ${clockText(a.left)}–${clockText(back)} '
      '(${awayText(a.away)}) · $count';
}

/// "45 s", "2 min 5 s", "1 h 3 min".
String awayText(Duration d) {
  final s = d.inSeconds;
  if (s < 60) return '$s s';
  if (s < 3600) {
    final rest = s % 60;
    return rest == 0 ? '${s ~/ 60} min' : '${s ~/ 60} min $rest s';
  }
  final min = (s % 3600) ~/ 60;
  return min == 0 ? '${s ~/ 3600} h' : '${s ~/ 3600} h $min min';
}

/// "15:02" in local time.
String clockText(DateTime t) =>
    '${t.hour.toString().padLeft(2, '0')}:'
    '${t.minute.toString().padLeft(2, '0')}';
