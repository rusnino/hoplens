// What is measuring, kept in sight (docs/ux/tablet-review.md §4): the iPad
// sidebar's Measuring section, Android's expanded rail, Overview as a
// dashboard of live cards on a tablet and its strip on a phone; a tap goes
// to the measurement wherever it is.
import 'package:flutter/foundation.dart' show TargetPlatform;
import 'package:flutter/widgets.dart' show Semantics, Size, SizedBox, ValueKey;
import 'package:flutter_test/flutter_test.dart';
import 'package:hoplens/about/report_problem.dart';
import 'package:hoplens/bandwidth/saved_servers.dart';
import 'package:hoplens/wol/wake_devices.dart';
import 'package:hoplens/doctor/doctor_baseline.dart';
import 'package:hoplens/workspace/workspace_targets.dart';
import 'package:hoplens/history/history_store.dart';
import 'package:hoplens/home/measuring.dart';
import 'package:hoplens/home/saved_targets.dart';
import 'package:hoplens/lookup/dns_settings.dart';
import 'package:hoplens/net/run_network.dart';
import 'package:hoplens/ui/live.dart';
import 'package:material_ui/material_ui.dart' show NavigationRail;
import 'package:shared_preferences/shared_preferences.dart';

import 'fake_net_engine.dart';
import 'tours.dart';
import 'widget_test.dart' show both, field, pumpApp;

final _live = LiveMeasurements.instance;

/// The Measuring row or card of [label], marked as on screen or not.
Finder _marked(String label) => find.ancestor(
  of: find.text(label).first,
  matching: find.byWidgetPredicate(
    (w) => w is Semantics && w.properties.selected == true,
  ),
);

Future<void> _pingInTools(WidgetTester tester, String host) async {
  await tester.tap(find.text('Tools').first);
  await tester.pumpAndSettle();
  await tester.tap(find.text('Ping').first);
  await tester.pumpAndSettle();
  await tester.enterText(field.last, host);
  await tester.tap(find.text('Start').last);
  await tester.pump();
  await tester.pump(const Duration(seconds: 2));
}

/// Stops what runs and closes the app, so no timer is left.
Future<void> _end(WidgetTester tester) async {
  for (final t in _live.listed.where((t) => t.liveRunning).toList()) {
    _live.stop(t);
  }
  await tester.pump(const Duration(seconds: 2));
  await tester.pumpWidget(const SizedBox());
  await tester.pump(const Duration(seconds: 3));
}

