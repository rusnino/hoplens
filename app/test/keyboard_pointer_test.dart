// A hardware keyboard and a pointer (an iPad's, a tablet's, a Mac's):
// ⌘R / Ctrl+R runs the page's main action, Esc stops it, a secondary click
// opens a hop's actions — docs/ux/screen-sizes.md, item 5.
import 'package:flutter/gestures.dart' show PointerDeviceKind, kSecondaryButton;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart' show Size, SizedBox;
import 'package:flutter_test/flutter_test.dart';
import 'package:hoplens/about/report_problem.dart';
import 'package:hoplens/bandwidth/saved_servers.dart';
import 'package:hoplens/wol/wake_devices.dart';
import 'package:hoplens/doctor/doctor_baseline.dart';
import 'package:hoplens/workspace/workspace_targets.dart';
import 'package:hoplens/history/history_store.dart';
import 'package:hoplens/home/saved_targets.dart';
import 'package:hoplens/lookup/dns_settings.dart';
import 'package:hoplens/net/run_network.dart';
import 'package:hoplens/ui/adaptive.dart' show debugResetKeyCommands;
import 'package:hoplens/ui/live.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'fake_net_engine.dart';
import 'tours.dart';
import 'widget_test.dart' show apple, both, field, goBack, openTool, pumpApp;

/// ⌘R on iOS, Ctrl+R on Android; [other] the one the platform does not use.
Future<void> _runAgain(WidgetTester tester, {bool other = false}) async {
  final mod = apple != other
      ? LogicalKeyboardKey.metaLeft
      : LogicalKeyboardKey.controlLeft;
  await tester.sendKeyDownEvent(mod);
  await tester.sendKeyEvent(LogicalKeyboardKey.keyR);
  await tester.sendKeyUpEvent(mod);
  await tester.pump();
}

Future<void> _esc(WidgetTester tester) async {
  await tester.sendKeyEvent(LogicalKeyboardKey.escape);
  await tester.pump();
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
    LiveMeasurements.instance.reset();
    readDevice = () async => (system: 'iOS 27.1', model: 'iPhone14,2');
    SharedPreferences.setMockInitialValues({
      'localNetworkExplained': true,
      'scanNoticeAccepted': true,
    });
  });

  testWidgets('⌘R / Ctrl+R starts, Esc stops', (tester) async {
    await openTool(tester, 'Ping');
    await tester.enterText(field.first, '192.0.2.1');
    // The other platform's shortcut does nothing.
    await _runAgain(tester, other: true);
    expect(find.text('Stop'), findsNothing);

    await _runAgain(tester);
    await tester.pump(const Duration(seconds: 2));
    expect(find.text('Stop'), findsOneWidget);
    await _esc(tester);
    await tester.pump(const Duration(seconds: 1));
    await tester.pumpAndSettle();
    expect(find.text('Stop'), findsNothing);
    expect(HistoryStore.instance.entries.single.tool, 'ping');
  }, variant: both);

  testWidgets('only the page in front answers', (tester) async {
    await pumpApp(tester, FakeNetEngine());
    setWindow(tester, const Size(1180, 820), ratio: 2);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Tools'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Path monitor'));
    await tester.pumpAndSettle();
    await tester.enterText(field.last, 'example.com');
    await _runAgain(tester);
    await tester.pump(const Duration(seconds: 2));
    expect(find.text('Pause'), findsOneWidget);

    // Another tool beside the list: the monitor keeps on, out of sight,
    // and Esc is not for it.
    await tester.tap(find.text('Ping').first);
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    await _esc(tester);
    expect(LiveMeasurements.instance.running, 1);
    // Closing the app ends it.
    await tester.pumpWidget(const SizedBox());
    await tester.pump(const Duration(seconds: 3));
  }, variant: both);

  testWidgets('iPadOS key commands: the page in front named and run', (
    tester,
  ) async {
    // AppDelegate.swift lists ⌘R and Esc in the menu bar under the page's
    // own words and runs them through this channel.
    debugResetKeyCommands();
    const channel = MethodChannel('hoplens/keys');
    final messenger = tester.binding.defaultBinaryMessenger;
    final sent = <Object?>[];
    messenger.setMockMethodCallHandler(channel, (call) async {
      if (call.method == 'front') sent.add(call.arguments);
      return null;
    });
    addTearDown(() => messenger.setMockMethodCallHandler(channel, null));
    Future<void> fromMenu(String method) async {
      await messenger.handlePlatformMessage(
        'hoplens/keys',
        const StandardMethodCodec().encodeMethodCall(MethodCall(method)),
        (_) {},
      );
      await tester.pump();
    }

    await openTool(tester, 'Ping');
    await tester.enterText(field.first, '192.0.2.1');
    await tester.pump();
    expect(sent.last, {'run': 'Start', 'stop': null});
    // Stop is not in front: nothing happens.
    await fromMenu('stop');
    expect(find.text('Stop'), findsNothing);

    await fromMenu('run');
    await tester.pump(const Duration(seconds: 2));
    expect(find.text('Stop'), findsOneWidget);
    expect(sent.last, {'run': null, 'stop': 'Stop'});
    await fromMenu('stop');
    await tester.pump(const Duration(seconds: 1));
    await tester.pumpAndSettle();
    expect(find.text('Stop'), findsNothing);
    expect(HistoryStore.instance.entries.single.tool, 'ping');
    expect((sent.last as Map)['run'], isNotNull);

    // Back on the Tools list: no page with an action in front.
    await goBack(tester);
    expect(sent.last, {'run': null, 'stop': null});
  }, variant: TargetPlatformVariant.only(TargetPlatform.iOS));

  testWidgets('a secondary click opens a hop’s actions', (tester) async {
    await openTool(tester, 'Traceroute');
    await runTool(tester, 'Traceroute');
    await tester.tap(
      find.text('10.20.0.1').first,
      buttons: kSecondaryButton,
      kind: PointerDeviceKind.mouse,
    );
    await tester.pumpAndSettle();
    expect(find.text('Ping this hop'), findsOneWidget);
  }, variant: both);
}
