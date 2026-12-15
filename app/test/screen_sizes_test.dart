// Every screen at the window sizes HopLens meets: small and large phones,
// phones in landscape, foldables and tablets — docs/ux/screen-sizes.md.
// A screen that overflows fails the test (Flutter reports it as an error);
// one whose controls slide out of reach fails where the tour taps them.
import 'package:flutter/widgets.dart' show EdgeInsets, Scrollable, Size;
import 'package:flutter_test/flutter_test.dart';
import 'package:hoplens/about/report_problem.dart';
import 'package:hoplens/bandwidth/saved_servers.dart';
import 'package:hoplens/history/history_store.dart';
import 'package:hoplens/home/saved_targets.dart';
import 'package:hoplens/lookup/dns_settings.dart';
import 'package:hoplens/monitor/path_monitor_screen.dart';
import 'package:hoplens/net/run_network.dart';
import 'package:hoplens/ui/live.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'fake_net_engine.dart';
import 'tours.dart';
import 'widget_test.dart' show both, field, openTool, pumpApp;

/// A window: its size in logical pixels and the system's insets in it.
typedef Window = ({String name, Size size, EdgeInsets insets});

const _phones = <Window>[
  // The floor: Display Zoom, the largest Display size, Slide Over.
  (name: '320 × 568', size: Size(320, 568), insets: EdgeInsets.only(top: 20)),
  (
    name: '360 × 740 Android',
    size: Size(360, 740),
    insets: EdgeInsets.only(top: 24, bottom: 16),
  ),
  (
    name: '375 × 667 iPhone SE',
    size: Size(375, 667),
    insets: EdgeInsets.only(top: 20),
  ),
  (
    name: '402 × 874 iPhone 17',
    size: Size(402, 874),
    insets: EdgeInsets.only(top: 62, bottom: 34),
  ),
  (
    name: '440 × 956 iPhone 17 Pro Max',
    size: Size(440, 956),
    insets: EdgeInsets.only(top: 62, bottom: 34),
  ),
];

/// Compact height: a phone on its side.
const _landscape = <Window>[
  (
    name: '667 × 375 iPhone SE landscape',
    size: Size(667, 375),
    insets: EdgeInsets.zero,
  ),
  (
    name: '874 × 402 iPhone 17 landscape',
    size: Size(874, 402),
    insets: EdgeInsets.only(left: 62, right: 62, top: 20, bottom: 20),
  ),
];

/// Medium and wider: unfolded foldables, tablets, iPad windows.
const _large = <Window>[
  (
    name: '673 × 841 foldable unfolded',
    size: Size(673, 841),
    insets: EdgeInsets.only(top: 24, bottom: 16),
  ),
  (
    name: '744 × 1133 iPad mini',
    size: Size(744, 1133),
    insets: EdgeInsets.only(top: 24, bottom: 20),
  ),
  (
    name: '1180 × 820 iPad landscape',
    size: Size(1180, 820),
    insets: EdgeInsets.only(top: 24, bottom: 20),
  ),
  (
    name: '1366 × 1024 iPad 13" landscape',
    size: Size(1366, 1024),
    insets: EdgeInsets.only(top: 24, bottom: 20),
  ),
];

Future<void> _in(WidgetTester tester, Window w) async {
  setWindow(tester, w.size, insets: w.insets, ratio: 2);
  await tester.pumpAndSettle();
}

/// The tours: each tool with its results, and the screens around them.
void _tours(Window w) {
  for (final tool in tourTools) {
    testWidgets(tool, (tester) async {
      await openTool(tester, tool);
      await _in(tester, w);
      await runTool(tester, tool);
      await scrollAll(tester);
    }, variant: both);
  }

  testWidgets('Traceroute › All paths with its graph', (tester) async {
    await openTool(tester, 'Traceroute');
    await _in(tester, w);
    await tester.tap(find.text('All paths'));
    await tester.pumpAndSettle();
    await runTool(tester, 'Traceroute');
    await scrollAll(tester);
  }, variant: both);

  testWidgets('Path MTU › a black hole hop by hop', (tester) async {
    await openTool(
      tester,
      'Path MTU',
      engine: FakeNetEngine()..mtuBlackHole = true,
    );
    await _in(tester, w);
    await runTool(tester, 'Path MTU');
    await scrollAll(tester);
  }, variant: both);

  testWidgets('Overview, History, About and a target', (tester) async {
    await pumpApp(tester, FakeNetEngine());
    await _in(tester, w);
    await scrollAll(tester);
    await tester.tap(find.text('History'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Tools'));
    await tester.pumpAndSettle();
    await scrollAll(tester);
    await tester.tap(find.text('Overview'));
    await tester.pumpAndSettle();
    await tester.drag(
      find.byType(Scrollable).hitTestable().first,
      const Offset(0, 4000),
    );
    await tester.pumpAndSettle();
    await tester.enterText(field.first, 'example.com');
    await tester.testTextInput.receiveAction(TextInputAction.go);
    await tester.pumpAndSettle();
    await scrollAll(tester);
  }, variant: both);
}

void main() {
  setUp(() {
    SavedTargets.instance.reset();
    SavedServers.instance.reset();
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

  for (final w in [..._phones, ..._landscape, ..._large]) {
    group(w.name, () => _tours(w));
  }

  group('320 × 568 with 200% text', () {
    setUp(() {
      final binding = TestWidgetsFlutterBinding.instance;
      binding.platformDispatcher.textScaleFactorTestValue = 2.0;
      addTearDown(binding.platformDispatcher.clearTextScaleFactorTestValue);
    });
    _tours(_phones.first);
  });

  testWidgets('a measurement runs on while the window changes', (tester) async {
    await openTool(tester, 'Path monitor');
    await tester.enterText(field, 'example.com');
    await tester.tap(find.text('Start'));
    await tester.pump();
    await tester.pump(const Duration(seconds: 3));
    final state = tester.state(find.byType(PathMonitorScreen));

    // Rotated, unfolded, made an iPad window, back to a phone.
    for (final w in [_landscape.last, _large[0], _large[2], _phones[1]]) {
      setWindow(tester, w.size, insets: w.insets, ratio: 2);
      await tester.pump();
      await tester.pump(const Duration(seconds: 2));
      expect(
        tester.state(find.byType(PathMonitorScreen)),
        same(state),
        reason: '${w.name}: the screen was rebuilt from scratch',
      );
      expect(find.text('Pause').hitTestable(), findsOneWidget, reason: w.name);
    }
    expect(HistoryStore.instance.entries, isEmpty); // still the same session

    await tester.tap(find.text('Pause'));
    await tester.pump(const Duration(seconds: 2));
    await tester.pumpAndSettle();
    expect(HistoryStore.instance.entries.single.tool, 'monitor');
  }, variant: both);
}