void main() {
  setUp(() {
    SavedTargets.instance.reset();
    SavedServers.instance.reset();
    WakeDevices.instance.reset();
    DoctorBaseline.instance.reset();
    WorkspaceTargets.instance.reset();
    HistoryStore.instance.reset();
    DnsSettings.instance.reset();
    RunNetworkProbe.instance.reset();
    _live.reset();
    readDevice = () async => (system: 'iOS 27.1', model: 'iPhone14,2');
    SharedPreferences.setMockInitialValues({
      'localNetworkExplained': true,
      'scanNoticeAccepted': true,
    });
  });

  testWidgets('iPad: the sidebar lists what is measuring and goes to it', (
    tester,
  ) async {
    await pumpApp(tester, FakeNetEngine());
    setWindow(tester, const Size(1180, 820), ratio: 2);
    await tester.pumpAndSettle();
    // Nothing measures: no Measuring section in the sidebar.
    final sidebar = find.byType(SidebarMeasuring);
    expect(sidebar, findsOneWidget);
    expect(
      find.descendant(of: sidebar, matching: find.text('Measuring')),
      findsNothing,
    );

    await _pingInTools(tester, '192.0.2.1');
    const ping = 'Ping · 192.0.2.1';
    // In the sidebar and marked: it is the one on screen.
    expect(find.text(ping), findsOneWidget);
    expect(_marked(ping), findsOneWidget);

    // Another section: still listed, no longer marked; a tap goes back.
    await tester.tap(find.text('History').first);
    await tester.pumpAndSettle();
    expect(_marked(ping), findsNothing);
    await tester.tap(find.text(ping));
    await tester.pumpAndSettle();
    expect(find.text('Stop').hitTestable(), findsOneWidget);
    expect(_marked(ping), findsOneWidget);

    // Replaced beside the list, it keeps on: a tap opens it on Overview.
    await tester.tap(find.text('Traceroute').first);
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    expect(_live.isLeft(_live.listed.first), isTrue);
    await tester.tap(find.text(ping).first);
    await tester.pumpAndSettle();
    expect(find.text('Stop').hitTestable(), findsOneWidget);
    expect(_live.isLeft(_live.listed.first), isFalse);
    await _end(tester);
  }, variant: TargetPlatformVariant.only(TargetPlatform.iOS));

  testWidgets('Android: the expanded rail lists what is measuring', (
    tester,
  ) async {
    await pumpApp(tester, FakeNetEngine());
    setWindow(tester, const Size(1280, 800), ratio: 2);
    await tester.pumpAndSettle();
    expect(
      tester.widget<NavigationRail>(find.byType(NavigationRail)).extended,
      isTrue,
    );
    await _pingInTools(tester, '192.0.2.1');
    const ping = 'Ping · 192.0.2.1';
    expect(
      find.descendant(
        of: find.byType(RailMeasuring),
        matching: find.text(ping),
      ),
      findsOneWidget,
    );
    await tester.tap(find.text('History').first);
    await tester.pumpAndSettle();
    await tester.tap(
      find.descendant(
        of: find.byType(RailMeasuring),
        matching: find.text(ping),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('Stop').hitTestable(), findsOneWidget);

    // Narrower than 1200: the compact rail, without the list.
    setWindow(tester, const Size(1000, 800), ratio: 2);
    await tester.pumpAndSettle();
    expect(find.byType(RailMeasuring), findsNothing);
    await _end(tester);
  }, variant: TargetPlatformVariant.only(TargetPlatform.android));

  testWidgets('Overview on a tablet: live cards to open, stop and clear', (
    tester,
  ) async {
    await pumpApp(tester, FakeNetEngine());
    setWindow(tester, const Size(1180, 820), ratio: 2);
    await tester.pumpAndSettle();
    expect(find.text('Nothing is measuring'), findsOneWidget);

    // A monitor started and left with Back.
    await tester.tap(find.text('Monitor path to 8.8.8.8'));
    await tester.pump();
    for (var i = 0; i < 6; i++) {
      await tester.pump(const Duration(seconds: 1));
    }
    await tester.binding.handlePopRoute();
    // The page slides away (it keeps measuring).
    for (var i = 0; i < 3; i++) {
      await tester.pump(const Duration(milliseconds: 600));
    }
    final board = find.byType(MeasuringBoard);
    const monitor = 'Path monitor · 8.8.8.8';
    expect(
      find.descendant(of: board, matching: find.text(monitor)),
      findsOneWidget,
    );
    // Its latest round trips, read out.
    expect(
      find.descendant(
        of: board,
        matching: find.bySemanticsLabel(RegExp('^$monitor: .*round trips')),
      ),
      findsOneWidget,
    );

    // Stop from the card: done, and then cleared.
    await tester.tap(find.descendant(of: board, matching: find.text('Stop')));
    await tester.pump(const Duration(seconds: 2));
    expect(
      find.descendant(of: board, matching: find.textContaining('Done ·')),
      findsWidgets,
    );
    await tester.tap(
      find.descendant(
        of: board,
        matching: find.byKey(const ValueKey('action:Clear $monitor')),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('Nothing is measuring'), findsOneWidget);
    await _end(tester);
  }, variant: both);

  testWidgets('a measurement in a target’s other tab: its tab is shown', (
    tester,
  ) async {
    await pumpApp(tester, FakeNetEngine());
    setWindow(tester, const Size(1180, 820), ratio: 2);
    await tester.pumpAndSettle();
    await tester.enterText(field.first, '1.1.1.1');
    await tester.testTextInput.receiveAction(TextInputAction.go);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Monitor').first);
    await tester.pump();
    await tester.pump(const Duration(seconds: 2));
    await tester.tap(find.text('Trace').first);
    await tester.pump(const Duration(seconds: 1));
    final monitor = _live.listed.firstWhere(
      (t) => t.liveLabel == 'Path monitor · 1.1.1.1',
    );
    expect(_live.isShown(monitor), isFalse);
    _live.open(monitor);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 500));
    expect(find.text('Pause').hitTestable(), findsOneWidget);
    expect(_live.isShown(monitor), isTrue);
    await _end(tester);
  }, variant: both);

  testWidgets('phone: Overview lists a measurement running in another tab', (
    tester,
  ) async {
    await pumpApp(tester, FakeNetEngine());
    await _pingInTools(tester, '192.0.2.1');
    // On a phone the tool covers the tabs on Android; on iOS the Tools tab
    // keeps it while Overview is shown.
    if (!_live.isShown(_live.listed.single)) fail('Ping is not on screen');
    await tester.binding.handlePopRoute(); // Android: back to the tabs
    await tester.pumpAndSettle();
    await tester.tap(find.text('Overview').first);
    await tester.pumpAndSettle();
    expect(find.byType(LiveStrip), findsOneWidget);
    expect(find.text('Ping · 192.0.2.1'), findsOneWidget);
    await tester.tap(find.text('Ping · 192.0.2.1'));
    await tester.pumpAndSettle();
    expect(find.text('Stop').hitTestable(), findsOneWidget);
    await _end(tester);
  }, variant: both);
}
