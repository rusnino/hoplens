// Every screen at the window sizes HopLens meets: small and large phones,
// phones in landscape, foldables and tablets — docs/ux/screen-sizes.md.
// A screen that overflows fails the test (Flutter reports it as an error);
// one whose controls slide out of reach fails where the tour taps them.
import 'package:cupertino_ui/cupertino_ui.dart'
    show
        CupertinoNavigationBarBackButton,
        CupertinoSliverNavigationBar,
        CupertinoTabBar;
import 'package:flutter/widgets.dart'
    show EdgeInsets, Scrollable, Size, SizedBox, ValueKey;
import 'package:material_ui/material_ui.dart'
    show BackButton, NavigationBar, NavigationRail, TabBar;
import 'package:flutter_test/flutter_test.dart';
import 'package:hoplens/about/report_problem.dart';
import 'package:hoplens/bandwidth/saved_servers.dart';
import 'package:hoplens/history/history_store.dart';
import 'package:hoplens/home/saved_targets.dart';
import 'package:hoplens/lookup/dns_settings.dart';
import 'package:hoplens/lookup/lookup_screen.dart';
import 'package:hoplens/monitor/path_monitor_screen.dart';
import 'package:hoplens/net/run_network.dart';
import 'package:hoplens/ui/adaptive.dart' show readableWidth;
import 'package:hoplens/ui/live.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'fake_net_engine.dart';
import 'tours.dart';
import 'widget_test.dart'
    show apple, both, field, openTool, pumpApp, tapAction, tapChoice;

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
    await tapChoice(tester, 'All paths');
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

  // The rail, the sidebar and the list beside a page, with large text.
  group('1280 × 800 tablet with 200% text', () {
    setUp(() {
      final binding = TestWidgetsFlutterBinding.instance;
      binding.platformDispatcher.textScaleFactorTestValue = 2.0;
      addTearDown(binding.platformDispatcher.clearTextScaleFactorTestValue);
    });
    _tours((
      name: '1280 × 800 tablet',
      size: const Size(1280, 800),
      insets: const EdgeInsets.only(top: 24, bottom: 20),
    ));
  });

  group('small phones and landscape', () {
    setUp(() {
      final binding = TestWidgetsFlutterBinding.instance;
      binding.platformDispatcher.textScaleFactorTestValue = 2.0;
      addTearDown(binding.platformDispatcher.clearTextScaleFactorTestValue);
    });

    testWidgets('choices that do not fit become a menu', (tester) async {
      await openTool(tester, 'Traceroute');
      await _in(tester, _phones.first);
      final menu = find.byKey(const ValueKey('choice-menu'));
      expect(menu, findsWidgets);
      expect(find.text('All paths'), findsNothing); // not a segment now
      expect(
        find.bySemanticsLabel(RegExp(r'^Paths: Single path$')),
        findsOneWidget,
      );
      await tester.tap(menu.first);
      await tester.pumpAndSettle();
      expect(find.text('Paths'), findsOneWidget); // the list's title
      await tester.tap(find.text('All paths').last);
      await tester.pumpAndSettle();
      expect(find.bySemanticsLabel(RegExp(r'^Paths: All paths$')), findsOne);
    }, variant: both);

    testWidgets('more than two bar actions: the rest under More', (
      tester,
    ) async {
      await openTool(tester, 'Bandwidth');
      await _in(tester, _phones.first);
      await tester.enterText(field.first, '192.168.1.10'); // can be saved
      await tester.pump();
      expect(
        find.byKey(const ValueKey('action:IP version: Automatic')),
        findsNothing,
      );
      expect(find.byKey(const ValueKey('action:More')), findsOneWidget);
      await tapAction(tester, 'More');
      await tester.pumpAndSettle();
      expect(find.text('IP version: Automatic'), findsOneWidget);
      expect(find.text('Save server'), findsOneWidget);
    }, variant: both);

    testWidgets('Android: tabs that do not fit scroll', (tester) async {
      await pumpApp(tester, FakeNetEngine());
      await _in(tester, _phones.first);
      await tester.enterText(field.first, 'example.com');
      await tester.testTextInput.receiveAction(TextInputAction.go);
      await tester.pumpAndSettle();
      if (apple) {
        expect(find.byKey(const ValueKey('choice-menu')), findsWidgets);
      } else {
        expect(tester.widget<TabBar>(find.byType(TabBar)).isScrollable, true);
      }
    }, variant: both);
  });

  group('large windows', () {
    final rail = find.byType(NavigationRail);
    final bottomBar = find.byType(NavigationBar);
    final tabBar = find.byType(CupertinoTabBar);

    testWidgets('a rail on Android from 600, a sidebar on an iPad from 840', (
      tester,
    ) async {
      await pumpApp(tester, FakeNetEngine());
      expect(apple ? tabBar : bottomBar, findsOneWidget);

      // iPad mini, portrait: a rail on Android, still the tab bar on iOS.
      await _in(tester, _large[1]);
      expect(rail, apple ? findsNothing : findsOneWidget);
      expect(apple ? tabBar : bottomBar, apple ? findsOneWidget : findsNothing);

      // An iPad on its side: the sidebar, named HopLens; the page is the
      // section it shows.
      await _in(tester, _large[2]);
      if (apple) {
        expect(tabBar, findsNothing);
        expect(find.text('HopLens'), findsOneWidget);
        expect(find.text('Overview'), findsNWidgets(2)); // sidebar and title
      } else {
        expect(rail, findsOneWidget);
      }
      await tester.tap(find.text('Tools'));
      await tester.pumpAndSettle();
      expect(find.text('Traceroute'), findsOneWidget);
      await tester.tap(find.text('History'));
      await tester.pumpAndSettle();
      expect(find.text('Traceroute'), findsNothing);
    }, variant: both);

    testWidgets('pages and their state stay when the window changes', (
      tester,
    ) async {
      await pumpApp(tester, FakeNetEngine());
      await tester.enterText(field.first, 'example');
      for (final w in [_large[2], _large[1], _phones[3], _large[3]]) {
        await _in(tester, w);
        expect(find.text('example'), findsOneWidget, reason: w.name);
      }
      // iOS: a page opened in a section stays open in it.
      await tester.tap(find.text('Tools'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('DNS / WHOIS / ASN'));
      await tester.pumpAndSettle();
      for (final w in [_phones[3], _large[2]]) {
        await _in(tester, w);
        expect(find.text('Look up'), findsWidgets, reason: w.name);
      }
    }, variant: both);

    testWidgets('Tools and History: the list beside the page', (tester) async {
      await pumpApp(tester, FakeNetEngine());
      await _in(tester, _large[2]);
      await tester.tap(find.text('Tools'));
      await tester.pumpAndSettle();
      expect(find.text('Choose a tool to open it here.'), findsOneWidget);
      await tester.tap(find.text('DNS / WHOIS / ASN'));
      await tester.pumpAndSettle();
      // Beside the list, as the pane's first page: no Back.
      expect(find.text('Choose a tool to open it here.'), findsNothing);
      expect(find.text('Look up'), findsWidgets);
      expect(find.text('Traceroute').hitTestable(), findsOneWidget);
      expect(find.byType(BackButton), findsNothing);
      expect(find.byType(CupertinoNavigationBarBackButton), findsNothing);
      await tester.enterText(field.last, 'example.com');

      // Another tool replaces it; the list stays.
      await tester.tap(find.text('Ping').first);
      await tester.pumpAndSettle();
      expect(find.text('example.com'), findsNothing);
      expect(find.text('Host or IP address'), findsWidgets);

      // Android Back closes the page beside the list.
      if (!apple) {
        await tester.binding.handlePopRoute();
        await tester.pumpAndSettle();
        expect(find.text('Choose a tool to open it here.'), findsOneWidget);
        expect(find.text('Tools'), findsWidgets); // still in the app
      }
    }, variant: both);

    testWidgets('a measurement beside the list keeps on when it is replaced', (
      tester,
    ) async {
      await pumpApp(tester, FakeNetEngine());
      await _in(tester, _large[2]);
      await tester.tap(find.text('Tools'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Path monitor'));
      await tester.pumpAndSettle();
      await tester.enterText(field.last, 'example.com');
      await tester.tap(find.text('Start'));
      await tester.pump();
      await tester.pump(const Duration(seconds: 2));
      await tester.tap(find.text('Ping').first);
      await tester.pump();
      await tester.pump(const Duration(seconds: 1));
      expect(LiveMeasurements.instance.running, 1);
      await tester.tap(find.text('Overview').first);
      await tester.pump(const Duration(milliseconds: 500));
      expect(find.textContaining('Path monitor'), findsWidgets);
      // Closing the app ends it.
      await tester.pumpWidget(const SizedBox());
      await tester.pump(const Duration(seconds: 3));
    }, variant: both);

    testWidgets('the open page moves when the window changes', (tester) async {
      await pumpApp(tester, FakeNetEngine());
      await _in(tester, _large[2]);
      await tester.tap(find.text('Tools'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('DNS / WHOIS / ASN'));
      await tester.pumpAndSettle();
      await tester.enterText(field.last, 'example.com');
      final state = tester.state(find.byType(LookupScreen));

      // A phone-sized window: the page is pushed, with Back to the list.
      await _in(tester, _phones[3]);
      expect(tester.state(find.byType(LookupScreen)), same(state));
      expect(find.text('example.com'), findsOneWidget);
      expect(find.text('Traceroute'), findsNothing);
      expect(
        find.byType(apple ? CupertinoNavigationBarBackButton : BackButton),
        findsOneWidget,
      );

      // Wide again: beside the list once more.
      await _in(tester, _large[3]);
      expect(tester.state(find.byType(LookupScreen)), same(state));
      expect(find.text('Traceroute').hitTestable(), findsOneWidget);
      expect(find.text('example.com'), findsOneWidget);

      // Back on the phone, Back returns to the list.
      await _in(tester, _phones[3]);
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(find.text('Traceroute'), findsOneWidget);
      expect(find.byType(LookupScreen), findsNothing);
    }, variant: both);

    testWidgets('a page beside the list of another section waits for it', (
      tester,
    ) async {
      await pumpApp(tester, FakeNetEngine());
      await _in(tester, _large[2]);
      await tester.tap(find.text('Tools'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('DNS / WHOIS / ASN'));
      await tester.pumpAndSettle();
      await tester.enterText(field.last, 'example.com');
      await tester.tap(find.text('Overview').first);
      await tester.pumpAndSettle();

      // Narrow while on Overview: the page does not cover it.
      await _in(tester, _phones[3]);
      expect(find.byType(LookupScreen), findsNothing);
      expect(find.text('Overview'), findsOneWidget); // the tab bar's
      await tester.tap(find.text('Tools'));
      await tester.pumpAndSettle();
      expect(find.text('example.com'), findsOneWidget);
      expect(
        find.byType(apple ? CupertinoNavigationBarBackButton : BackButton),
        findsOneWidget,
      );
    }, variant: both);

    testWidgets('a measurement beside the list survives quick resizing', (
      tester,
    ) async {
      await pumpApp(tester, FakeNetEngine());
      await _in(tester, _large[2]);
      await tester.tap(find.text('Tools'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Path monitor'));
      await tester.pumpAndSettle();
      await tester.enterText(field.last, 'example.com');
      await tester.tap(find.text('Start'));
      await tester.pump();
      await tester.pump(const Duration(seconds: 2));
      final state = tester.state(find.byType(PathMonitorScreen));
      // A window dragged across the 840 line and back, frame by frame (Stage
      // Manager, a split screen's divider); then turned, unfolded.
      for (final width in [1000, 900, 860, 845, 835, 820, 800, 790]) {
        setWindow(tester, Size(width.toDouble(), 820), ratio: 2);
        await tester.pump();
      }
      for (final width in [800, 830, 850, 870, 900, 870, 838, 842, 836]) {
        setWindow(tester, Size(width.toDouble(), 820), ratio: 2);
        await tester.pump();
      }
      for (final w in [
        _large[2],
        _large[1],
        _large[3],
        _phones[3],
        _large[2],
        _landscape.last,
        _large[0],
        _large[3],
      ]) {
        setWindow(tester, w.size, insets: w.insets, ratio: 2);
        await tester.pump();
      }
      await tester.pump(const Duration(seconds: 2));
      expect(tester.state(find.byType(PathMonitorScreen)), same(state));
      expect(find.text('Pause').hitTestable(), findsOneWidget);
      expect(HistoryStore.instance.entries, isEmpty);
      await tester.tap(find.text('Pause'));
      await tester.pump(const Duration(seconds: 2));
      await tester.pumpAndSettle();
    }, variant: both);

    testWidgets('lists and forms keep a readable width', (tester) async {
      await pumpApp(tester, FakeNetEngine());
      await _in(tester, _large[3]);
      expect(tester.getSize(field.first).width, lessThan(readableWidth));
      await tester.tap(find.text('Tools'));
      await tester.pumpAndSettle();
      expect(
        tester.getSize(find.text('Traceroute')).width,
        lessThan(readableWidth),
      );
    }, variant: both);
  });

  testWidgets('iOS: no large title on a phone on its side', (tester) async {
    await pumpApp(tester, FakeNetEngine());
    final large = find.byType(CupertinoSliverNavigationBar);
    expect(large, apple ? findsOneWidget : findsNothing);
    setWindow(
      tester,
      _landscape.last.size,
      insets: _landscape.last.insets,
      ratio: 2,
    );
    await tester.pumpAndSettle();
    expect(large, findsNothing);
    // And back: the page is the same, its state kept.
    setWindow(tester, _phones[3].size, insets: _phones[3].insets, ratio: 2);
    await tester.pumpAndSettle();
    expect(large, apple ? findsOneWidget : findsNothing);
  }, variant: both);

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
