// Walks through the app's screens with results on them: shared by the
// accessibility and the screen-size tests.
import 'package:flutter/widgets.dart' show EdgeInsets, Scrollable, Size;
import 'package:flutter_test/flutter_test.dart';

import 'widget_test.dart' show field;

/// Every tool on the Tools tab.
const tourTools = [
  'Ping',
  'Traceroute',
  'Path MTU',
  'LAN scan',
  'Port scan',
  'Path monitor',
  'Bandwidth',
  'DNS / WHOIS / ASN',
  'Network info',
  'TLS check',
  'Subnet calculator',
  'Network doctor',
  'Workspace',
];

/// Tools on the Tools tab of Android only (iOS lets apps broadcast only with
/// Apple's multicast entitlement).
const androidTourTools = ['Wake-on-LAN'];

/// Runs the tool's main action for a few seconds and stops it, so results
/// (tables, charts, verdicts) are on screen.
Future<void> runTool(WidgetTester tester, String tool) async {
  Finder? action;
  for (final l in ['Start', 'Scan', 'Start test', 'Look up', 'Check']) {
    if (find.text(l).evaluate().isNotEmpty) action = find.text(l);
  }
  if (action == null) return;
  if (field.evaluate().isNotEmpty &&
      tool != 'DNS / WHOIS / ASN' &&
      tool != 'Bandwidth') {
    await tester.enterText(field.first, '192.0.2.1');
  }
  await tester.ensureVisible(action.first);
  await tester.pumpAndSettle();
  await tester.tap(action.first);
  for (var i = 0; i < 6; i++) {
    await tester.pump(const Duration(seconds: 1));
  }
  for (final l in ['Stop', 'Pause']) {
    final stop = find.text(l).hitTestable();
    if (stop.evaluate().isNotEmpty) await tester.tap(stop.first);
  }
  await tester.pump(const Duration(seconds: 3));
  await tester.pumpAndSettle();
}

/// Scroll to the end, so lazily built rows are laid out too.
Future<void> scrollAll(WidgetTester tester) async {
  final lists = find.byType(Scrollable).hitTestable();
  if (lists.evaluate().isEmpty) return;
  for (var i = 0; i < 8; i++) {
    await tester.drag(lists.first, const Offset(0, -400), warnIfMissed: false);
    await tester.pumpAndSettle();
  }
}

/// The app's window: [size] in logical pixels, with the system's [insets]
/// (status bar, home indicator, the Dynamic Island's side in landscape).
void setWindow(
  WidgetTester tester,
  Size size, {
  EdgeInsets insets = EdgeInsets.zero,
  double ratio = 3,
}) {
  tester.view.devicePixelRatio = ratio;
  tester.view.physicalSize = size * ratio;
  tester.view.padding = FakeViewPadding(
    left: insets.left * ratio,
    top: insets.top * ratio,
    right: insets.right * ratio,
    bottom: insets.bottom * ratio,
  );
  tester.view.viewPadding = tester.view.padding;
}
