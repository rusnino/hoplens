import 'package:flutter/services.dart';

/// Whether HopLens may show notifications.
enum NotifyPermission {
  /// Not asked yet: Android 13+ before the first request, iOS before
  /// `requestAuthorization`.
  undetermined,
  allowed,
  denied,
}

/// Local notifications when a measurement ends with the app in the
/// background (docs/running.md). The phone makes them itself: HopLens has no
/// server, so no push service is involved.
///
/// Native side: `MainActivity.kt` (a "Measurements" channel,
/// `POST_NOTIFICATIONS` on Android 13+) and `AppDelegate.swift`
/// (`UNUserNotificationCenter`; and background time while a measurement
/// runs, so a short one can end after the app leaves the screen).
abstract final class MeasurementNotices {
  static const channel = MethodChannel('hoplens/notify');

  /// A notification posted with this id was tapped.
  static void Function(int id)? onTap;

  static bool _listening = false;

  /// Starts passing taps to [onTap].
  static void listen() {
    if (_listening) return;
    _listening = true;
    channel.setMethodCallHandler((call) async {
      if (call.method == 'tapped' && call.arguments is int) {
        onTap?.call(call.arguments as int);
      }
    });
  }

  /// Null where there is no platform side (widget tests, screenshots).
  static Future<NotifyPermission?> permission() async {
    final s = await _call<String>('permission');
    return NotifyPermission.values.asNameMap()[s];
  }

  /// Asks the system; true if notifications are allowed afterwards.
  static Future<bool> request() async => await _call<bool>('request') ?? false;

  /// Shows a notification now; without permission the system drops it.
  static Future<void> post({
    required int id,
    required String title,
    required String body,
  }) => _call<void>('post', {'id': id, 'title': title, 'body': body});

  /// Whether a measurement runs: on iOS, leaving the screen then asks for
  /// the time it gives an app to finish what the user started (about
  /// 30 seconds). Android needs nothing here.
  static Future<void> measuring(bool on) => _call<void>('measuring', on);

  /// The system's notification settings for HopLens.
  static Future<void> openSettings() => _call<void>('openSettings');

  static Future<T?> _call<T>(String method, [Object? arguments]) async {
    try {
      return await channel.invokeMethod<T>(method, arguments);
    } on MissingPluginException {
      return null;
    } on PlatformException {
      return null;
    }
  }
}
