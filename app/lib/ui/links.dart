// Opening web pages and the system settings, replaceable in tests.

import 'package:url_launcher/url_launcher.dart';

/// Public pages about the app.
abstract final class AppLinks {
  static final privacyPolicy = Uri.parse(
    'https://github.com/rusnino/hoplens/blob/main/docs/privacy.md',
  );
  static final source = Uri.parse('https://github.com/rusnino/hoplens');
  static final issues = Uri.parse('https://github.com/rusnino/hoplens/issues');
  static final newIssue = Uri.parse(
    'https://github.com/rusnino/hoplens/issues/new',
  );

  /// iOS: this app's page in Settings (`UIApplication.openSettingsURLString`).
  static final appSettings = Uri.parse('app-settings:');
}

/// Opens [uri] outside the app — the browser for web pages — so HopLens
/// never acts as a web browser itself (that would change its age rating).
/// Widget tests replace it to record the call instead.
Future<bool> Function(Uri uri) openLink = (uri) =>
    launchUrl(uri, mode: LaunchMode.externalApplication);
