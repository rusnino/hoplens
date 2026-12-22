// Large text, screen reader labels and tap targets on every screen, with the
// Android (Material) and the iOS (Cupertino) UI — docs/ux/ux-review.md §6.
import 'dart:convert';

import 'package:flutter/foundation.dart';

import 'dart:ui' show Tristate;

import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart'
    show Navigator, Scrollable, Semantics, ValueKey;
import 'package:flutter_test/flutter_test.dart';
import 'package:hoplens/history/compare_screen.dart';
import 'package:hoplens/about/report_problem.dart';
import 'package:hoplens/history/history_store.dart';
import 'package:hoplens/net/run_network.dart';
import 'package:hoplens/bandwidth/saved_servers.dart';
import 'package:hoplens/wol/wake_devices.dart';
import 'package:hoplens/doctor/doctor_baseline.dart';
import 'package:hoplens/workspace/workspace_targets.dart';
import 'package:hoplens/home/saved_targets.dart';
import 'package:hoplens/lookup/dns_settings.dart';
import 'package:hoplens/main.dart';
import 'package:hoplens/share/report.dart';
import 'package:hoplens/ui/live.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'fake_net_engine.dart';
import 'tours.dart';
import 'widget_test.dart'
    show
        FakeNotices,
        both,
        field,
        goBack,
        openTool,
        pumpApp,
        scrollToolsTo,
        tapChoice;

const _tools = tourTools;

bool get _apple => debugDefaultTargetPlatformOverride == TargetPlatform.iOS;

/// An iPhone SE (375 pt): the narrowest screen the app supports.
void _narrow(WidgetTester tester) {
  tester.view.physicalSize = const Size(750, 1334);
  tester.view.devicePixelRatio = 2;
}

Future<void> _run(WidgetTester tester, String tool) => runTool(tester, tool);

/// Bandwidth › Servers nearby, with the fake network's two servers.
Future<void> _openNearby(WidgetTester tester) async {
  await openTool(tester, 'Bandwidth');
  await tester.tap(find.text('Servers nearby'));
  await tester.pumpAndSettle();
  expect(find.text('2 xfr servers on this network'), findsOneWidget);
}

Future<void> _scrollAll(WidgetTester tester) => scrollAll(tester);

/// Tappable nodes a screen reader would announce without a name. Flutter's
/// Cupertino back button keeps its "Back" label on a child node, which
/// VoiceOver reads, so a labelled child counts.
List<String> _unlabeledTapTargets(WidgetTester tester) {
  final found = <String>[];
  bool labelled(SemanticsNode n) {
    final d = n.getSemanticsData();
    // Selectable text carries its words as the value.
    if (d.label.isNotEmpty || d.tooltip.isNotEmpty || d.value.isNotEmpty) {
      return true;
    }
    var any = false;
    n.visitChildren((c) {
      any = any || labelled(c);
      return !any;
    });
    return any;
  }

  void visit(SemanticsNode n) {
    final d = n.getSemanticsData();
    final tappable =
        d.hasAction(SemanticsAction.tap) ||
        d.hasAction(SemanticsAction.longPress);
    // A node merged into its parent is read as part of the parent.
    if (tappable && !n.isInvisible && !n.isMergedIntoParent && !labelled(n)) {
      found.add('$n');
    }
    n.visitChildren((c) {
      visit(c);
      return true;
    });
  }

  for (final view in tester.binding.renderViews) {
    final root = view.owner?.semanticsOwner?.rootSemanticsNode;
    if (root != null) visit(root);
  }
  return found;
}

Future<void> _checkGuidelines(WidgetTester tester) async {
  expect(_unlabeledTapTargets(tester), isEmpty);
  if (_apple) {
    // Apple's own controls (sliding segmented control, the text field's
    // clear button) and colours (secondary labels, inactive tabs) are below
    // the generic thresholds by design; the HIG governs them.
    return;
  }
  await expectLater(tester, meetsGuideline(labeledTapTargetGuideline));
  await expectLater(tester, meetsGuideline(androidTapTargetGuideline));
  await expectLater(tester, meetsGuideline(textContrastGuideline));
}

/// Overview with two favourites, one named, then Edit.
Future<void> _openFavourites(WidgetTester tester) async {
  SharedPreferences.setMockInitialValues({
    'localNetworkExplained': true,
    'favouriteTargets': ['nas.lan', '192.168.1.1'],
    'favouriteNames': '{"192.168.1.1":"Club router"}',
  });
  await pumpApp(tester, FakeNetEngine());
  await tester.pumpAndSettle();
  await tester.tap(find.text('Edit'));
  await tester.pumpAndSettle();
}

