// iOS Local Network privacy (iOS 14+): the first packet HopLens sends to a
// device on the local network makes iOS ask the user for access, once. If
// access is off, such packets fail with "No route to host" (EHOSTUNREACH).
//
// HopLens explains this once before the system alert, the way Apple's HIG
// and App Review guideline 5.1.1(iv) allow: a single "Continue" button that
// always leads to the system alert, no way to skip it. When access is off,
// errors say so and offer the Settings page.

import 'dart:io' show InternetAddress, InternetAddressType;

import 'package:cupertino_ui/cupertino_ui.dart';
import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../ui/adaptive.dart';
import '../ui/links.dart';
import 'explain.dart';

/// Start of the message the Rust core returns for probes refused by iOS
/// Local Network privacy (`app/rust/src/api/probe.rs`).
const localNetworkDenied = 'Local Network access is off for HopLens';

const _explainedKey = 'localNetworkExplained';

/// Whether [ip] is a private, link-local or unique-local address: the
/// networks iOS treats as local (only on-link ones trigger the alert, so
/// this errs on the side of explaining once too early).
bool isLocalAddress(String ip) {
  final addr = InternetAddress.tryParse(ip.trim());
  if (addr == null) return false;
  final b = addr.rawAddress;
  if (addr.type == InternetAddressType.IPv4) {
    return b[0] == 10 ||
        (b[0] == 172 && b[1] >= 16 && b[1] <= 31) ||
        (b[0] == 192 && b[1] == 168) ||
        (b[0] == 169 && b[1] == 254);
  }
  return (b[0] & 0xfe) == 0xfc || // fc00::/7 unique local
      (b[0] == 0xfe && (b[1] & 0xc0) == 0x80); // fe80::/10 link-local
}

/// iOS: before the first probe to a local address, explains the coming
/// Local Network alert. Shown once per install; elsewhere a no-op.
Future<void> explainLocalNetworkOnce(BuildContext context, String ip) async {
  if (!isApple(context) || !isLocalAddress(ip)) return;
  final prefs = await SharedPreferences.getInstance();
  if (prefs.getBool(_explainedKey) ?? false) return;
  if (!context.mounted) return;
  await showCupertinoDialog<void>(
    context: context,
    builder: (ctx) => CupertinoAlertDialog(
      title: const Text('Local Network'),
      content: Text(
        'To reach $ip and other devices on your network, such as your '
        'router or an xfr server, iOS will now ask whether HopLens may '
        'connect to devices on your local network. HopLens only sends the '
        'probes you start.',
      ),
      actions: [
        CupertinoDialogAction(
          isDefaultAction: true,
          onPressed: () => Navigator.of(ctx).pop(),
          child: const Text('Continue'),
        ),
      ],
    ),
  );
  await prefs.setBool(_explainedKey, true);
}

/// Whether an error may come from iOS Local Network privacy: the core's
/// message for local probes, or "No route to host" (EHOSTUNREACH, 65 on
/// Darwin) from other connections such as bandwidth tests.
bool mayBeLocalNetworkDenied(String error) =>
    error.contains(localNetworkDenied) || error.contains('os error 65');

/// An error line; on iOS, when Local Network access may be off, with a hint
/// and a button to this app's page in Settings.
class ErrorNotice extends StatelessWidget {
  const ErrorNotice(this.text, {super.key, this.explain = true});

  final String text;

  /// Word the error for people ([explainError]); off where the screen
  /// already explains its own errors.
  final bool explain;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final localNetwork = isApple(context) && mayBeLocalNetworkDenied(text);
    final hint = localNetwork && !text.contains(localNetworkDenied)
        ? '\n\nIf this device is on your local network, Local Network access '
              'may be off for HopLens.'
        : '';
    final e = explain ? explainError(text) : (message: text, next: null);
    return Padding(
      padding: const EdgeInsets.only(bottom: 12),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            '${e.message}$hint',
            style: TextStyle(color: theme.colorScheme.error),
          ),
          if (e.next != null)
            Padding(
              padding: const EdgeInsets.only(top: 4),
              child: Text(e.next!, style: theme.textTheme.bodyMedium),
            ),
          // The original error, for whoever needs the details.
          if (e.message != text)
            Padding(
              padding: const EdgeInsets.only(top: 4),
              child: Text(
                text,
                style: theme.textTheme.bodySmall?.copyWith(
                  color: theme.colorScheme.onSurfaceVariant,
                ),
              ),
            ),
          if (localNetwork)
            Align(
              alignment: Alignment.centerLeft,
              child: AdaptiveTextButton(
                label: 'Open Settings',
                onPressed: () => openLink(AppLinks.appSettings),
              ),
            ),
        ],
      ),
    );
  }
}