/// Overview with two measurements left with Back: a bandwidth test done
/// since and a path monitor still running.
Future<void> _leaveTwo(WidgetTester tester) async {
  await openTool(tester, 'Bandwidth');
  await tester.enterText(field.first, '192.168.1.10');
  await tester.tap(find.text('Start test'));
  await tester.pump();
  await tester.pump(const Duration(seconds: 1));
  await goBack(tester);
  await scrollToolsTo(tester, 'Path monitor');
  await tester.tap(find.text('Path monitor'));
  await tester.pumpAndSettle();
  await tester.enterText(field, '192.0.2.1');
  await tester.tap(find.text('Start'));
  await tester.pump();
  await tester.pump(const Duration(seconds: 2));
  await goBack(tester);
  await tester.pump(const Duration(seconds: 10)); // the 10-s test ends
  await tester.pumpAndSettle();
  await tester.pump(const Duration(seconds: 7)); // its notice goes
  await tester.tap(find.text('Overview'));
  await tester.pumpAndSettle();
  expect(find.textContaining('Done · '), findsOneWidget);
  expect(find.text('Stop'), findsOneWidget);
}

/// Stops the monitor left running, so no round is still waiting.
Future<void> _stopLeft(WidgetTester tester) async {
  await tester.ensureVisible(find.text('Stop'));
  await tester.pumpAndSettle();
  await tester.tap(find.text('Stop'));
  await tester.pump(const Duration(seconds: 2));
  await tester.pumpAndSettle();
  await tester.pump(const Duration(seconds: 7)); // a notice goes
}

/// Two traceroutes to compare: the path changed at hop 3, a hop went silent.
Future<void> _openCompare(WidgetTester tester) async {
  Report trace(int minute, List<String?> hops, double avg) => Report(
    tool: 'traceroute',
    title: 'Traceroute',
    target: 'example.com',
    appVersion: '1.0.0',
    time: DateTime(2026, 12, 14, 10, minute),
    network: const RunNetwork(kind: 'Wi-Fi', asn: 64511, asName: 'EXAMPLE'),
    json: {
      'hops': [
        for (var i = 0; i < hops.length; i++)
          {
            'ttl': i + 1,
            'loss_pct': hops[i] == null ? 100.0 : 0.0,
            'avg_ms': i == hops.length - 1 ? avg : 4.0,
            'responders': [
              if (hops[i] != null) {'address': hops[i]},
            ],
          },
      ],
    },
  );
  await tester.pumpWidget(
    HopLensApp(
      engine: FakeNetEngine(),
      home: CompareScreen(
        earlier: trace(0, [
          '192.168.1.1',
          '10.20.0.1',
          '198.51.100.17',
          '93.184.215.14',
        ], 18),
        later: trace(30, [
          '192.168.1.1',
          null,
          '198.51.100.99',
          '93.184.215.14',
        ], 31),
      ),
    ),
  );
  await tester.pumpAndSettle();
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
    // No platform side in tests: a call to it would never return.
    readDevice = () async => (system: 'iOS 27.1', model: 'iPhone14,2');
    SharedPreferences.setMockInitialValues({
      'localNetworkExplained': true,
      'scanNoticeAccepted': true,
    });
  });

  group('200% text on a 375-pt screen lays out without overflow', () {
    setUp(() {
      final binding = TestWidgetsFlutterBinding.instance;
      binding.platformDispatcher.textScaleFactorTestValue = 2.0;
      addTearDown(binding.platformDispatcher.clearTextScaleFactorTestValue);
    });

    for (final tool in _tools) {
      testWidgets(tool, (tester) async {
        await openTool(tester, tool);
        _narrow(tester);
        await tester.pumpAndSettle();
        await _run(tester, tool);
        await _scrollAll(tester);
      }, variant: both);
    }
    for (final tool in androidTourTools) {
      testWidgets(tool, (tester) async {
        await openTool(tester, tool);
        _narrow(tester);
        await tester.pumpAndSettle();
        await _scrollAll(tester);
      }, variant: TargetPlatformVariant.only(TargetPlatform.android));
    }

    testWidgets('Path MTU › a black hole located hop by hop', (tester) async {
      await openTool(
        tester,
        'Path MTU',
        engine: FakeNetEngine()..mtuBlackHole = true,
      );
      _narrow(tester);
      await tester.pumpAndSettle();
      await _run(tester, 'Path MTU');
      // Scrolling lays out every row, the hop-by-hop list included.
      await _scrollAll(tester);
    }, variant: both);

    testWidgets('Traceroute › All paths with its graph', (tester) async {
      await openTool(tester, 'Traceroute');
      _narrow(tester);
      await tapChoice(tester, 'All paths');
      await tester.pumpAndSettle();
      await _run(tester, 'Traceroute');
      expect(find.text('Paths'), findsOneWidget);
      await _scrollAll(tester);
    }, variant: both);

    testWidgets('Bandwidth › Servers nearby', (tester) async {
      await _openNearby(tester);
      _narrow(tester);
      await tester.pumpAndSettle();
      await _scrollAll(tester);
    }, variant: both);

    testWidgets('TLS check › versions and ciphers of an old router', (
      tester,
    ) async {
      final engine = FakeNetEngine();
      await openTool(tester, 'TLS check', engine: engine);
      _narrow(tester);
      await tester.enterText(field.first, '192.168.1.1');
      await tester.testTextInput.receiveAction(TextInputAction.go);
      await tester.pumpAndSettle();
      const ask = 'Check which versions and ciphers it accepts';
      await tester.scrollUntilVisible(
        find.text(ask),
        100,
        scrollable: find.byType(Scrollable).hitTestable().first,
      );
      // Clear of the Check again button.
      await tester.ensureVisible(find.text(ask));
      await tester.pumpAndSettle();
      await tester.tap(find.text(ask));
      await tester.pumpAndSettle();
      expect(engine.tlsAsked, ['192.168.1.1']);
      expect(find.text('Weak versions or ciphers'), findsOneWidget);
      await _scrollAll(tester);
    }, variant: both);

    testWidgets('Network doctor › saved runs and a computer\'s run', (
      tester,
    ) async {
      final engine = FakeNetEngine();
      final mac = jsonEncode({
        'format': 'hoplens-doctor/1',
        'time': '2026-12-16 19:58 +0500',
        'host_name': 'ruslans-macbook-pro',
        'os': 'macOS 27.2.1',
        'steps': [
          {
            'layer': 'dns',
            'status': 'fail',
            'summary':
                'the system\'s DNS server (192.168.1.1) does not '
                'resolve names (timed out)',
            'details': <String>[],
            'advice': 'Restart the router.',
            'elapsed_ms': 2000,
          },
        ],
        'facts': {
          'interfaces': [
            {
              'name': 'en0',
              'addresses': ['192.168.1.5/24', '2a02:6b8:1:2::5/64'],
            },
          ],
          'gateway': '192.168.1.1',
          'proxy': ['system proxy auto-config (PAC) http://wpad.example/p.pac'],
        },
        'verdict': {
          'layer': 'dns',
          'status': 'fail',
          'text': 'DNS: the system\'s DNS server does not resolve names.',
        },
      });
      await DoctorBaseline.instance.save(
        mac,
        DateTime(2026, 12, 16, 19, 58),
        network: 'ruslans-macbook-pro',
        gateway: '192.168.1.1',
        file: true,
      );
      await DoctorBaseline.instance.save(
        mac,
        DateTime(2026, 12, 17, 9, 12),
        network: 'Wi-Fi · KAZAKHTELECOM-AS',
        kind: 'Wi-Fi',
        gateway: '192.168.100.1',
      );
      await openTool(tester, 'Network doctor', engine: engine);
      _narrow(tester);
      await tester.pumpAndSettle();
      Future<void> tap(String text, {double delta = 100}) async {
        await tester.scrollUntilVisible(
          find.text(text),
          delta,
          scrollable: find.byType(Scrollable).hitTestable().first,
        );
        await tester.ensureVisible(find.text(text));
        await tester.pumpAndSettle();
        await tester.tap(find.text(text));
        await tester.pumpAndSettle();
      }

      await tap('Saved runs');
      await _scrollAll(tester);
      await tap('ruslans-macbook-pro', delta: -100);
      expect(find.text('DNS fails'), findsOneWidget);
      await _scrollAll(tester);
    }, variant: both);

    testWidgets('Compare two runs', (tester) async {
      await _openCompare(tester);
      _narrow(tester);
      await tester.pumpAndSettle();
      await _scrollAll(tester);
    }, variant: both);

    testWidgets('Edit favourites and the rename dialog', (tester) async {
      await _openFavourites(tester);
      _narrow(tester);
      await tester.pumpAndSettle();
      await _scrollAll(tester);
      await tester.tap(find.text('Club router'));
      await tester.pumpAndSettle();
      expect(find.text('Name this favourite'), findsOneWidget);
    }, variant: both);

    testWidgets('A measurement left with Back: the offer and the notice', (
      tester,
    ) async {
      FakeNotices(tester, permission: 'undetermined');
      await openTool(tester, 'Bandwidth');
      _narrow(tester);
      await tester.pumpAndSettle();
      await tester.enterText(field.first, '192.168.1.10');
      await tester.ensureVisible(find.text('Start test'));
      await tester.tap(find.text('Start test'));
      await tester.pump();
      await tester.pump(const Duration(seconds: 1));
      await goBack(tester);
      await tester.pump(const Duration(milliseconds: 500));
      await tester.pumpAndSettle();
      expect(find.text('Tell you when it ends?'), findsOneWidget);
      await tester.tap(find.text('Not now'));
      await tester.pumpAndSettle();
      await tester.pump(const Duration(seconds: 10));
      await tester.pumpAndSettle();
      await tester.pump(const Duration(seconds: 7)); // the notice goes
    }, variant: both);

    testWidgets('Overview › measurements left with Back', (tester) async {
      await _leaveTwo(tester);
      _narrow(tester);
      await tester.pumpAndSettle();
      await _stopLeft(tester);
    }, variant: both);

    testWidgets('Overview, History and the target screen', (tester) async {
      await pumpApp(tester, FakeNetEngine());
      _narrow(tester);
      await tester.pumpAndSettle();
      await _scrollAll(tester);
      await tester.tap(find.text('History'));
      await tester.pumpAndSettle();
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
      await _scrollAll(tester);
    }, variant: both);
  });

  group('screen reader labels, tap targets and contrast', () {
    for (final tool in _tools) {
      testWidgets(tool, (tester) async {
        final semantics = tester.ensureSemantics();
        await openTool(tester, tool);
        await _run(tester, tool);
        await _checkGuidelines(tester);
        semantics.dispose();
      }, variant: both);
    }
    for (final tool in androidTourTools) {
      testWidgets(tool, (tester) async {
        final semantics = tester.ensureSemantics();
        await openTool(tester, tool);
        await _checkGuidelines(tester);
        semantics.dispose();
      }, variant: TargetPlatformVariant.only(TargetPlatform.android));
    }

    testWidgets('Overview › measurements left with Back', (tester) async {
      final semantics = tester.ensureSemantics();
      await _leaveTwo(tester);
      await _checkGuidelines(tester);
      expect(find.bySemanticsLabel(RegExp('1 measuring')), findsWidgets);
      await _stopLeft(tester);
      semantics.dispose();
    }, variant: both);

    testWidgets('Overview and the target screen', (tester) async {
      final semantics = tester.ensureSemantics();
      await pumpApp(tester, FakeNetEngine());
      await tester.pumpAndSettle();
      await _checkGuidelines(tester);
      await tester.enterText(field.first, 'example.com');
      await tester.testTextInput.receiveAction(TextInputAction.go);
      await tester.pumpAndSettle();
      await _checkGuidelines(tester);
      semantics.dispose();
    }, variant: both);
  });

  testWidgets('Path MTU › black hole: each hop reads as one', (tester) async {
    final semantics = tester.ensureSemantics();
    await openTool(
      tester,
      'Path MTU',
      engine: FakeNetEngine()..mtuBlackHole = true,
    );
    await _run(tester, 'Path MTU');
    await _checkGuidelines(tester);
    expect(
      find.bySemanticsLabel(RegExp(r'^2\n10\.20\.0\.1\n1429 bytes pass$')),
      findsOneWidget,
    );
    expect(
      find.bySemanticsLabel(RegExp(r'^3\nno reply\nnot answering$')),
      findsOneWidget,
    );
    semantics.dispose();
  }, variant: both);

  testWidgets('Traceroute › All paths: the graph is read out', (tester) async {
    final semantics = tester.ensureSemantics();
    await openTool(tester, 'Traceroute');
    await tapChoice(tester, 'All paths');
    await tester.pumpAndSettle();
    await _run(tester, 'Traceroute');
    await _checkGuidelines(tester);
    expect(
      find.bySemanticsLabel(
        RegExp(r'^Path graph, \d+ hops\. Hop 4: 2 routers, '),
      ),
      findsOneWidget,
    );
    semantics.dispose();
  }, variant: both);

  testWidgets('Edit favourites: labels and contrast', (tester) async {
    final semantics = tester.ensureSemantics();
    await _openFavourites(tester);
    await _checkGuidelines(tester);
    // Each row reads as its name and address, with the moves on it.
    final row = tester.getSemantics(find.text('Club router'));
    expect(row.label, 'Club router\n192.168.1.1');
    expect(
      row.getSemanticsData().customSemanticsActionIds,
      contains(
        CustomSemanticsAction.getIdentifier(
          const CustomSemanticsAction(label: 'Move up'),
        ),
      ),
    );
    // "Edit" alone says nothing; the header button names what it edits.
    Navigator.of(tester.element(find.text('Club router'))).pop();
    await tester.pumpAndSettle();
    expect(find.bySemanticsLabel('Edit favourites'), findsOneWidget);
    semantics.dispose();
  }, variant: both);

  testWidgets('Servers nearby: labels and contrast', (tester) async {
    final semantics = tester.ensureSemantics();
    await _openNearby(tester);
    await _checkGuidelines(tester);
    semantics.dispose();
  }, variant: both);

  testWidgets('Compare two runs: labels and contrast', (tester) async {
    final semantics = tester.ensureSemantics();
    await _openCompare(tester);
    await _checkGuidelines(tester);
    // Every changed row says what changed in words.
    await tester.scrollUntilVisible(
      find.text('Hop 3'),
      200,
      scrollable: find.byType(Scrollable).first,
    );
    expect(
      find.bySemanticsLabel(
        RegExp(r'^Hop 3\n198\.51\.100\.17\n198\.51\.100\.99\nchanged$'),
      ),
      findsOneWidget,
    );
    expect(
      find.bySemanticsLabel(RegExp(r'^Avg\n18 ms\n31 ms\nworse$')),
      findsOneWidget,
    );
    semantics.dispose();
  }, variant: both);

  testWidgets('History, a saved result and About', (tester) async {
    final semantics = tester.ensureSemantics();
    FakeNotices(tester, permission: 'denied'); // About › Notifications
    await openTool(tester, 'Ping');
    await _run(tester, 'Ping'); // Stop saves it to History
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    await tester.tap(find.text('History'));
    await tester.pumpAndSettle();
    await _checkGuidelines(tester);
    await tester.tap(find.textContaining('192.0.2.1').first);
    await tester.pumpAndSettle();
    await _checkGuidelines(tester);

    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    await tester.tap(find.text('Overview'));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('action:About HopLens')));
    await tester.pumpAndSettle();
    expect(find.text('When a measurement ends'), findsOneWidget);
    await _checkGuidelines(tester);
    await tester.ensureVisible(find.text('Report a problem'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Report a problem'));
    await tester.pumpAndSettle();
    expect(find.text('Report a problem on GitHub'), findsOneWidget);
    await _checkGuidelines(tester);
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    semantics.dispose();
  }, variant: both);

  testWidgets('Large windows: the rail and the iPad sidebar', (tester) async {
    final semantics = tester.ensureSemantics();
    await pumpApp(tester, FakeNetEngine());
    setWindow(tester, const Size(1180, 820), ratio: 2);
    await tester.pumpAndSettle();
    await _checkGuidelines(tester);
    // Each section reads as a button (a tab of the rail on Android), the
    // open one as selected.
    final tools = tester.getSemantics(
      find.bySemanticsLabel(RegExp(r'^Tools($|\n)')),
    );
    expect(tools.flagsCollection.isSelected, Tristate.isFalse);
    expect(tools.getSemanticsData().hasAction(SemanticsAction.tap), isTrue);
    if (_apple) expect(tools.flagsCollection.isButton, isTrue);
    final overview = tester.getSemantics(
      find.bySemanticsLabel(RegExp(r'^Overview($|\n)')).first,
    );
    expect(overview.flagsCollection.isSelected, Tristate.isTrue);
    await tester.tap(find.text('Tools'));
    await tester.pumpAndSettle();
    await _checkGuidelines(tester);
    // The list beside the open tool: its row reads as selected.
    await tester.tap(find.text('Ping'));
    await tester.pumpAndSettle();
    await _checkGuidelines(tester);
    final row = tester.getSemantics(
      find
          .ancestor(of: find.text('Ping'), matching: find.byType(Semantics))
          .first,
    );
    expect(row.flagsCollection.isSelected, Tristate.isTrue);

    // What is measuring, in the sidebar or the rail and on Overview's
    // dashboard: a monitor left running.
    await tester.tap(find.text('Overview').first);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Monitor path to 8.8.8.8'));
    await tester.pump();
    for (var i = 0; i < 4; i++) {
      await tester.pump(const Duration(seconds: 1));
    }
    await tester.binding.handlePopRoute();
    for (var i = 0; i < 3; i++) {
      await tester.pump(const Duration(milliseconds: 600));
    }
    await _checkGuidelines(tester);
    expect(
      find.bySemanticsLabel('Stop Path monitor · 8.8.8.8'),
      findsOneWidget,
    );
    expect(
      find.bySemanticsLabel(RegExp(r'^Path monitor · 8\.8\.8\.8: ')),
      findsOneWidget,
    );
    LiveMeasurements.instance.stop(LiveMeasurements.instance.listed.single);
    await tester.pump(const Duration(seconds: 2));

    // A target: a hop's details beside the hops.
    await tester.tap(find.text('Overview').first);
    await tester.pumpAndSettle();
    await tester.enterText(field.first, '1.1.1.1');
    await tester.testTextInput.receiveAction(TextInputAction.go);
    await tester.pumpAndSettle();
    await tester.tap(find.text('10.20.0.1').first);
    await tester.pumpAndSettle();
    await _checkGuidelines(tester);
    semantics.dispose();
  }, variant: both);

  testWidgets('A measurement left with Back: the offer and the notice', (
    tester,
  ) async {
    final semantics = tester.ensureSemantics();
    FakeNotices(tester, permission: 'undetermined');
    await openTool(tester, 'Bandwidth');
    await tester.enterText(field.first, '192.168.1.10');
    await tester.tap(find.text('Start test'));
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    await goBack(tester);
    await tester.pump(const Duration(milliseconds: 500));
    await tester.pumpAndSettle();
    expect(find.text('Tell you when it ends?'), findsOneWidget);
    await _checkGuidelines(tester);
    await tester.tap(find.text('Not now'));
    await tester.pumpAndSettle();

    await tester.pump(const Duration(seconds: 10));
    await tester.pumpAndSettle();
    expect(
      find.bySemanticsLabel(RegExp(r'^xfr · 192\.168\.1\.10')),
      findsWidgets,
    );
    await _checkGuidelines(tester);
    await tester.pump(const Duration(seconds: 7)); // the notice goes
    semantics.dispose();
  }, variant: both);

  testWidgets('charts and verdicts are read out', (tester) async {
    final semantics = tester.ensureSemantics();
    await openTool(tester, 'Ping');
    await tester.enterText(field, 'example.com');
    await tester.tap(find.text('Start'));
    for (var i = 0; i < 4; i++) {
      await tester.pump(const Duration(seconds: 1));
    }
    expect(
      find.bySemanticsLabel(
        RegExp(r'^Latency chart: \d+ probes, from [\d.]+ to [\d.]+ ms'),
      ),
      findsOneWidget,
    );
    await tester.tap(find.text('Stop'));
    await tester.pump(const Duration(seconds: 2));
    semantics.dispose();
  }, variant: both);

  testWidgets('path monitor: sparklines and the verdict', (tester) async {
    final semantics = tester.ensureSemantics();
    await openTool(tester, 'Path monitor');
    await tester.enterText(field, 'example.com');
    await tester.tap(find.text('Start'));
    for (var i = 0; i < 12; i++) {
      await tester.pump(const Duration(seconds: 1));
    }
    expect(
      find.bySemanticsLabel(RegExp(r'^Hop 1 history: \d+ rounds')),
      findsOneWidget,
    );
    // The verdict card is one node that starts with its severity.
    expect(
      find.bySemanticsLabel(RegExp(r'^(Good|Warning|Problem|Note)\n')),
      findsWidgets,
    );
    await tester.tap(find.text('Pause'));
    await tester.pump(const Duration(seconds: 2));
    semantics.dispose();
  }, variant: both);
}
