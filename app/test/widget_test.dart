import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/services.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/semantics.dart';
import 'package:clock/clock.dart';
import 'package:cupertino_ui/cupertino_ui.dart'
    show
        CupertinoButton,
        CupertinoIcons,
        CupertinoListTile,
        CupertinoNavigationBarBackButton;
import 'package:flutter_test/flutter_test.dart';
import 'package:hoplens/lookup/dns_settings.dart';
import 'package:hoplens/target/target_screen.dart' show HopMenu, HopPreview;
import 'package:hoplens/net/network_verdict.dart';
import 'package:hoplens/net/figures.dart';
import 'package:hoplens/ping/ping_screen.dart';
import 'package:hoplens/net/target_kind.dart';
import 'package:hoplens/ui/chart_axis.dart';
import 'package:hoplens/lookup/lookup_screen.dart';
import 'package:hoplens/mtu/path_mtu_screen.dart' show blackHoleWhere;
import 'package:hoplens/about/licenses_screen.dart';
import 'package:hoplens/about/report_problem.dart';
import 'package:hoplens/bandwidth/public_servers.dart';
import 'package:hoplens/history/compare.dart';
import 'package:hoplens/trace/path_graph.dart';
import 'package:hoplens/trace/path_graph_view.dart';
import 'package:hoplens/history/history_store.dart';
import 'package:hoplens/net/run_network.dart';
import 'package:hoplens/bandwidth/saved_servers.dart';
import 'package:hoplens/home/saved_targets.dart';
import 'package:hoplens/main.dart';
import 'package:hoplens/net/explain.dart';
import 'package:hoplens/share/report.dart';
import 'package:hoplens/share/report_image.dart';
import 'package:hoplens/share/share_report.dart';
import 'package:hoplens/ui/adaptive.dart' show AdaptiveSection;
import 'package:hoplens/ui/links.dart';
import 'package:hoplens/ui/live.dart';
import 'package:hoplens/ui/notify.dart';
import 'package:hoplens/wol/wake_devices.dart';
import 'package:hoplens/doctor/doctor_baseline.dart';
import 'package:hoplens/doctor/saved_runs.dart';
import 'package:hoplens/workspace/workspace_targets.dart';
import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'package:hoplens/net/nearby.dart' show LocalService, localServiceKinds;
import 'package:hoplens/net/net_engine.dart'
    show
        BlackHoleHops,
        BwProtocol,
        BwServer,
        DnsRecord,
        IfAddress,
        IpFamily,
        MtuHop,
        MultipathHop,
        NetInterface,
        PathRouter,
        ProbeKind,
        ProbeResult,
        PublicIp,
        TraceProtocol,
        errorText;

import 'fake_net_engine.dart';
import 'fake_sharer.dart';

/// Every test runs with the Android (Material 3) and the iOS (Cupertino) UI.
final both = TargetPlatformVariant(const {
  TargetPlatform.android,
  TargetPlatform.iOS,
});

bool get apple => debugDefaultTargetPlatformOverride == TargetPlatform.iOS;

/// Text input on both platforms (TextField and CupertinoTextField).
final field = find.byType(EditableText);

/// A [Figure] such as "27.5 ms": number and unit, joined by a no-break space.
Finder figure(String text) =>
    find.text(text.replaceFirst(' ', '\u00a0'), findRichText: true);

Future<void> pumpApp(WidgetTester tester, FakeNetEngine engine) async {
  tester.view.physicalSize = const Size(1170, 2532);
  tester.view.devicePixelRatio = 3;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(HopLensApp(engine: engine));
  await tester.pump();
}

/// Tools tab → [title].
Future<void> openTool(
  WidgetTester tester,
  String title, {
  FakeNetEngine? engine,
}) async {
  await pumpApp(tester, engine ?? FakeNetEngine());
  await tester.tap(find.text('Tools'));
  await tester.pumpAndSettle();
  await scrollToolsTo(tester, title);
  await tester.tap(find.text(title));
  await tester.pumpAndSettle();
}

/// Scroll the Tools list until [title] is on screen.
Future<void> scrollToolsTo(WidgetTester tester, String title) async {
  final list = find
      .ancestor(of: find.text('Traceroute'), matching: find.byType(Scrollable))
      .first;
  await tester.scrollUntilVisible(find.text(title), 100, scrollable: list);
  await tester.pumpAndSettle();
}

/// Scroll the current page until [finder] is on screen.
Future<void> scrollTo(WidgetTester tester, Finder finder) async {
  await tester.scrollUntilVisible(
    finder,
    100,
    scrollable: find.byType(Scrollable).hitTestable().first,
  );
  await tester.pumpAndSettle();
}

Future<void> tapAction(WidgetTester tester, String label) async {
  await tester.tap(find.byKey(ValueKey('action:$label')));
}

/// The navigation bar's Back button.
Future<void> goBack(WidgetTester tester) async {
  if (apple) {
    await tester.tap(find.byType(CupertinoNavigationBarBackButton).last);
  } else {
    await tester.pageBack();
  }
  await tester.pumpAndSettle();
}

/// The notifications channel answered as the platform would, with
/// [permission]; every call recorded.
class FakeNotices {
  FakeNotices(WidgetTester tester, {this.permission = 'allowed'}) {
    _tester = tester;
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      MeasurementNotices.channel,
      (call) async {
        calls.add(call);
        return switch (call.method) {
          'permission' => permission,
          'request' => granted,
          _ => null,
        };
      },
    );
    addTearDown(
      () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        MeasurementNotices.channel,
        null,
      ),
    );
  }

  late final WidgetTester _tester;
  String permission;
  bool granted = true;
  final calls = <MethodCall>[];

  List<Map<Object?, Object?>> get posted => [
    for (final c in calls)
      if (c.method == 'post') c.arguments as Map<Object?, Object?>,
  ];

  List<bool> get measuring => [
    for (final c in calls)
      if (c.method == 'measuring') c.arguments as bool,
  ];

  bool called(String method) => calls.any((c) => c.method == method);

  /// The user taps the notification posted with [id].
  Future<void> tap(int id) async {
    await _tester.binding.defaultBinaryMessenger.handlePlatformMessage(
      MeasurementNotices.channel.name,
      MeasurementNotices.channel.codec.encodeMethodCall(
        MethodCall('tapped', id),
      ),
      (_) {},
    );
  }
}

/// Taps the choice [label] of a segmented control or, where the labels do
/// not fit and it is a menu (a small phone, large text, the test font's
/// wide letters), opens the menu that lists it and picks it there.
Future<void> tapChoice(WidgetTester tester, String label) async {
  const menuKey = ValueKey('choice-menu');
  final direct = find.text(label).hitTestable();
  final onMenu = find.descendant(
    of: find.byKey(menuKey),
    matching: find.text(label),
  );
  if (direct.evaluate().isNotEmpty && onMenu.evaluate().isEmpty) {
    await tester.tap(direct.first);
    return;
  }
  // Scrolling tabs (Android's target screen on a narrow screen).
  final offscreen = find.text(label);
  if (offscreen.evaluate().isNotEmpty && onMenu.evaluate().isEmpty) {
    await tester.ensureVisible(offscreen.first);
    await tester.pumpAndSettle();
    await tester.tap(offscreen.first);
    return;
  }
  final menus = find.byKey(menuKey).hitTestable().evaluate().length;
  for (var i = 0; i < menus; i++) {
    final before = find.text(label).evaluate().length;
    await tester.tap(find.byKey(menuKey).hitTestable().at(i));
    await tester.pumpAndSettle();
    if (find.text(label).evaluate().length > before) {
      await tester.tap(find.text(label).last);
      // The sheet closes; what was chosen may start at once (a spinner that
      // never settles), so no pumpAndSettle.
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 500));
      return;
    }
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
  }
  fail('No choice "$label" on screen');
}

/// Share → [format] ("Text", "Image", "JSON file").
Future<void> shareAs(WidgetTester tester, String format) async {
  await tapAction(tester, 'Share');
  await tester.pumpAndSettle();
  await tester.tap(find.text(format));
  await tester.pumpAndSettle();
}

/// Records calls to the keep-the-screen-on channel.
List<bool> watchKeepAwake(WidgetTester tester) {
  final calls = <bool>[];
  tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
    const MethodChannel('hoplens/screen'),
    (call) async {
      if (call.method == 'keepOn') calls.add(call.arguments as bool);
      return null;
    },
  );
  return calls;
}

/// The app goes to the background for [away] and comes back, through the
/// states the platforms report on the way.
Future<void> background(WidgetTester tester, Duration away) async {
  void go(AppLifecycleState s) =>
      tester.binding.handleAppLifecycleStateChanged(s);
  go(AppLifecycleState.inactive);
  go(AppLifecycleState.hidden);
  go(AppLifecycleState.paused);
  await tester.pump(away);
  go(AppLifecycleState.hidden);
  go(AppLifecycleState.inactive);
  go(AppLifecycleState.resumed);
  await tester.pump();
}

/// Whether the toolbar action [label] can be tapped.
bool actionEnabled(WidgetTester tester, String label) {
  final action = find.byKey(ValueKey('action:$label'));
  if (apple) {
    final button = find.descendant(
      of: action,
      matching: find.byType(CupertinoButton),
    );
    return tester.widget<CupertinoButton>(button).onPressed != null;
  }
  return tester.widget<IconButton>(action).onPressed != null;
}

/// The one-time "scan only your own networks" dialog: its Scan button.
Future<void> acceptScanNotice(WidgetTester tester) async {
  expect(find.text('Scan only your own networks'), findsOneWidget);
  await tester.tap(find.text('Scan').last);
  await tester.pumpAndSettle();
}

/// Lets the iOS confirmation HUD / Android snackbar finish.
Future<void> settleNotice(WidgetTester tester) async {
  await tester.pump(const Duration(seconds: 2));
  await tester.pumpAndSettle(const Duration(seconds: 5));
}

/// A run `hoplens doctor --save` wrote on a Mac: DNS failed there.
const _macRun = '''
{"format": "hoplens-doctor/1", "time": "2026-12-16 19:58 +0500",
 "host_name": "ruslans-mac", "os": "macOS 27.2.1", "hoplens": "0.72.0",
 "duration_ms": 1234.5, "target": null,
 "steps": [
  {"layer": "gateway", "status": "ok", "summary": "192.168.1.1: 3/3 replies",
   "details": [], "elapsed_ms": 3.5},
  {"layer": "dns", "status": "fail", "summary": "no answer", "details": [],
   "advice": "Restart the router.", "elapsed_ms": 2000.0}],
 "facts": {"interfaces": [{"name": "en0", "addresses": ["192.168.1.5/24"]}],
  "vpn": [], "gateway": "192.168.1.1", "dns_servers": ["192.168.1.1"],
  "proxy": [], "public_v4": "203.0.113.7", "public_v6": null, "asn": null},
 "verdict": {"layer": "dns", "status": "fail", "text": "DNS: no answer."}}
''';

void main() {
  /// Links the app asked to open (browser, Settings).
  final opened = <Uri>[];
  late FakeSharer shared;

  setUp(() {
    opened.clear();
    sharer = shared = FakeSharer();
    SavedTargets.instance.reset();
    SavedServers.instance.reset();
    WakeDevices.instance.reset();
    DoctorBaseline.instance.reset();
    pickTextFile = () async => null;
    clipboardText = () async => null;
    WorkspaceTargets.instance.reset();
    HistoryStore.instance.reset();
    DnsSettings.instance.reset();
    RunNetworkProbe.instance.reset();
    LiveMeasurements.instance.reset();
    // No platform side in tests: a call to it would never return.
    readDevice = () async => (system: 'iOS 27.1', model: 'iPhone14,2');
    openLink = (uri) async {
      opened.add(uri);
      return true;
    };
    // The Local Network explanation has been seen; its own tests reset this.
    SharedPreferences.setMockInitialValues({'localNetworkExplained': true});
  });

  testWidgets('about: version, privacy policy and source links', (
    tester,
  ) async {
    await pumpApp(tester, FakeNetEngine());
    await tapAction(tester, 'About HopLens');
    await tester.pumpAndSettle();

    expect(find.text('Version 0.64.0'), findsOneWidget);
    await tester.tap(find.text('Privacy policy'));
    await tester.tap(find.text('Source code'));
    await tester.pump();
    expect(opened, [
      Uri.parse('https://github.com/rusnino/hoplens/blob/main/docs/privacy.md'),
      Uri.parse('https://github.com/rusnino/hoplens'),
    ]);
  }, variant: both);

  test('Rust licenses asset covers the crates linked into the app', () {
    final crates = parseRustLicenses(
      File('assets/licenses/rust.json').readAsStringSync(),
    );
    final names = {for (final c in crates) c.name};
    expect(
      names,
      containsAll(['rustls', 'ring', 'quinn', 'xfr', 'flutter_rust_bridge']),
    );
    // HopLens's own crates are under HopLens's licence, not listed.
    expect(names.where((n) => n.startsWith('hoplens')), isEmpty);
    for (final crate in crates) {
      expect(crate.licenses, isNotEmpty, reason: crate.name);
      for (final license in crate.licenses) {
        expect(license.entry.paragraphs, isNotEmpty, reason: crate.name);
      }
    }
    final ring = crates.singleWhere((c) => c.name == 'ring');
    expect({for (final l in ring.licenses) l.id}, {'Apache-2.0', 'ISC'});
  });

  testWidgets('report a problem: the bug form on GitHub, filled in', (
    tester,
  ) async {
    readDevice = () async =>
        (system: 'Android 15 (API 35)', model: 'Google Pixel 7');
    String? copied;
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        if (call.method == 'Clipboard.setData') {
          copied = (call.arguments as Map)['text'] as String;
        }
        return null;
      },
    );
    addTearDown(
      () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.platform,
        null,
      ),
    );

    // About › Report a problem: says what happens first; Cancel opens nothing.
    await pumpApp(tester, FakeNetEngine());
    await tapAction(tester, 'About HopLens');
    await tester.pumpAndSettle();
    await tester.tap(find.text('Report a problem'));
    await tester.pumpAndSettle();
    expect(find.text('Report a problem on GitHub'), findsOneWidget);
    expect(find.textContaining('Reports there are public'), findsOneWidget);
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    expect(opened, isEmpty);

    await tester.tap(find.text('Report a problem'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Open GitHub'));
    await tester.pumpAndSettle();
    final about = opened.single;
    expect(about.host, 'github.com');
    expect(about.path, '/rusnino/hoplens/issues/new');
    expect(about.queryParameters, {
      'template': 'bug.yml',
      'version': '0.64.0',
      'system': 'Android 15 (API 35)',
      'device': 'Google Pixel 7',
    });
    expect(copied, isNull);

    // Share › Report a problem: the result copied to paste, the tool named.
    opened.clear();
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    await tester.tap(find.text('Tools'));
    await tester.pumpAndSettle();
    await tapChoice(tester, 'Ping');
    await tester.pumpAndSettle();
    await tester.enterText(field, 'example.com');
    await tester.tap(find.text('Start'));
    await tester.pump();
    await tester.pump(const Duration(seconds: 2));
    await tester.tap(find.text('Stop'));
    await tester.pumpAndSettle();
    await shareAs(tester, 'Report a problem');
    expect(
      find.textContaining('paste it into the report under Result'),
      findsOneWidget,
    );
    await tester.tap(find.text('Open GitHub'));
    await tester.pumpAndSettle();
    expect(copied, startsWith('HopLens 0.64.0 · Ping · example.com'));
    final uri = opened.single;
    expect(uri.queryParameters['tool'], 'Ping');
    expect(uri.queryParameters['title'], 'Ping: ');
    expect(uri.queryParameters['version'], '0.64.0');
  }, variant: both);

  testWidgets('about: notifications when a measurement ends', (tester) async {
    final notices = FakeNotices(tester, permission: 'undetermined');
    await pumpApp(tester, FakeNetEngine());
    await tapAction(tester, 'About HopLens');
    await tester.pumpAndSettle();
    expect(find.text('Off · tap to allow'), findsOneWidget);
    await tester.tap(find.text('When a measurement ends'));
    await tester.pumpAndSettle();
    expect(notices.called('request'), isTrue);

    // Declined: the system settings are where to change it.
    notices.permission = 'denied';
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
    await tester.pumpAndSettle();
    expect(find.text('Off · turn on in Settings'), findsOneWidget);
    await tester.tap(find.text('When a measurement ends'));
    await tester.pumpAndSettle();
    expect(notices.called('openSettings'), isTrue);

    // Turned on there.
    notices.permission = 'allowed';
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
    await tester.pumpAndSettle();
    expect(find.text('Notify · change in Settings'), findsOneWidget);
  }, variant: both);

  testWidgets('about: open-source licenses of the Rust crates', (tester) async {
    LicenseRegistry.reset();
    LicenseRegistry.addLicense(
      () => Stream.value(
        const LicenseEntryWithLineBreaks(['flutter'], 'Flutter licence.'),
      ),
    );
    addTearDown(LicenseRegistry.reset);
    await pumpApp(tester, FakeNetEngine());
    await tapAction(tester, 'About HopLens');
    await tester.pumpAndSettle();
    await tester.tap(find.text('Open-source licenses'));
    await tester.pumpAndSettle();

    expect(find.text(apple ? 'RUST CORE' : 'Rust core'), findsOneWidget);
    // The real asset: crates in alphabetical order, opened one by one.
    await tester.scrollUntilVisible(find.text('rustls'), 400);
    await tester.pumpAndSettle();
    await tester.tap(find.text('rustls'));
    await tester.pumpAndSettle();
    expect(find.text('MIT'), findsOneWidget);
    expect(find.textContaining('Permission is hereby granted'), findsOneWidget);
  }, variant: both);

  testWidgets('licenses: crate versions, licence ids and Flutter packages', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(1170, 2532);
    tester.view.devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      HopLensApp(
        engine: FakeNetEngine(),
        home: LicensesScreen(
          rust: () async => parseRustLicenses(
            '{"licenses": ['
            '{"id": "Apache-2.0", "crates": ["ring 0.17.14"], "text": "A"},'
            '{"id": "ISC", "crates": ["ring 0.17.14"], "text": "I"}]}',
          ),
          flutter: () => Stream.fromIterable(const [
            LicenseEntryWithLineBreaks(['flutter', 'engine'], 'BSD text.'),
            LicenseEntryWithLineBreaks(['flutter'], 'Second text.'),
          ]),
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text('0.17.14 · Apache-2.0, ISC'), findsOneWidget);
    expect(find.text('2 licenses'), findsOneWidget);
    // The bundled list of public iperf3 servers is MIT-licensed data.
    expect(find.text('Public iPerf3 Serverlist'), findsOneWidget);
    // So is Chromium's list of Certificate Transparency logs (BSD-3-Clause).
    expect(
      find.text('Certificate Transparency log list (Chromium)'),
      findsOneWidget,
    );
    // The map of a trace: DB-IP's countries (CC BY 4.0, credited) and
    // Natural Earth (public domain).
    await scrollTo(tester, find.text('Natural Earth'));
    expect(find.text('IP to Country Lite (DB-IP)'), findsOneWidget);
    await tester.tap(find.text('IP to Country Lite (DB-IP)'));
    await tester.pumpAndSettle();
    expect(find.textContaining('IP Geolocation by DB-IP'), findsOneWidget);
    await goBack(tester);
    await scrollTo(tester, find.text('flutter'));
    await tester.tap(find.text('flutter'));
    await tester.pumpAndSettle();
    expect(find.text('BSD text.'), findsOneWidget);
    expect(find.text('Second text.'), findsOneWidget);
  }, variant: both);

  testWidgets('tools tab links to About', (tester) async {
    await pumpApp(tester, FakeNetEngine());
    await tester.tap(find.text('Tools'));
    await tester.pumpAndSettle();
    await scrollToolsTo(tester, 'About HopLens');
    await tester.tap(find.text('About HopLens'));
    await tester.pumpAndSettle();
    expect(find.text('Report a problem'), findsOneWidget);
  }, variant: both);

  testWidgets('iOS explains Local Network access once, with only Continue', (
    tester,
  ) async {
    SharedPreferences.setMockInitialValues({});
    await openTool(tester, 'Ping');
    await tester.enterText(field, '192.168.1.1');
    await tester.tap(find.text('Start'));
    await tester.pumpAndSettle();

    if (!apple) {
      // Android has no Local Network permission: no explanation.
      expect(find.text('Local Network'), findsNothing);
      expect(find.text('Stop'), findsOneWidget);
      await tester.tap(find.text('Stop'));
      await tester.pumpAndSettle();
      return;
    }
    expect(find.text('Local Network'), findsOneWidget);
    expect(find.text('Continue'), findsOneWidget);
    expect(find.text('Cancel'), findsNothing); // HIG: no way around the alert
    await tester.tap(find.text('Continue'));
    await tester.pumpAndSettle();
    expect(find.text('Stop'), findsOneWidget);

    // Seen once: the next local probe goes straight ahead.
    await tester.tap(find.text('Stop'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Start'));
    await tester.pumpAndSettle();
    expect(find.text('Local Network'), findsNothing);
    await tester.tap(find.text('Stop'));
    await tester.pumpAndSettle();
  }, variant: both);

  testWidgets('Local Network denied: plain message and Settings on iOS', (
    tester,
  ) async {
    await openTool(
      tester,
      'Ping',
      engine: FakeNetEngine()..denyLocalNetwork = true,
    );
    await tester.enterText(field, '192.168.1.1');
    await tester.tap(find.text('Start'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));

    expect(find.textContaining('Local Network access is off'), findsOneWidget);
    if (apple) {
      await tester.tap(find.text('Open Settings'));
      await tester.pump();
      expect(opened, [Uri.parse('app-settings:')]);
    } else {
      expect(find.text('Open Settings'), findsNothing);
    }
    // A refused probe stops the run.
    expect(find.text('Start'), findsOneWidget);
  }, variant: both);

  testWidgets('overview and network info: pull down to refresh', (
    tester,
  ) async {
    final engine = FakeNetEngine();
    await pumpApp(tester, engine);
    await tester.pumpAndSettle();
    final before = engine.publicIpCalls;
    await tester.fling(find.text('Router'), const Offset(0, 600), 1500);
    await tester.pumpAndSettle();
    expect(engine.publicIpCalls, before + 2); // IPv4 and IPv6 again

    await tester.tap(find.text('Network details'));
    await tester.pumpAndSettle();
    final opened = engine.publicIpCalls;
    await tester.fling(find.text('Connection'), const Offset(0, 600), 1500);
    await tester.pumpAndSettle();
    expect(engine.publicIpCalls, opened + 2);
  }, variant: both);

  testWidgets('iOS: verdicts come with a haptic, Android stays still', (
    tester,
  ) async {
    final haptics = <String>[];
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.platform,
      (call) async {
        if (call.method == 'HapticFeedback.vibrate') {
          haptics.add('${call.arguments}');
        }
        return null;
      },
    );
    await pumpApp(tester, FakeNetEngine());
    await tester.enterText(field, 'example.com');
    await tester.testTextInput.receiveAction(TextInputAction.go);
    await tester.pumpAndSettle();
    expect(find.text('93.184.215.14 reached in 7 hops'), findsOneWidget);
    expect(
      haptics.where((h) => h.contains('Notification')),
      apple ? ['HapticFeedbackType.successNotification'] : isEmpty,
    );
  }, variant: both);

  testWidgets('hops: long-press for the AS preview (iOS) or the actions', (
    tester,
  ) async {
    await pumpApp(tester, FakeNetEngine());
    await tester.enterText(field, 'example.com');
    await tester.testTextInput.receiveAction(TextInputAction.go);
    await tester.pumpAndSettle();
    // Held long enough for iOS's context menu to open, not just a long
    // press.
    final hold = await tester.startGesture(
      tester.getCenter(find.text('198.51.100.17')),
    );
    await tester.pump(const Duration(seconds: 1));
    await tester.pumpAndSettle();
    await hold.up();
    await tester.pumpAndSettle();
    if (apple) {
      // The preview: who runs the hop, with the hop actions below it.
      Finder preview(String text) => find.descendant(
        of: find.byType(HopPreview),
        matching: find.text(text),
      );
      expect(preview('AS64500 · EXAMPLE-TRANSIT'), findsOneWidget);
      expect(preview('Hop 4'), findsOneWidget);
      expect(preview('ae1.core1.ala.example.net'), findsOneWidget);
    } else {
      expect(
        find.textContaining('Hop 4 · ae1.core1.ala.example.net'),
        findsOneWidget,
      );
    }
    await tester.tap(find.text('Ping this hop'));
    await tester.pumpAndSettle(const Duration(seconds: 1));
    expect(find.text('ae1.core1.ala.example.net'), findsOneWidget);
    expect(find.text('Stop'), findsOneWidget);
    await tester.tap(find.text('Stop'));
    await tester.pumpAndSettle();
  }, variant: both);

  testWidgets('all paths and path MTU: touch and hold a router too', (
    tester,
  ) async {
    Future<void> hold(Finder f) async {
      final g = await tester.startGesture(tester.getCenter(f));
      await tester.pump(const Duration(seconds: 1));
      await tester.pumpAndSettle();
      await g.up();
      await tester.pumpAndSettle();
    }

    Finder preview(String text) => find.descendant(
      of: find.byType(HopPreview),
      matching: find.textContaining(text),
    );

    /// iOS: the preview of who runs it; Android: the hop actions.
    Future<void> expectMenu(String where, {String? as}) async {
      if (apple) {
        expect(preview(where), findsOneWidget);
        if (as != null) expect(preview(as), findsOneWidget);
      } else {
        for (final part in where.split(' · ')) {
          expect(find.textContaining(part), findsWidgets);
        }
      }
      expect(find.text('Ping this hop'), findsOneWidget);
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
      expect(find.text('Ping this hop'), findsNothing);
    }

    await openTool(tester, 'Traceroute');
    tester.view.physicalSize = const Size(1170, 7000);
    await tester.pumpAndSettle();
    await tester.enterText(field, 'example.com');
    await tapChoice(tester, 'All paths');
    await tester.pumpAndSettle();
    await tester.tap(find.text('Start'));
    await tester.pumpAndSettle();

    // A router of the load-balanced hop, in the list.
    await hold(find.textContaining('198.51.100.17').first);
    await expectMenu('Hop 4 · 2 paths', as: 'AS64500 · EXAMPLE-TRANSIT');

    // A router in the graph: each has its own cell to hold.
    final cells = find.descendant(
      of: find.byType(PathGraphView),
      matching: find.byType(HopMenu),
    );
    // Hops 1, 2, the two of 4, 5, 6 and the target; hop 3 does not answer.
    expect(cells, findsNWidgets(7));
    await hold(cells.at(2)); // hop 4's first router
    await expectMenu('Hop 4 · 2 paths', as: 'AS64500');
    // A tap on a cell still opens the actions.
    await tester.tap(cells.first);
    await tester.pumpAndSettle();
    expect(find.text('Ping this hop'), findsOneWidget);
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();

    // Path MTU's hop-by-hop list: the preview looks the router up itself.
    await tester.pumpWidget(const SizedBox()); // a black-hole network next
    await openTool(
      tester,
      'Path MTU',
      engine: FakeNetEngine()..mtuBlackHole = true,
    );
    tester.view.physicalSize = const Size(1170, 7000);
    await tester.pumpAndSettle();
    await tester.tap(find.text('Start'));
    await tester.pumpAndSettle();
    await hold(find.text('198.51.100.17').last);
    await expectMenu('Hop 4', as: 'AS64500 · EXAMPLE-TRANSIT');
  }, variant: both);

  testWidgets('overview shows this network and quick checks', (tester) async {
    await pumpApp(tester, FakeNetEngine());
    await tester.pumpAndSettle();

    // iOS: a large title, and the same title for the bar once scrolled.
    expect(find.text('HopLens'), apple ? findsNWidgets(2) : findsOneWidget);
    expect(find.text('Overview'), findsOneWidget); // tab / navigation bar
    expect(find.textContaining('203.0.113.77 · AS'), findsOneWidget);
    expect(find.text('Router'), findsOneWidget);
    expect(find.text('Trace to 1.1.1.1'), findsOneWidget);
  }, variant: both);

  testWidgets('overview: the field names its input; router and my IP', (
    tester,
  ) async {
    await pumpApp(tester, FakeNetEngine());
    await tester.pumpAndSettle();
    expect(find.text('Also: “router”, “my IP”'), findsOneWidget);

    for (final (input, helper) in [
      ('1.1.1.1', 'IPv4 address'),
      ('2001:db8::1', 'IPv6 address'),
      ('example.com', 'Host name'),
      ('as13335', 'AS number · opens its WHOIS'),
      ('1.1.1.256', 'Not a host name, IP address or AS number'),
      ('router', 'Your router · 192.168.1.1'),
      ('My IP', 'Your public address · 203.0.113.77'),
    ]) {
      await tester.enterText(field, input);
      await tester.pump();
      expect(find.text(helper), findsOneWidget, reason: input);
    }

    // "my IP" opens the public address as a target.
    await tester.testTextInput.receiveAction(TextInputAction.go);
    await tester.pumpAndSettle();
    expect(find.text('203.0.113.77'), findsWidgets);
    expect(SavedTargets.instance.recent.first, '203.0.113.77');
  }, variant: both);

  test('error text: no wrapper, no backtrace', () {
    expect(
      errorText(_Text('AnyhowException(ping 192.0.2.1)')),
      'ping 192.0.2.1',
    );
    expect(
      errorText(
        _Text(
          'AnyhowException(ping 192.0.2.1\n\nCaused by:\n    no route\n\n'
          'Stack backtrace:\n   0: anyhow::error::<impl>\n)',
        ),
      ),
      'ping 192.0.2.1\n\nCaused by:\n    no route',
    );
    expect(errorText(Exception('plain')), 'Exception: plain');
  });

  test('figures: one precision rule, units, nice axis tops', () {
    expect(formatFigure(null), '—');
    expect(formatFigure(0.354), '0.35');
    expect(formatFigure(7.54), '7.5');
    expect(formatFigure(27.5), '28');
    expect(formatFigure(0), '0');
    expect(axisNumber(0.5), '0.5');
    expect(axisNumber(60), '60');
    expect(axisNumber(0.75), '0.75');
    expect(msText(null), '—'); // never "— ms"
    expect(msText(12.4), '12 ms');
    expect(lossText(0), '0%');
    expect(lossText(0.04), '<0.1%');
    expect(lossText(4.24), '4.2%');
    expect(lossText(33.3), '33%');
    expect(mbpsText(8.44), '8.4 Mbit/s');
    expect(mbpsText(940.2), '940 Mbit/s');
    expect(mbpsText(1250), '1.25 Gbit/s');
    expect(splitUnit('27 ms'), ('27', 'ms'));
    expect(splitUnit('4.2%'), ('4.2%', ''));
    for (final (v, top) in [
      (0.0, 1.0),
      (0.7, 0.8),
      (1.3, 1.5),
      (43.7, 50.0),
      (51.0, 60.0),
      (180.0, 200.0),
      (940.0, 1000.0),
    ]) {
      expect(niceCeiling(v), closeTo(top, 1e-9), reason: '$v');
    }
  });

  test('target kinds, links and AS numbers', () {
    ({TargetKind kind, String target}) c(String s) => classifyTarget(s);
    expect(c('  '), (kind: TargetKind.empty, target: ''));
    expect(c('https://example.com/a?b'), (
      kind: TargetKind.host,
      target: 'example.com',
    ));
    expect(c('http://[2001:db8::1]:8080/'), (
      kind: TargetKind.ipv6,
      target: '2001:db8::1',
    ));
    expect(c('fe80::1%wlan0').kind, TargetKind.ipv6);
    expect(c('as0').kind, TargetKind.invalid);
    expect(c('AS4294967295'), (kind: TargetKind.asn, target: 'AS4294967295'));
    expect(c('Gateway').kind, TargetKind.router);
    expect(c('_dmarc.example.com').kind, TargetKind.host);
    expect(c('яндекс.рф').kind, TargetKind.host);
    expect(c('nas').kind, TargetKind.host);
    expect(c('example..com').kind, TargetKind.invalid);
    expect(c('-bad.example').kind, TargetKind.invalid);
    expect(c('1.2.3').kind, TargetKind.invalid);
    expect(c('2001:db8::g').kind, TargetKind.invalid);
  });

  testWidgets('tools tab lists the diagnostic tools', (tester) async {
    await pumpApp(tester, FakeNetEngine());
    await tester.tap(find.text('Tools'));
    await tester.pumpAndSettle();

    for (final t in [
      'Ping',
      'Traceroute',
      'Path MTU',
      'LAN scan',
      'Port scan',
      'Path monitor',
      'Bandwidth',
      'TLS check',
      'Subnet calculator',
      'Network doctor',
      'Workspace',
    ]) {
      await scrollToolsTo(tester, t);
      expect(find.text(t), findsOneWidget);
    }
    // iOS lets apps broadcast only with the multicast entitlement.
    final apple = debugDefaultTargetPlatformOverride == TargetPlatform.iOS;
    expect(find.text('Wake-on-LAN'), apple ? findsNothing : findsOneWidget);
  }, variant: both);

  testWidgets('target: enter a host once, trace, switch tools, hop actions', (
    tester,
  ) async {
    await pumpApp(tester, FakeNetEngine());
    await tester.enterText(field, 'example.com');
    await tester.testTextInput.receiveAction(TextInputAction.go);
    await tester.pumpAndSettle();

    // Trace starts on open; the subtitle shows the resolved address.
    expect(find.text('example.com'), findsOneWidget);
    expect(find.text('93.184.215.14'), findsWidgets);
    expect(find.text('93.184.215.14 reached in 7 hops'), findsOneWidget);

    // Info button: the target is a name, so DNS records come first.
    await tapAction(tester, 'DNS, ASN and WHOIS');
    await tester.pumpAndSettle();
    expect(find.textContaining('via 1.1.1.1:53'), findsOneWidget);
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();

    // Back to the trace, which kept its result; tap a hop for its actions.
    await tapChoice(tester, 'Trace');
    await tester.pumpAndSettle();
    await tester.tap(find.text('198.51.100.17'));
    await tester.pumpAndSettle();
    expect(
      find.textContaining('Hop 4 · ae1.core1.ala.example.net'),
      findsOneWidget,
    );
    expect(find.text('Monitor path to this hop'), findsOneWidget);
    await tester.tap(find.text('Ping this hop'));
    await tester.pumpAndSettle(const Duration(seconds: 1));

    // A new target screen for the hop, pinging it.
    expect(find.text('ae1.core1.ala.example.net'), findsOneWidget);
    expect(find.text('Stop'), findsOneWidget);
    await tester.tap(find.text('Stop'));
    await tester.pumpAndSettle();
  }, variant: both);

  testWidgets('target: IP version per host name, remembered', (tester) async {
    final engine = FakeNetEngine();
    await pumpApp(tester, engine);
    // A tall phone: Recent is on screen.
    tester.view.physicalSize = const Size(1170, 7000);
    await tester.enterText(field, 'example.com');
    await tester.testTextInput.receiveAction(TextInputAction.go);
    await tester.pumpAndSettle();
    expect(find.text('93.184.215.14'), findsWidgets);

    // IPv6: the subtitle says so and the trace starts over on the IPv6
    // address.
    await tapAction(tester, 'IP version: Automatic');
    await tester.pumpAndSettle();
    expect(find.textContaining('Now: Automatic, the'), findsOneWidget);
    await tester.tap(find.text('IPv6'));
    await tester.pumpAndSettle();
    expect(find.text('IPv6 · ${FakeNetEngine.exampleV6}'), findsOneWidget);
    expect(engine.resolved.last, ('example.com', IpFamily.v6));
    expect(
      find.text('${FakeNetEngine.exampleV6} reached in 7 hops'),
      findsOneWidget,
    );
    final prefs = await SharedPreferences.getInstance();
    expect(prefs.getString('targetFamilies'), '{"example.com":"v6"}');

    // Opened again from Recent: still IPv6.
    Navigator.of(tester.element(find.text('Trace').first)).pop();
    await tester.pumpAndSettle();
    await tester.enterText(field.first, '');
    await tester.pumpAndSettle();
    await tester.tap(find.text('example.com'));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('action:IP version: IPv6')), findsOne);
    expect(engine.resolved.last, ('example.com', IpFamily.v6));

    // Back to Automatic forgets the choice.
    await tapAction(tester, 'IP version: IPv6');
    await tester.pumpAndSettle();
    await tester.tap(find.text('Automatic'));
    await tester.pumpAndSettle();
    expect(find.text('93.184.215.14'), findsWidgets);
    expect(prefs.getString('targetFamilies'), isNull);
  }, variant: both);

  testWidgets('target: an IP version that does not work says what to do', (
    tester,
  ) async {
    final engine = FakeNetEngine()..noIpv4 = true;
    SharedPreferences.setMockInitialValues({
      'localNetworkExplained': true,
      'recentTargets': ['example.com'],
      'targetFamilies': '{"example.com":"v4"}',
    });
    await pumpApp(tester, engine);
    tester.view.physicalSize = const Size(1170, 7000);
    await tester.pumpAndSettle();
    await tester.tap(find.text('example.com'));
    await tester.pumpAndSettle();
    expect(find.text('IPv4'), findsOneWidget); // subtitle without an address
    expect(
      find.textContaining(
        'This network has no IPv4 route. '
        'Choose another IP version for this target.',
      ),
      findsOneWidget,
    );
  }, variant: both);

  testWidgets('Tools: an IP version for the host typed there', (tester) async {
    final engine = FakeNetEngine();
    Future<void> choose(String now, String version) async {
      await tapAction(tester, 'IP version: $now');
      await tester.pumpAndSettle();
      await tester.tap(find.text(version).last);
      await tester.pumpAndSettle();
    }

    // Ping: IPv6 for an IPv4-only name goes through NAT64.
    await openTool(tester, 'Ping', engine: engine);
    await tester.enterText(field, 'example.com');
    await choose('Automatic', 'IPv6');
    expect(find.text('Over IPv6 only'), findsOneWidget);
    await tester.tap(find.text('Start'));
    await tester.pump();
    expect(engine.resolved.last, ('example.com', IpFamily.v6));
    // Not while it runs.
    final action = find.byKey(const ValueKey('action:IP version: IPv6'));
    expect(action, findsOneWidget);
    await tester.tap(action, warnIfMissed: false);
    await tester.pump(const Duration(milliseconds: 500)); // it pings on
    expect(find.text('Automatic'), findsNothing); // no sheet
    await tester.tap(find.text('Stop'));
    await tester.pumpAndSettle();
    await goBack(tester);

    // Traceroute: IPv4 for an IPv6 address says what to do.
    await tester.tap(find.text('Traceroute'));
    await tester.pumpAndSettle();
    await tester.enterText(field, '2001:db8::1');
    await choose('Automatic', 'IPv4');
    await tester.tap(find.text('Start'));
    await tester.pumpAndSettle();
    expect(engine.resolved.last, ('2001:db8::1', IpFamily.v4));
    expect(find.textContaining('Choose another IP version'), findsOneWidget);
    await goBack(tester);

    // Bandwidth: the address of the version chosen, also for xfr.
    await scrollToolsTo(tester, 'Bandwidth');
    await tester.tap(find.text('Bandwidth'));
    await tester.pumpAndSettle();
    await tester.enterText(field.first, '192.168.1.10');
    await choose('Automatic', 'IPv6');
    expect(find.text('Over IPv6 only'), findsOneWidget);
    await tapChoice(tester, '5 s');
    await tester.tap(find.text('Start test'));
    await tester.pump();
    await tester.pump(const Duration(seconds: 6));
    await tester.pumpAndSettle();
    expect(engine.resolved.last, ('192.168.1.10', IpFamily.v6));
    expect(engine.lastBandwidth!.server, '[64:ff9b::c0a8:10a]:5201');
  }, variant: both);

  testWidgets('target: an address has no IP version to choose', (tester) async {
    await pumpApp(tester, FakeNetEngine());
    await tester.enterText(field, '1.1.1.1');
    await tester.testTextInput.receiveAction(TextInputAction.go);
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('action:Copy target')), findsOne);
    expect(
      find.byKey(const ValueKey('action:IP version: Automatic')),
      findsNothing,
    );
  }, variant: both);

  testWidgets('target: the MTU tab tests the path to the target', (
    tester,
  ) async {
    await pumpApp(tester, FakeNetEngine());
    await tester.enterText(field, 'example.com');
    await tester.testTextInput.receiveAction(TextInputAction.go);
    await tester.pumpAndSettle();
    await tapChoice(tester, 'MTU');
    await tester.pumpAndSettle();
    expect(
      find.text('Path MTU to 93.184.215.14 · 3 sizes tested'),
      findsOneWidget,
    );
    expect(find.text('Typical of PPPoE (DSL, fibre)'), findsOneWidget);
  }, variant: both);

  testWidgets('LAN scan finds the devices, also one that ignores ping', (
    tester,
  ) async {
    await openTool(tester, 'LAN scan');
    expect(find.text('Wi-Fi · 192.168.1.0/24'), findsOneWidget);
    expect(find.text('Find the devices on 192.168.1.0/24'), findsOneWidget);

    await tester.tap(find.text('Scan'));
    await tester.pumpAndSettle();
    await acceptScanNotice(tester);

    // Seven answer probes; an Apple TV only announces itself (Bonjour).
    expect(find.text('8 devices on 192.168.1.0/24'), findsOneWidget);
    expect(find.text('openwrt.lan'), findsOneWidget);
    // The first hop marks the router; on Android it answered over IPv6
    // too.
    final v6 = defaultTargetPlatform == TargetPlatform.android
        ? ' · also IPv6'
        : '';
    expect(
      find.text('192.168.1.1 · Router · ports 22, 53, 80, 443$v6'),
      findsOneWidget,
    );
    expect(
      find.text('192.168.1.42 · iPhone or iPad · ports 62078 · ignores ping'),
      findsOneWidget,
    );
    expect(find.text('This device'), findsOneWidget);
    expect(find.text('Scan again'), findsOneWidget);
    // A Windows PC the router has no name for: its NetBIOS name.
    await scrollTo(tester, find.text('DESKTOP-4F2K9'));
    expect(
      find.text(
        '192.168.1.77 · workgroup WORKGROUP · Windows or Samba (NetBIOS)',
      ),
      findsOneWidget,
    );

    // Shared: the name in the table, NetBIOS in the JSON.
    await shareAs(tester, 'Text');
    expect(shared.texts.single, contains('DESKTOP-4F2K9'));
    await shareAs(tester, 'JSON file');
    final hosts =
        (jsonDecode(shared.lastFileText) as Map<String, Object?>)['hosts']
            as List;
    expect(
      hosts.cast<Map>().firstWhere(
        (h) => h['address'] == '192.168.1.77',
      )['netbios'],
      {'name': 'DESKTOP-4F2K9', 'workgroup': 'WORKGROUP'},
    );

    // A device opens as a target, pinging it.
    final printer = find.text('HP LaserJet MFP M28w (1A2B3C)');
    await scrollTo(tester, printer);
    await tester.tap(printer);
    await tester.pumpAndSettle(const Duration(seconds: 1));
    expect(find.text('Ping'), findsWidgets); // the target screen, on Ping
    expect(find.textContaining('192.168.1.50'), findsWidgets);
  }, variant: both);

  testWidgets('LAN scan: IPv6 neighbours by an all-nodes ping (Android)', (
    tester,
  ) async {
    await openTool(tester, 'LAN scan');
    await tester.tap(find.text('Scan'));
    await tester.pumpAndSettle();
    await acceptScanNotice(tester);
    expect(find.text('8 devices on 192.168.1.0/24'), findsOneWidget);

    // Matched by name, link-local only, a MAC from an EUI-64 address.
    await scrollTo(tester, find.textContaining('ff02::1'));
    expect(
      find.text(
        'fe80::211:32ff:fe4a:5b6c · 2a02:6b8:1:2:211:32ff:fe4a:5b6c · '
        'also 192.168.1.10 · MAC 00:11:32:4a:5b:6c (from its address)',
      ),
      findsOneWidget,
    );
    expect(find.text('fe80::1'), findsOneWidget);
    expect(
      find.text('MAC 3c:2a:f4:10:20:30 (from its address) · link-local only'),
      findsOneWidget,
    );
    expect(find.text('nas.lan'), findsWidgets);

    await shareAs(tester, 'JSON file');
    final v6 =
        (jsonDecode(shared.lastFileText)
                as Map<String, Object?>)['ipv6_neighbours']
            as Map;
    expect(v6['interface'], 'wlan0');
    expect((v6['neighbours'] as List).first, {
      'addresses': ['2a02:6b8:1:2::1'],
      'name': 'openwrt.lan',
      'ipv4': '192.168.1.1',
      'mac': null,
      'ping_ms': 0.8,
    });

    // A routable address opens as a target.
    await scrollTo(tester, find.text('2a02:6b8:1:2:9c41:7d2e:a1b3:55f0'));
    await tester.tap(find.text('2a02:6b8:1:2:9c41:7d2e:a1b3:55f0'));
    await tester.pumpAndSettle(const Duration(seconds: 1));
    expect(
      find.textContaining('2a02:6b8:1:2:9c41:7d2e:a1b3:55f0'),
      findsWidgets,
    );
  }, variant: TargetPlatformVariant.only(TargetPlatform.android));

  testWidgets('LAN scan: the names and kinds devices announce (Bonjour)', (
    tester,
  ) async {
    final engine = FakeNetEngine();
    await openTool(tester, 'LAN scan', engine: engine);
    await tester.tap(find.text('Scan'));
    await tester.pumpAndSettle();
    await acceptScanNotice(tester);
    expect(engine.localBrowses.single, localServiceKinds.keys.toList());

    // The announced name comes first; the ports' guess stays.
    expect(find.text("Ruslan's iPhone"), findsOneWidget);
    expect(
      find.text('192.168.1.42 · iPhone or iPad · ports 62078 · ignores ping'),
      findsOneWidget,
    );
    expect(find.text('Home'), findsOneWidget);
    // Found only by what it announces: its kinds say what it is.
    await scrollTo(tester, find.text('Living Room'));
    expect(
      find.text('192.168.1.70 · AirPlay, Apple device · found by Bonjour'),
      findsOneWidget,
    );
    // Another network's answer is not this scan's.
    expect(find.text('Kitchen speaker'), findsNothing);

    await shareAs(tester, 'JSON file');
    final hosts =
        ((jsonDecode(shared.lastFileText) as Map<String, Object?>)['hosts']
                as List)
            .cast<Map>();
    final tv = hosts.firstWhere((h) => h['address'] == '192.168.1.70');
    expect(tv['hint'], 'AirPlay, Apple device');
    expect(tv['ping_ms'], isNull);
    expect(tv['bonjour'], [
      {'type': '_companion-link._tcp', 'name': 'Living Room', 'port': 49153},
      {'type': '_airplay._tcp', 'name': 'Living Room', 'port': 7000},
    ]);
    expect(
      hosts.firstWhere((h) => h['address'] == '192.168.1.1')['bonjour'],
      isNull,
    );
  }, variant: both);

  test('Bonjour names: what a person would call the device', () {
    LocalService s(String name, {String type = '_airplay._tcp', String? fn}) =>
        LocalService(
          type: type,
          name: name,
          host: '192.168.1.9',
          port: 1,
          friendlyName: fn,
        );
    expect(s('Living Room').deviceName, 'Living Room');
    expect(s('A1B2C3D4E5F6@Kitchen').deviceName, 'Kitchen');
    expect(s('raspberrypi [dc:a6:32:01:02:03]').deviceName, 'raspberrypi');
    expect(
      s('Google-Nest-Mini-0123456789abcdef0123456789abcdef').deviceName,
      'Google-Nest-Mini',
    );
    expect(s('Chromecast-1234', fn: 'Bedroom TV').deviceName, 'Bedroom TV');
    expect(s('x').kind, 'AirPlay');
    expect(s('x', type: '_unknown._tcp').kind, isNull);

    final parsed = LocalService.fromMap({
      'type': '_googlecast._tcp.',
      'name': 'Chromecast-1234',
      'host': '192.168.1.30',
      'port': 8009,
      'txt': {'fn': 'Bedroom TV'},
    });
    expect(parsed?.type, '_googlecast._tcp');
    expect(parsed?.deviceName, 'Bedroom TV');
    expect(LocalService.fromMap({'name': 'x'}), isNull);
  });

  testWidgets('LAN scan: a wider range of a large subnet, and a VPN', (
    tester,
  ) async {
    final engine = FakeNetEngine()..bigLan = true;
    await openTool(tester, 'LAN scan', engine: engine);
    expect(find.text('Wi-Fi · 10.20.30.0/24'), findsOneWidget);
    expect(find.text('VPN · 100.92.10.0/24'), findsOneWidget);
    expect(
      find.text(
        'Your network is a /16; the scan covers the 254 addresses around '
        'this device.',
      ),
      findsOneWidget,
    );

    await tapChoice(tester, '1,022 addresses');
    await tester.pumpAndSettle();
    expect(find.text('Wi-Fi · 10.20.28.0/22'), findsOneWidget);
    expect(
      find.textContaining('the 1,022 addresses of the /22 around this device'),
      findsOneWidget,
    );
    expect(find.text('Find the devices on 10.20.28.0/22'), findsOneWidget);
    await tester.tap(find.text('Scan'));
    await tester.pumpAndSettle();
    await acceptScanNotice(tester);
    expect(engine.scannedRanges, ['10.20.28.0/22']);

    // Another network starts from its default range; a VPN's note says
    // what it misses.
    await tester.tap(find.text('VPN · 100.92.10.0/24'));
    await tester.pumpAndSettle();
    expect(find.text('Find the devices on 100.92.10.0/24'), findsOneWidget);
    expect(
      find.textContaining("A VPN's devices outside this range are not found"),
      findsOneWidget,
    );
  }, variant: both);

  testWidgets('LAN scan without Wi-Fi says why', (tester) async {
    await openTool(tester, 'LAN scan', engine: FakeNetEngine()..noLan = true);
    expect(
      find.textContaining('No Wi-Fi, Ethernet or VPN network to scan'),
      findsOneWidget,
    );
    expect(find.text('Scan'), findsNothing);
  }, variant: both);

  testWidgets('port scan: notice first, then open ports with banners', (
    tester,
  ) async {
    await openTool(tester, 'Port scan');
    // Cancelling the notice scans nothing.
    await tester.tap(find.text('Scan'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Cancel'));
    await tester.pumpAndSettle();
    expect(
      find.text('Which TCP ports of the host accept connections'),
      findsOneWidget,
    );

    await tester.tap(find.text('Scan'));
    await tester.pumpAndSettle();
    await acceptScanNotice(tester);
    expect(find.text('4 open · 7 closed · 3 no answer'), findsOneWidget);
    expect(find.text('22 · SSH'), findsOneWidget);
    expect(find.text('SSH-2.0-dropbear_2022.83'), findsOneWidget);
    expect(find.text('443 · HTTPS'), findsOneWidget);

    // Accepted once: the next scan starts right away.
    await tester.tap(find.text('Scan again'));
    await tester.pumpAndSettle();
    expect(find.text('Scan only your own networks'), findsNothing);
    expect(find.text('4 open · 7 closed · 3 no answer'), findsOneWidget);

    await shareAs(tester, 'JSON file');
    final json = jsonDecode(shared.lastFileText) as Map<String, Object?>;
    expect(json['tool'], 'ports');
    expect((json['open'] as List).length, 4);
    expect(((json['open'] as List).first as Map)['banner'], isNotNull);
  }, variant: both);

  testWidgets('port scan: web and TLS ports say what they are', (tester) async {
    SharedPreferences.setMockInitialValues({
      'localNetworkExplained': true,
      'scanNoticeAccepted': true,
    });
    final engine = FakeNetEngine();
    await openTool(tester, 'Port scan', engine: engine);
    await tester.tap(find.text('Scan'));
    await tester.pumpAndSettle();
    expect(find.text('4 open · 7 closed · 3 no answer'), findsOneWidget);
    // The router's web pages and its self-signed certificate.
    expect(
      find.text('HTTP 302 to /cgi-bin/luci/ · lighttpd/1.4.76'),
      findsOneWidget,
    );
    expect(
      find.text(
        'HTTP 403 · lighttpd/1.4.76\n'
        'Not trusted · OpenWrt · self-signed · 3370 days left',
      ),
      findsOneWidget,
    );

    await shareAs(tester, 'JSON file');
    final json = jsonDecode(shared.lastFileText) as Map<String, Object?>;
    final https = (json['open'] as List).cast<Map>().firstWhere(
      (p) => p['port'] == 443,
    );
    expect((https['http'] as Map)['server'], 'lighttpd/1.4.76');
    expect((https['tls'] as Map)['verdict'], 'untrusted');
    expect((https['tls'] as Map)['days_left'], 3370);

    // A TLS port opens its check; another port copies host:port.
    await tester.tap(find.text('443 · HTTPS'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('TLS check'));
    await tester.pumpAndSettle();
    expect(find.text('Not trusted'), findsOneWidget);
    expect(engine.tlsChecked.last.$1, '192.168.1.1:443');
  }, variant: both);

  testWidgets('workspace: pin, watch side by side, unpin, kept', (
    tester,
  ) async {
    SharedPreferences.setMockInitialValues({
      'favouriteTargets': ['192.168.1.1', '1.1.1.1', '8.8.8.8'],
      'favouriteNames': '{"192.168.1.1":"Club router"}',
    });
    final engine = FakeNetEngine();
    await openTool(tester, 'Workspace', engine: engine);
    expect(find.text('Pin up to 4 hosts to watch them side by side'), findsOne);
    expect(find.text('Club router'), findsOneWidget); // a favourite to pin

    // Pinned by hand: it resolves and pings every second.
    await tester.tap(find.text('Pin a target').last);
    await tester.pumpAndSettle();
    await tester.enterText(field.last, 'example.com');
    await tester.tap(find.text('Pin'));
    await tester.pump();
    for (var i = 0; i < 4; i++) {
      await tester.pump(const Duration(seconds: 1));
    }
    expect(find.text('93.184.215.14'), findsOneWidget);
    expect(find.text('Pinging 1 target every second'), findsOneWidget);
    expect(find.textContaining(' ms'), findsWidgets);

    // Favourites, one tap each, up to four.
    for (final f in ['Club router', '1.1.1.1', '8.8.8.8']) {
      // Pinging: nothing settles, so no pumpAndSettle here.
      await tester.scrollUntilVisible(
        find.text(f),
        100,
        scrollable: find.byType(Scrollable).hitTestable().first,
      );
      await tester.tap(find.text(f));
      await tester.pump(const Duration(seconds: 1));
    }
    expect(WorkspaceTargets.instance.targets, [
      'example.com',
      '192.168.1.1',
      '1.1.1.1',
      '8.8.8.8',
    ]);
    expect(find.text('Your favourites'), findsNothing); // full
    final prefs = await SharedPreferences.getInstance();
    expect(prefs.getStringList('workspaceTargets'), hasLength(4));

    // Unpinned, paused, shared.
    final unpin = find.byKey(const ValueKey('action:Unpin 1.1.1.1'));
    await tester.scrollUntilVisible(
      unpin,
      -100,
      scrollable: find.byType(Scrollable).hitTestable().first,
    );
    await tester.tap(unpin);
    await tester.pump(const Duration(seconds: 1));
    expect(WorkspaceTargets.instance.targets, hasLength(3));
    await tester.tap(find.text('Pause'));
    await tester.pump(const Duration(seconds: 1));
    expect(find.text('Resume'), findsOneWidget);
    await shareAs(tester, 'JSON file');
    final json = jsonDecode(shared.lastFileText) as Map<String, Object?>;
    expect(json['tool'], 'workspace');
    expect((json['workspace'] as List).first['address'], '93.184.215.14');
    // Closing the page stops the pings.
    await tester.pumpWidget(const SizedBox());
    await tester.pump(const Duration(seconds: 2));
  }, variant: both);

  testWidgets('doctor: every layer, the verdict, a layer, sharing', (
    tester,
  ) async {
    final engine = FakeNetEngine();
    await openTool(tester, 'Network doctor', engine: engine);
    expect(
      find.text('Every layer of the network, and the first that breaks'),
      findsOneWidget,
    );
    await tester.tap(find.text('Check'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 350));
    expect(find.text('Checking gateway…'), findsOneWidget);
    await tester.pumpAndSettle();
    expect(find.text('No problem found'), findsOneWidget);
    expect(find.text('7 layers checked in 0.8 s'), findsOneWidget);
    expect(engine.doctored.single.$1, isNull);
    expect(
      engine.doctored.single.$2,
      matches(r'^\d{4}-\d\d-\d\d \d\d:\d\d [+-]\d{4}$'),
    );

    await scrollTo(tester, find.text('DNS'));
    await tester.tap(find.text('DNS'));
    await tester.pumpAndSettle();
    expect(find.text('OK'), findsOneWidget);
    expect(find.textContaining('the system resolver (192.168.1.1)'), findsOne);
    await goBack(tester);

    await shareAs(tester, 'JSON file');
    final json = jsonDecode(shared.lastFileText) as Map<String, Object?>;
    expect(json['tool'], 'doctor');
    expect((json['doctor'] as Map)['format'], 'hoplens-doctor/1');
    expect(((json['doctor'] as Map)['verdict'] as Map)['status'], 'ok');
    expect(HistoryStore.instance.entries.first.tool, 'doctor');
  }, variant: both);

  testWidgets('doctor: a failing layer, the run when it worked, a host', (
    tester,
  ) async {
    final engine = FakeNetEngine();
    await openTool(tester, 'Network doctor', engine: engine);
    await tester.tap(find.text('Check'));
    await tester.pumpAndSettle();
    await scrollTo(tester, find.text('Save as when it worked'));
    await tester.tap(find.text('Save as when it worked'));
    await tester.pumpAndSettle();
    expect(
      DoctorBaseline.instance.runs.single.json,
      contains('hoplens-doctor/1'),
    );
    expect(DoctorBaseline.instance.runs.single.gateway, '192.168.1.1');

    // Another router, and a captive portal.
    engine
      ..doctorGateway = '10.0.0.1'
      ..doctorScenario = 'portal';
    await tester.tap(find.text('Check again'));
    await tester.pumpAndSettle();
    await tester.scrollUntilVisible(
      find.text('The web is blocked'),
      -200,
      scrollable: find.byType(Scrollable).hitTestable().first,
    );
    expect(find.text('The web is blocked'), findsOneWidget);
    await scrollTo(tester, find.text('Gateway').last);
    expect(find.text('Then: 192.168.1.1\nNow: 10.0.0.1'), findsOneWidget);
    expect(find.textContaining('Then: ok: no captive portal'), findsOneWidget);

    // Forgotten from the saved runs.
    await tester.ensureVisible(find.text('Change'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Change'));
    await tester.pumpAndSettle();
    await tester.tap(find.textContaining('router 192.168.1.1'));
    await tester.pumpAndSettle();
    await scrollTo(tester, find.text('Forget this run'));
    await tester.tap(find.text('Forget this run'));
    await tester.pumpAndSettle();
    expect(find.text('No runs saved yet'), findsOneWidget);
    expect(DoctorBaseline.instance.runs, isEmpty);
    await goBack(tester);
    expect(find.textContaining('Then: '), findsNothing);

    engine.doctorScenario = 'ok';
    await tester.scrollUntilVisible(
      field,
      -200,
      scrollable: find.byType(Scrollable).hitTestable().first,
    );
    await tester.enterText(field, 'closed.test');
    await tester.testTextInput.receiveAction(TextInputAction.go);
    await tester.pumpAndSettle();
    expect(engine.doctored.last.$1, 'closed.test');
    await scrollTo(tester, find.text('The host fails'));
    expect(find.text('The host fails'), findsOneWidget);
  }, variant: both);

  testWidgets('doctor: the proxy, a run per network, a computer\'s run', (
    tester,
  ) async {
    final engine = FakeNetEngine()
      ..doctorProxy = ['system HTTP proxy 10.0.0.1:3128'];
    await openTool(tester, 'Network doctor', engine: engine);
    await tester.tap(find.text('Check'));
    await tester.pumpAndSettle();
    await scrollTo(tester, find.text('system HTTP proxy 10.0.0.1:3128'));
    expect(find.text('Proxy'), findsOneWidget);

    // One run per network: here, then behind another router.
    await scrollTo(tester, find.text('Save as when it worked'));
    await tester.tap(find.text('Save as when it worked'));
    await tester.pumpAndSettle();
    expect(
      DoctorBaseline.instance.runs.single.json,
      contains('system HTTP proxy 10.0.0.1:3128'),
    );
    engine.doctorGateway = '10.0.0.1';
    await tester.tap(find.text('Check again'));
    await tester.pumpAndSettle();
    await scrollTo(tester, find.text('Then: 192.168.1.1\nNow: 10.0.0.1'));
    await scrollTo(tester, find.text('Save as when it worked'));
    await tester.tap(find.text('Save as when it worked'));
    await tester.pumpAndSettle();
    expect(DoctorBaseline.instance.runs, hasLength(2));
    await tester.tap(find.text('Check again'));
    await tester.pumpAndSettle();
    await scrollTo(tester, find.text('Nothing changed since then'));
    // Back on the first router: its own run.
    engine.doctorGateway = '192.168.1.1';
    await tester.tap(find.text('Check again'));
    await tester.pumpAndSettle();
    await scrollTo(tester, find.text('Nothing changed since then'));

    // A run a computer saved, opened from a file and compared with.
    pickTextFile = () async => _macRun;
    await scrollTo(tester, find.text('Saved runs'));
    await tester.tap(find.text('Saved runs'));
    await tester.pumpAndSettle();
    expect(
      find.textContaining(RegExp('on this phone', caseSensitive: false)),
      findsOneWidget,
    );
    expect(find.textContaining('router 10.0.0.1'), findsOneWidget);
    await scrollTo(tester, find.text('Open a file'));
    await tester.tap(find.text('Open a file'));
    await tester.pumpAndSettle();
    expect(find.text('DNS fails'), findsOneWidget);
    expect(find.textContaining('macOS 27.2.1'), findsOneWidget);
    await scrollTo(tester, find.text('en0 192.168.1.5/24'));
    expect(
      find.textContaining(RegExp(r'^the computer$', caseSensitive: false)),
      findsOneWidget,
    );
    await scrollTo(tester, find.text('Compare with this check'));
    await tester.tap(find.text('Compare with this check'));
    await tester.pumpAndSettle();
    expect(find.text('Saved runs'), findsWidgets);
    await scrollTo(tester, find.textContaining('saved on ruslans-mac'));
    expect(find.textContaining('Then: FAIL: no answer'), findsOneWidget);
    expect(DoctorBaseline.instance.runs.where((r) => r.file), hasLength(1));

    // What is not a run says so.
    clipboardText = () async => 'hello';
    await tester.ensureVisible(find.text('Change'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Change'));
    await tester.pumpAndSettle();
    expect(
      find.textContaining(RegExp(r'^from a computer$', caseSensitive: false)),
      findsOneWidget,
    );
    await scrollTo(tester, find.text('Paste a run'));
    await tester.tap(find.text('Paste a run'));
    await tester.pump();
    expect(find.textContaining('Not a run hoplens doctor saved'), findsOne);
    await tester.pump(const Duration(seconds: 5));
  }, variant: both);

  testWidgets('doctor: Overview asks why it does not work', (tester) async {
    final engine = FakeNetEngine();
    await pumpApp(tester, engine);
    await scrollTo(tester, find.text('Why doesn’t it work?'));
    await tester.tap(find.text('Why doesn’t it work?'));
    await tester.pumpAndSettle();
    expect(engine.doctored, hasLength(1));
    expect(find.text('No problem found'), findsOneWidget);
  }, variant: TargetPlatformVariant.only(TargetPlatform.android));

  testWidgets('doctor: a run opened in HopLens from another app', (
    tester,
  ) async {
    final messenger = tester.binding.defaultBinaryMessenger;
    const channel = MethodChannel('hoplens/files');
    Map<String, String>? waiting = {'text': _macRun};
    messenger.setMockMethodCallHandler(channel, (call) async {
      if (call.method != 'takeOpened') return null;
      final file = waiting;
      waiting = null;
      return file;
    });
    addTearDown(() => messenger.setMockMethodCallHandler(channel, null));
    Future<void> openedNow(Map<String, String> file) async {
      waiting = file;
      await messenger.handlePlatformMessage(
        channel.name,
        const StandardMethodCodec().encodeMethodCall(
          const MethodCall('opened'),
        ),
        (_) {},
      );
      await tester.pumpAndSettle();
    }

    // The file that started the app (AirDrop, Files, a messenger): its
    // report, kept with the saved runs.
    await pumpApp(tester, FakeNetEngine());
    await tester.pumpAndSettle();
    expect(find.text('DNS fails'), findsOneWidget);
    expect(find.textContaining('macOS 27.2.1'), findsOneWidget);
    expect(DoctorBaseline.instance.runs.where((r) => r.file), hasLength(1));

    // Opened again while the app runs: still one run.
    await openedNow({'text': _macRun});
    expect(DoctorBaseline.instance.runs.where((r) => r.file), hasLength(1));

    // What is not a run, or could not be read, says so.
    await openedNow({'text': 'hello'});
    expect(find.textContaining('Not a run hoplens doctor saved'), findsOne);
    await tester.pump(const Duration(seconds: 5));
    await openedNow({'error': 'the file is larger than 256 KB'});
    expect(find.text('Not opened: the file is larger than 256 KB'), findsOne);
    await tester.pump(const Duration(seconds: 5));
    expect(DoctorBaseline.instance.runs, hasLength(1));
  }, variant: both);

  testWidgets('subnet calculator: this network, IPv6, errors, split', (
    tester,
  ) async {
    await openTool(tester, 'Subnet calculator');
    // Starts with this phone's own network.
    expect(find.text('192.168.1.23/24'), findsOneWidget);
    expect(find.text('192.168.1.0/24'), findsWidgets);
    expect(find.text('255.255.255.0'), findsOneWidget);
    expect(find.text('192.168.1.1 – 192.168.1.254'), findsOneWidget);
    expect(find.text('254'), findsOneWidget);
    expect(find.text('Private (RFC 1918)'), findsOneWidget);

    await tester.enterText(field, '10.20.30.40 255.255.252.0');
    await tester.pumpAndSettle();
    expect(find.text('10.20.28.0/22'), findsWidgets);
    expect(find.text('10.20.31.255'), findsOneWidget);
    expect(find.text('1,022'), findsOneWidget);

    await tester.enterText(field, '10.20.30.40');
    await tester.pumpAndSettle();
    expect(
      find.text('Add the prefix length or the mask: 10.20.30.40/24'),
      findsOneWidget,
    );
    await tester.enterText(field, '10.0.0.1 255.0.255.0');
    await tester.pumpAndSettle();
    expect(
      find.text('255.0.255.0 is not a netmask: its ones are not contiguous'),
      findsOneWidget,
    );

    await tester.enterText(field, '2001:db8:85a3::8a2e:370:7334/56');
    await tester.pumpAndSettle();
    expect(find.text('2001:db8:85a3::/56'), findsWidgets);
    expect(find.text('Documentation'), findsOneWidget);
    expect(find.text('256'), findsWidgets); // /64 networks in a /56

    // Split into /58: four networks.
    await scrollTo(tester, find.text('Into /57'));
    await tester.tap(find.text('Into /57'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('/58 · 4 networks'));
    await tester.pumpAndSettle();
    await scrollTo(tester, find.text('2001:db8:85a3:c0::/58'));
    expect(find.text('2001:db8:85a3:40::/58'), findsOneWidget);
    expect(find.text('2001:db8:85a3:c0::/58'), findsOneWidget);

    await shareAs(tester, 'JSON file');
    final json = jsonDecode(shared.lastFileText) as Map<String, Object?>;
    expect(json['tool'], 'subnet');
    expect((json['subnet'] as Map)['network'], '2001:db8:85a3::');
    expect((json['subnet'] as Map)['prefix'], 56);
  }, variant: both);

  testWidgets('Wake-on-LAN: wakes, waits for it, keeps the device', (
    tester,
  ) async {
    final engine = FakeNetEngine()..asleepFor['192.168.1.20'] = 4;
    await openTool(tester, 'Wake-on-LAN', engine: engine);
    expect(find.text('Wake'), findsOneWidget);

    await tester.enterText(field.at(0), '00-1A-2B-3C-4D-5E');
    await tester.enterText(field.at(1), '192.168.1.20');
    await tester.pump();
    await tester.tap(find.text('Wake'));
    await tester.pump(const Duration(milliseconds: 100));
    expect(engine.woken.single, ('00:1a:2b:3c:4d:5e', null, 9));
    expect(find.textContaining('Waiting for 192.168.1.20'), findsOneWidget);
    expect(find.text('Stop'), findsOneWidget);
    for (var i = 0; i < 6; i++) {
      await tester.pump(const Duration(seconds: 2));
    }
    await tester.pumpAndSettle();
    expect(find.text('192.168.1.20 is awake'), findsOneWidget);
    expect(find.textContaining('It answered ping after'), findsOneWidget);
    expect(
      find.text('Sent to 255.255.255.255:9 and 192.168.1.255:9'),
      findsOneWidget,
    );

    // Saved under a name, then woken from the list through a router.
    await tester.tap(find.byTooltip('Save device'));
    await tester.pumpAndSettle();
    await tester.enterText(field.last, 'Office PC');
    await tester.tap(find.text('Save').last);
    await tester.pumpAndSettle();
    expect(WakeDevices.instance.devices.single.name, 'Office PC');
    await tester.enterText(field.at(1), '');
    await tester.enterText(field.at(2), 'home.example.net');
    await tester.tap(find.text('7 (echo)'));
    await tester.pumpAndSettle();
    await tester.tap(find.byTooltip('Update device'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Save').last);
    await tester.pumpAndSettle();
    final d = WakeDevices.instance.devices.single;
    expect([d.sendTo, d.port, d.host], ['home.example.net', 7, '']);

    await scrollTo(tester, find.text('Office PC'));
    await tester.tap(find.text('Office PC'));
    await tester.pumpAndSettle();
    await tester.tap(find.text('Wake').last);
    await tester.pumpAndSettle();
    expect(engine.woken.last, ('00:1a:2b:3c:4d:5e', 'home.example.net', 7));
    expect(find.text('Magic packet sent'), findsOneWidget);
    expect(find.text('Sent to 203.0.113.7:7'), findsOneWidget);
  }, variant: TargetPlatformVariant.only(TargetPlatform.android));

  testWidgets('Wake-on-LAN: a bad MAC, no answer, a send that fails', (
    tester,
  ) async {
    final engine = FakeNetEngine()..asleepFor['192.168.1.30'] = 1000;
    await openTool(tester, 'Wake-on-LAN', engine: engine);
    await tester.enterText(field.at(0), '00:1a:2b:3c:4d');
    await tester.pump();
    await tester.tap(find.text('Wake'));
    await tester.pumpAndSettle();
    expect(
      find.textContaining('"00:1a:2b:3c:4d" is not a MAC address'),
      findsOneWidget,
    );

    await tester.enterText(field.at(0), '001a.2b3c.4d5e');
    await tester.enterText(field.at(1), '192.168.1.30');
    await tester.tap(find.text('Wake'));
    await tester.pump(const Duration(milliseconds: 100));
    for (var i = 0; i < 70; i++) {
      await tester.pump(const Duration(seconds: 2));
    }
    await tester.pumpAndSettle();
    expect(find.text('No answer from 192.168.1.30 in 2 minutes'), findsOne);

    engine.wakeFails = true;
    await tester.tap(find.text('Wake'));
    await tester.pumpAndSettle();
    expect(
      find.text('There is no route to this address from here.'),
      findsOneWidget,
    );
  }, variant: TargetPlatformVariant.only(TargetPlatform.android));

  testWidgets('TLS check: the verdict, the certificate, trust and sharing', (
    tester,
  ) async {
    final engine = FakeNetEngine();
    await openTool(tester, 'TLS check', engine: engine);
    expect(
      find.text('Certificate, trust and interception of a server'),
      findsOneWidget,
    );
    await tester.tap(find.text('Check'));
    await tester.pumpAndSettle();
    expect(find.text('Valid certificate'), findsOneWidget);
    expect(
      find.text(
        'A valid certificate for example.com, from ISRG Root X1 '
        '(publicly trusted).',
      ),
      findsOneWidget,
    );
    expect(find.text('93.184.215.14:443 · TLS 1.3 · 31 days left'), findsOne);
    expect(find.text('example.com, www.example.com'), findsOneWidget);
    expect(find.text('20 Oct 2026 – 18 Jan 2027'), findsOneWidget);
    expect(find.text('31 days left'), findsOneWidget);
    expect(find.text('R11, issued by ISRG Root X1'), findsOneWidget);
    // By the public web and by this phone's own check.
    expect(find.text('Trusted'), findsNWidgets(2));
    await scrollTo(tester, find.text('Certificate Transparency'));
    expect(
      find.text('Good, as of 15 Dec 2026, signed by its CA'),
      findsOneWidget,
    );
    // The SCTs, their signatures checked against the browsers' log list.
    expect(
      find.textContaining(
        '2 SCTs from 2 operators, signatures check — enough for Chrome.\n'
        'Google Argon2026h2, 17 Dec 2026 — signature checks',
      ),
      findsOneWidget,
    );
    await scrollTo(tester, find.text('nginx/1.26.2'));
    expect(find.text('nginx/1.26.2'), findsOneWidget);

    await shareAs(tester, 'JSON file');
    final json = jsonDecode(shared.lastFileText) as Map<String, Object?>;
    expect(json['tool'], 'tls');
    final tls = json['tls'] as Map;
    expect(tls['format'], 'hoplens-tls/1');
    expect((tls['verdict'] as Map)['id'], 'ok');
    expect((tls['trust'] as Map)['public'], 'yes');
    expect((tls['trust'] as Map)['device'], 'yes');
    expect(((tls['chain'] as List).first as Map)['not_after'], '2027-01-18');
    final leaf = (tls['chain'] as List).first as Map;
    expect((leaf['scts'] as List).length, 2);
    expect((tls['ocsp'] as Map)['status'], 'good');
    expect((tls['ocsp'] as Map)['next_update'], '2026-12-22');
    expect(HistoryStore.instance.entries.first.tool, 'tls');
  }, variant: both);

  testWidgets('TLS check: revocation from the CA, SCTs in the handshake', (
    tester,
  ) async {
    final engine = FakeNetEngine();
    await openTool(tester, 'TLS check', engine: engine);
    Future<void> check(String target) async {
      if (field.evaluate().isEmpty) {
        await tester.scrollUntilVisible(
          field,
          -200,
          scrollable: find.byType(Scrollable).hitTestable().first,
        );
      }
      await tester.enterText(field, target);
      await tester.testTextInput.receiveAction(TextInputAction.go);
      await tester.pumpAndSettle();
    }

    await check('example.com');
    expect(find.text('Valid certificate'), findsOneWidget);
    await scrollTo(tester, find.text('Revocation, from its CA'));
    expect(find.text('Not revoked (OCSP, 17 Dec 2026)'), findsOneWidget);
    expect(
      find.text('Good, as of 15 Dec 2026, signed by its CA'),
      findsOneWidget,
    );
    // Kept in the check's own entry.
    expect(HistoryStore.instance.entries, hasLength(1));
    await shareAs(tester, 'JSON file');
    final json = jsonDecode(shared.lastFileText) as Map<String, Object?>;
    final revocation = (json['tls'] as Map)['revocation'] as Map;
    expect(revocation['status'], 'good');
    expect(revocation['source'], 'ocsp');
    expect((json['tls'] as Map)['handshake_scts'], isEmpty);
    final transparency = (json['tls'] as Map)['transparency'] as Map;
    expect(transparency['policy_met'], isTrue);
    expect(
      (transparency['scts'] as List).first,
      containsPair('status', 'valid'),
    );
    expect(((json['tls'] as Map)['ocsp'] as Map)['signed'], isTrue);

    // The CA says what the server's stapled answer does not.
    await check('ca-revoked.test');
    expect(find.text('The certificate is revoked'), findsOneWidget);
    expect(
      find.text("Revoked on 2026-12-17, says its CA's revocation list (CRL)."),
      findsOneWidget,
    );
    await scrollTo(tester, find.text('Revoked on 17 Dec 2026 (CRL)'));
    expect(find.text('Revoked on 17 Dec 2026 (CRL)'), findsOneWidget);

    await check('scts.test');
    const handshake =
        'Cloudflare Nimbus2026, 17 Dec 2026, in the handshake — signature checks';
    await scrollTo(tester, find.textContaining(handshake));
    expect(find.textContaining(handshake), findsOneWidget);

    // A forged SCT, and a stapled answer the CA did not sign.
    await check('ct-bad.test');
    await scrollTo(tester, find.textContaining('signature does not check'));
    expect(
      find.textContaining(
        "1 SCT, 1 with a signature that does not check — below Chrome's policy",
      ),
      findsOneWidget,
    );
    await check('forged-ocsp.test');
    await scrollTo(
      tester,
      find.text('Good, as of 15 Dec 2026; its signature does not check'),
    );

    // A self-signed certificate has no CA to ask.
    await check('192.168.1.1');
    await scrollTo(tester, find.text('Revocation, from its CA'));
    expect(
      find.text('Not known: a self-signed certificate: no CA to ask.'),
      findsOneWidget,
    );
    expect(HistoryStore.instance.entries, hasLength(6));
  }, variant: both);

  testWidgets('TLS check: the versions and ciphers a server accepts', (
    tester,
  ) async {
    final engine = FakeNetEngine();
    await openTool(tester, 'TLS check', engine: engine);
    await tester.tap(find.text('Check'));
    await tester.pumpAndSettle();
    const ask = 'Check which versions and ciphers it accepts';
    await scrollTo(tester, find.text(ask));
    expect(engine.tlsAsked, isEmpty);
    await tester.tap(find.text(ask));
    await tester.pumpAndSettle();
    expect(engine.tlsAsked, ['example.com']);
    expect(find.text('Current versions and ciphers'), findsOneWidget);
    expect(
      find.text(
        'Accepts TLS 1.2 and TLS 1.3, with 6 cipher suites, all with forward '
        'secrecy.',
      ),
      findsOneWidget,
    );
    // TLS 1.3's key exchange groups, a post-quantum one first.
    await scrollTo(tester, find.text('Key exchange (TLS 1.3)'));
    expect(
      find.text(
        'X25519MLKEM768 (post-quantum, preferred), x25519 and secp256r1.',
      ),
      findsOneWidget,
    );
    expect(find.text('Post-quantum'), findsOneWidget);
    await scrollTo(tester, find.textContaining('TLS13_AES_256_GCM_SHA384'));
    expect(find.textContaining('In the server’s own order.'), findsNWidgets(2));
    await scrollTo(tester, find.text('SSL 3.0'));
    expect(find.text('Refused: protocol_version.'), findsNWidgets(2));

    // Kept in the check's own history entry, and shared with it.
    expect(HistoryStore.instance.entries, hasLength(1));
    await shareAs(tester, 'JSON file');
    final json = jsonDecode(shared.lastFileText) as Map<String, Object?>;
    final accepts = (json['tls'] as Map)['accepts'] as Map;
    expect(accepts['grade'], 'ok');
    final versions = accepts['versions'] as List;
    expect((versions.first as Map)['version'], 'tls1.3');
    expect((accepts['groups'] as Map)['preferred'], 'X25519MLKEM768');
    expect(((versions.first as Map)['suites'] as List).length, 3);

    // An old router: deprecated versions and 3DES.
    await tester.scrollUntilVisible(
      field,
      -200,
      scrollable: find.byType(Scrollable).hitTestable().first,
    );
    await tester.enterText(field, '192.168.1.1');
    await tester.testTextInput.receiveAction(TextInputAction.go);
    await tester.pumpAndSettle();
    expect(find.text('Weak versions or ciphers'), findsNothing);
    await scrollTo(tester, find.text(ask));
    await tester.tap(find.text(ask));
    await tester.pumpAndSettle();
    expect(find.text('Weak versions or ciphers'), findsOneWidget);
    await scrollTo(tester, find.text('TLS 1.3 is not accepted.'));
    await scrollTo(
      tester,
      find
          .textContaining('TLS_RSA_WITH_3DES_EDE_CBC_SHA — 3DES, 64-bit blocks')
          .first,
    );
    expect(find.text('Yes, deprecated'), findsNWidgets(2));
    expect(HistoryStore.instance.entries, hasLength(2));
    await tester.pump(const Duration(seconds: 1));
  }, variant: both);

  testWidgets(
    'TLS check: interception, a self-signed router, STARTTLS, errors',
    (tester) async {
      final engine = FakeNetEngine();
      await openTool(tester, 'TLS check', engine: engine);
      Future<void> check(String target) async {
        if (field.evaluate().isEmpty) {
          await tester.scrollUntilVisible(
            field,
            -200,
            scrollable: find.byType(Scrollable).hitTestable().first,
          );
        }
        await tester.enterText(field, target);
        await tester.testTextInput.receiveAction(TextInputAction.go);
        await tester.pumpAndSettle();
      }

      await check('intercepted.test');
      expect(find.text('Intercepted by Kaspersky'), findsOneWidget);
      expect(find.text('No: unknown issuer'), findsOneWidget);

      await check('192.168.1.1');
      expect(find.text('Not trusted'), findsOneWidget);
      expect(find.text('OpenWrt (self-signed)'), findsOneWidget);

      // A company CA the phone has installed: this phone's own check
      // trusts it, the public web does not.
      await check('intranet.corp.test');
      expect(find.text('Trusted by this phone only'), findsOneWidget);
      await scrollTo(tester, find.text('This phone'));
      final apple = debugDefaultTargetPlatformOverride == TargetPlatform.iOS;
      final phone = find.ancestor(
        of: find.text('This phone'),
        matching: find.byType(apple ? CupertinoListTile : ListTile),
      );
      expect(
        find.descendant(of: phone, matching: find.text('Trusted')),
        findsOneWidget,
      );
      expect(find.text('No: unknown issuer'), findsOneWidget);

      await check('revoked.test');
      expect(find.text('The certificate is revoked'), findsOneWidget);
      const revoked = 'Revoked on 1 Dec 2026, signed by its CA';
      await scrollTo(tester, find.text(revoked));
      expect(find.text(revoked), findsOneWidget);

      // A URL's scheme reaches the core as typed (it picks the port and
      // STARTTLS there).
      await check('smtp://mx.example.com');
      expect(engine.tlsChecked.last.$1, 'smtp://mx.example.com');

      await check('expiring.test');
      expect(find.text('The certificate expires in 10 days'), findsOneWidget);

      await check('mail.example.com:587');
      expect(engine.tlsChecked.last.$1, 'mail.example.com:587');
      await scrollTo(tester, find.text('Greeting'));
      expect(find.text('SMTP'), findsOneWidget);
      expect(find.text('mx.example.com ESMTP Postfix (Debian/GNU)'), findsOne);

      await check('closed.test');
      expect(find.text('TLS check failed'), findsOneWidget);
      expect(
        find.textContaining('closed.test refused the connection on port 443'),
        findsOneWidget,
      );
      expect(find.text('Valid certificate'), findsNothing);
    },
    variant: both,
  );

  testWidgets('target: the Ports tab opens the TLS check of the target', (
    tester,
  ) async {
    final engine = FakeNetEngine();
    await pumpApp(tester, engine);
    await tester.enterText(field, 'example.com');
    await tester.testTextInput.receiveAction(TextInputAction.go);
    await tester.pumpAndSettle();
    await tapChoice(tester, 'Ports');
    await tester.pumpAndSettle();
    await tester.tap(find.text('TLS check'));
    await tester.pumpAndSettle();
    expect(engine.tlsChecked.single.$1, 'example.com');
    expect(find.text('Valid certificate'), findsOneWidget);

    // Another port, typed in the field.
    await tester.enterText(field.last, 'example.com:993');
    await tester.testTextInput.receiveAction(TextInputAction.go);
    await tester.pumpAndSettle();
    expect(engine.tlsChecked.last.$1, 'example.com:993');
    expect(find.text('93.184.215.14:993 · TLS 1.3 · 31 days left'), findsOne);
  }, variant: both);

  testWidgets('port scan: a custom list is checked', (tester) async {
    SharedPreferences.setMockInitialValues({
      'localNetworkExplained': true,
      'scanNoticeAccepted': true,
    });
    await openTool(tester, 'Port scan');
    await tapChoice(tester, 'Custom');
    await tester.pumpAndSettle();
    await tester.enterText(field.last, 'ssh');
    await tester.tap(find.text('Scan'));
    await tester.pumpAndSettle();
    expect(
      find.textContaining('"ssh" is not a port (1–65535) or range'),
      findsOneWidget,
    );

    await tester.enterText(field.last, '20-25, 80');
    await tester.tap(find.text('Scan again'));
    await tester.pumpAndSettle();
    expect(find.text('2 open · 5 closed · 0 no answer'), findsOneWidget);
  }, variant: both);

  testWidgets('target: Ports waits for Scan', (tester) async {
    await pumpApp(tester, FakeNetEngine());
    await tester.enterText(field, '192.168.1.1');
    await tester.testTextInput.receiveAction(TextInputAction.go);
    await tester.pumpAndSettle();
    await tapChoice(tester, 'Ports');
    await tester.pumpAndSettle();
    expect(
      find.text('Which TCP ports of the host accept connections'),
      findsOneWidget,
    );
    expect(find.text('Scan'), findsOneWidget);
  }, variant: both);

  testWidgets('router row offers hop actions', (tester) async {
    await pumpApp(tester, FakeNetEngine());
    await tester.pumpAndSettle();
    await tester.tap(find.text('Router'));
    await tester.pumpAndSettle();
    expect(find.text('ASN and WHOIS'), findsOneWidget);
    if (apple) expect(find.text('Cancel'), findsOneWidget);
  }, variant: both);

  testWidgets('IPv6-only network: overview, NAT64 trace, plain error', (
    tester,
  ) async {
    final engine = FakeNetEngine()..noIpv4 = true;
    await pumpApp(tester, engine);
    await tester.pumpAndSettle();

    // No public IPv4, but IPv6 and the router (found over IPv6) are shown.
    expect(find.textContaining('no IPv4 connectivity'), findsOneWidget);
    expect(find.textContaining('2001:db8:4a:1::23 · AS'), findsOneWidget);
    expect(find.textContaining('2001:db8:4a::1'), findsWidgets);

    // An IPv4 target is reached through NAT64.
    await tester.tap(find.text('Trace to 1.1.1.1'));
    await tester.pumpAndSettle();
    expect(find.text('64:ff9b::101:101 reached in 7 hops'), findsOneWidget);
    expect(find.text('2001:db8:200::17'), findsOneWidget);
  }, variant: both);

  testWidgets('overview keeps recent and favourite targets', (tester) async {
    await pumpApp(tester, FakeNetEngine());
    // A tall phone: the whole Overview is on screen.
    tester.view.physicalSize = const Size(1170, 7000);
    await tester.pumpAndSettle();
    // Section headers are upper case on iOS.
    Finder header(String text) =>
        find.textContaining(RegExp('^$text\$', caseSensitive: false));
    expect(header('Recent'), findsNothing);
    for (final host in ['example.com', '9.9.9.9']) {
      await tester.enterText(field.first, host);
      await tester.testTextInput.receiveAction(TextInputAction.go);
      await tester.pumpAndSettle();
      Navigator.of(tester.element(find.text('Trace').first)).pop();
      await tester.pumpAndSettle();
    }
    await tester.enterText(field.first, '');
    await tester.pump();
    expect(header('Recent'), findsOneWidget);
    expect(find.text('example.com'), findsOneWidget);
    expect(find.text('9.9.9.9'), findsOneWidget);

    // ☆ moves it to Favourites, under the search field.
    await tester.tap(
      find.descendant(
        of: find.ancestor(
          of: find.text('example.com'),
          matching: find.byType(Dismissible),
        ),
        matching: find.byIcon(apple ? CupertinoIcons.star : Icons.star_border),
      ),
    );
    await tester.pumpAndSettle();
    expect(header('Favourites'), findsOneWidget);
    expect(find.text('example.com'), findsOneWidget); // not also in Recent
    final prefs = await SharedPreferences.getInstance();
    expect(prefs.getStringList('favouriteTargets'), ['example.com']);
    expect(prefs.getStringList('recentTargets'), ['9.9.9.9', 'example.com']);

    // Tapping a saved target opens it again.
    await tester.tap(find.text('example.com'));
    await tester.pumpAndSettle();
    expect(find.text('Trace'), findsWidgets);
  }, variant: both);

  testWidgets('a recent target is removed by swiping it away', (tester) async {
    SharedPreferences.setMockInitialValues({
      'localNetworkExplained': true,
      'recentTargets': ['example.com', '9.9.9.9'],
    });
    await pumpApp(tester, FakeNetEngine());
    tester.view.physicalSize = const Size(1170, 7000);
    await tester.pumpAndSettle();
    await tester.drag(find.text('9.9.9.9'), const Offset(-600, 0));
    await tester.pumpAndSettle();
    expect(find.text('9.9.9.9'), findsNothing);
    final prefs = await SharedPreferences.getInstance();
    expect(prefs.getStringList('recentTargets'), ['example.com']);
  }, variant: both);

  group('saved bandwidth servers', () {
    test('kept newest first, once, without the pre-shared key', () async {
      SharedPreferences.setMockInitialValues({});
      final saved = SavedServers.instance;
      await saved.save(BwServer.xfr, ' nas.lan ');
      await saved.save(BwServer.iperf3, 'iperf.example.net:5201');
      await saved.save(BwServer.xfr, 'NAS.lan'); // the same, moved up
      expect(
        [for (final s in saved.servers) s.address],
        ['NAS.lan', 'iperf.example.net:5201'],
      );
      expect(saved.isSaved(BwServer.xfr, 'nas.LAN'), isTrue);
      expect(saved.isSaved(BwServer.iperf3, 'nas.lan'), isFalse); // other kind
      for (var i = 0; i < 25; i++) {
        await saved.save(BwServer.xfr, '10.0.0.$i');
      }
      expect(saved.servers.length, SavedServers.max);

      // A fresh start reads them back; unreadable data starts empty.
      saved.reset();
      await saved.load();
      expect(saved.servers.first.address, '10.0.0.24');
      SharedPreferences.setMockInitialValues({'bandwidthServers': '[{'});
      saved.reset();
      await saved.load();
      expect(saved.servers, isEmpty);
    });

    testWidgets('☆ saves the server, a tap uses it, ★ removes it', (
      tester,
    ) async {
      await openTool(tester, 'Bandwidth');
      await tester.enterText(field.at(0), 'nas.lan');
      await tester.enterText(field.at(1), 'secret-key'); // the PSK
      await tester.pump();
      await tapAction(tester, 'Save server');
      await tester.pumpAndSettle();
      final prefs = await SharedPreferences.getInstance();
      final stored = prefs.getString('bandwidthServers')!;
      expect(jsonDecode(stored), [
        {'kind': 'xfr', 'address': 'nas.lan'},
      ]);
      expect(stored, isNot(contains('secret')));

      // Another kind and address; the saved one brings both back.
      await tapChoice(tester, 'iperf3');
      await tester.enterText(field.at(0), 'iperf.example.net');
      await tester.pumpAndSettle();
      await tester.tap(find.text('nas.lan'));
      await tester.pumpAndSettle();
      expect(find.text('xfr server'), findsOneWidget);
      expect(
        tester.widget<EditableText>(field.at(0)).controller.text,
        'nas.lan',
      );

      // Saved: the toolbar star removes it.
      await tapAction(tester, 'Remove from saved servers');
      await tester.pumpAndSettle();
      expect(prefs.getString('bandwidthServers'), isNull);
      expect(find.textContaining('without the pre-shared key'), findsNothing);
    }, variant: both);
  });

  group('favourites', () {
    test('names, order and removal are kept', () async {
      SharedPreferences.setMockInitialValues({
        'favouriteTargets': ['example.com', '9.9.9.9', 'AS13335'],
      });
      final saved = SavedTargets.instance;
      await saved.load();
      await saved.rename('9.9.9.9', '  Quad9   resolver ');
      expect(saved.nameOf('9.9.9.9'), 'Quad9 resolver');
      expect(saved.labelOf('example.com'), 'example.com');
      await saved.rename('as13335', 'x' * 60); // same key as AS13335
      expect(saved.nameOf('AS13335'), 'x' * SavedTargets.maxName);
      await saved.rename('AS13335', '   '); // empty: back to the number
      expect(saved.nameOf('AS13335'), isNull);
      await saved.rename('other.example', 'Not a favourite');
      expect(saved.nameOf('other.example'), isNull);

      await saved.moveFavourite(0, 2); // to the end
      expect(saved.favourites, ['9.9.9.9', 'AS13335', 'example.com']);
      await saved.moveFavourite(2, 0); // and back to the start
      expect(saved.favourites, ['example.com', '9.9.9.9', 'AS13335']);

      // A fresh start reads the same; unstarring drops the name.
      saved.reset();
      await saved.load();
      expect(saved.favourites, ['example.com', '9.9.9.9', 'AS13335']);
      expect(saved.nameOf('9.9.9.9'), 'Quad9 resolver');
      await saved.toggleFavourite('9.9.9.9');
      await saved.toggleFavourite('9.9.9.9');
      expect(saved.favourites.last, '9.9.9.9');
      expect(saved.nameOf('9.9.9.9'), isNull);
      final prefs = await SharedPreferences.getInstance();
      expect(prefs.getString('favouriteNames'), isNull);
    });

    test('unreadable names do not lose the favourites', () async {
      SharedPreferences.setMockInitialValues({
        'favouriteTargets': ['example.com'],
        'favouriteNames': '{not json',
      });
      await SavedTargets.instance.load();
      expect(SavedTargets.instance.favourites, ['example.com']);
      expect(SavedTargets.instance.nameOf('example.com'), isNull);
    });

    testWidgets('named on Overview; renamed, reordered and removed in Edit', (
      tester,
    ) async {
      SharedPreferences.setMockInitialValues({
        'localNetworkExplained': true,
        'favouriteTargets': ['example.com', '9.9.9.9', 'AS13335'],
        'favouriteNames': '{"9.9.9.9":"Quad9"}',
      });
      await pumpApp(tester, FakeNetEngine());
      tester.view.physicalSize = const Size(1170, 7000);
      await tester.pumpAndSettle();
      // The name, with the address under it.
      expect(find.text('Quad9'), findsOneWidget);
      expect(find.text('9.9.9.9'), findsOneWidget);

      await tester.tap(find.text('Edit'));
      await tester.pumpAndSettle();
      expect(find.text('Quad9'), findsOneWidget);

      // Tap names it.
      await tester.tap(find.text('example.com'));
      await tester.pumpAndSettle();
      expect(find.text('Name this favourite'), findsOneWidget);
      await tester.enterText(field.last, 'Office web');
      await tester.tap(find.text('Save'));
      await tester.pumpAndSettle();
      expect(find.text('Office web'), findsOneWidget);
      final prefs = await SharedPreferences.getInstance();
      expect(jsonDecode(prefs.getString('favouriteNames')!), {
        '9.9.9.9': 'Quad9',
        'example.com': 'Office web',
      });

      // Drag the grip of the first row below the second.
      final grip = find.byIcon(
        apple ? CupertinoIcons.line_horizontal_3 : Icons.drag_handle,
      );
      final step =
          tester.getCenter(grip.at(1)).dy - tester.getCenter(grip.first).dy;
      final drag = await tester.startGesture(tester.getCenter(grip.first));
      for (var i = 0; i < 10; i++) {
        await drag.moveBy(Offset(0, (step + 4) / 10));
        await tester.pump(const Duration(milliseconds: 16));
      }
      await drag.up();
      await tester.pumpAndSettle();
      expect(SavedTargets.instance.favourites, [
        '9.9.9.9',
        'example.com',
        'AS13335',
      ]);
      expect(prefs.getStringList('favouriteTargets'), [
        '9.9.9.9',
        'example.com',
        'AS13335',
      ]);

      // Remove one: the red minus on iOS, the remove button on Android.
      final remove = apple
          ? find.descendant(
              of: find
                  .ancestor(
                    of: find.text('AS13335'),
                    matching: find.byType(Row),
                  )
                  .last,
              matching: find.byIcon(CupertinoIcons.minus_circle_fill),
            )
          : find.byTooltip('Remove AS13335 from favourites');
      await tester.tap(remove);
      await tester.pumpAndSettle();
      expect(find.text('AS13335'), findsNothing);

      // Back on Overview, in the new order.
      Navigator.of(tester.element(find.text('Quad9'))).pop();
      await tester.pumpAndSettle();
      expect(
        tester.getTopLeft(find.text('Quad9')).dy,
        lessThan(tester.getTopLeft(find.text('Office web')).dy),
      );
      expect(find.text('AS13335'), findsNothing);
    }, variant: both);

    testWidgets('long-press names a favourite; a screen reader moves it', (
      tester,
    ) async {
      final semantics = tester.ensureSemantics();
      SharedPreferences.setMockInitialValues({
        'localNetworkExplained': true,
        'favouriteTargets': ['example.com', '9.9.9.9'],
      });
      await pumpApp(tester, FakeNetEngine());
      tester.view.physicalSize = const Size(1170, 7000);
      await tester.pumpAndSettle();
      await tester.longPress(find.text('example.com'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Name…'));
      await tester.pumpAndSettle();
      await tester.enterText(field.last, 'Web');
      await tester.testTextInput.receiveAction(TextInputAction.done);
      await tester.pumpAndSettle();
      expect(find.text('Web'), findsOneWidget);
      expect(find.text('example.com'), findsOneWidget); // as the subtitle

      await tester.longPress(find.text('Web'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Edit favourites'));
      await tester.pumpAndSettle();
      // The row the screen reader reads ("Web, example.com") is the one
      // that offers Move down, on both platforms.
      final down = CustomSemanticsAction.getIdentifier(
        const CustomSemanticsAction(label: 'Move down'),
      );
      final node = tester.getSemantics(find.text('Web'));
      final data = node.getSemanticsData();
      expect(data.label, 'Web\nexample.com');
      expect(data.customSemanticsActionIds, contains(down));
      expect(data.hasAction(SemanticsAction.tap), isTrue); // rename
      node.owner!.performAction(node.id, SemanticsAction.customAction, down);
      await tester.pumpAndSettle();
      expect(SavedTargets.instance.favourites, ['9.9.9.9', 'example.com']);

      // The rename dialog also removes, for those who don't use the minus.
      await tester.tap(find.text('Web'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Remove from favourites'));
      await tester.pumpAndSettle();
      expect(SavedTargets.instance.favourites, ['9.9.9.9']);
      expect(find.text('Web'), findsNothing);
      semantics.dispose();
    }, variant: both);
  });

  testWidgets('ping runs, shows stats and stops', (tester) async {
    await openTool(tester, 'Ping', engine: FakeNetEngine(lossEvery: 4));
    expect(find.text('Host or IP address'), findsOneWidget);

    await tester.enterText(field, 'example.com');
    await tester.tap(find.text('Start'));
    await tester.pump(); // resolve
    await tester.pump(const Duration(seconds: 4)); // 1 immediate + 4 periodic

    expect(find.text('Pinging 93.184.215.14'), findsOneWidget);
    expect(find.text('Stop'), findsOneWidget);
    expect(figure('20%'), findsOneWidget); // 1 of 5 lost

    // The probe log is folded under the chart.
    expect(find.textContaining('reply from'), findsNothing);
    await tester.tap(find.text('Show log (5)'));
    await tester.pump();
    expect(find.textContaining('reply from 93.184.215.14'), findsWidgets);
    expect(find.text('timeout'), findsOneWidget); // seq 4 is lost
    await tester.tap(find.text('Hide log'));
    await tester.pump();
    expect(find.textContaining('reply from'), findsNothing);

    await tester.tap(find.text('Stop'));
    await tester.pumpAndSettle();
    expect(find.text('Start'), findsOneWidget);
  }, variant: both);

  testWidgets('folded ping log: why probes fail, and only the last 30', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(1170, 2532);
    tester.view.devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      HopLensApp(
        engine: FakeNetEngine(),
        home: PingScreen(
          engine: FakeNetEngine(),
          initialHost: '10.9.9.9',
          initialResults: [
            for (var seq = 1; seq <= 40; seq++)
              ProbeResult(
                seq: seq,
                kind: ProbeKind.unreachable,
                from: '192.168.1.1',
                icmpCode: 13,
              ),
          ],
        ),
      ),
    );
    await tester.pumpAndSettle();

    // Folded: the last odd answer says why everything is lost.
    expect(
      find.text('Last: unreachable from 192.168.1.1 (code 13)'),
      findsOneWidget,
    );
    await tester.tap(find.text('Show log (40)'));
    await tester.pump();
    await scrollTo(
      tester,
      find.text('The last 30 of 40 probes; Share has them all.'),
    );
    expect(find.text('#11'), findsOneWidget); // the 30th newest
    expect(find.text('#10'), findsNothing);
  }, variant: both);

  testWidgets('an unknown host is explained, with what to try', (tester) async {
    await openTool(tester, 'Ping');
    await tester.enterText(field, 'no-such-host.invalid');
    await tester.tap(find.text('Start'));
    await tester.pumpAndSettle();
    expect(find.text('This host name was not found.'), findsOneWidget);
    expect(find.textContaining('Check the spelling'), findsOneWidget);
    // The original error stays as a detail.
    expect(find.textContaining('Name or service not known'), findsOneWidget);
  }, variant: both);

  testWidgets('history keeps a finished ping to open, share and repeat', (
    tester,
  ) async {
    await openTool(tester, 'Ping');
    // The previous test's screens close as this one starts; start clean.
    HistoryStore.instance.reset();
    await tester.enterText(field, 'example.com');
    await tester.tap(find.text('Start'));
    await tester.pump();
    await tester.pump(const Duration(seconds: 3));
    await tester.tap(find.text('Stop'));
    await tester.pumpAndSettle();
    Navigator.of(tester.element(find.text('Start'))).pop();
    await tester.pumpAndSettle();

    await tester.tap(find.text('History'));
    await tester.pumpAndSettle();
    expect(find.text('Ping · example.com'), findsOneWidget);
    expect(find.textContaining('0.0% loss · avg'), findsOneWidget);
    // The network it ran on: Wi-Fi, and whose network the public address is.
    expect(find.textContaining(' · Wi-Fi · EXAMPLE-IX · '), findsOneWidget);

    await tester.tap(find.text('Ping · example.com'));
    await tester.pumpAndSettle();
    // The report as it was, with its facts, led by the network.
    expect(find.text('Network'), findsOneWidget);
    expect(find.text('Wi-Fi · AS64511 EXAMPLE-IX'), findsOneWidget);
    expect(find.text('93.184.215.14'), findsOneWidget);
    await shareAs(tester, 'Text');
    expect(
      shared.texts.single,
      startsWith('HopLens 0.64.0 · Ping · example.com'),
    );
    expect(
      shared.texts.single,
      contains(RegExp(r'\nNetwork +Wi-Fi · AS64511 EXAMPLE-IX\n')),
    );

    await tester.tap(find.text('Run again'));
    // The target screen opens on Ping, which starts at once.
    await tester.pump();
    await tester.pump(const Duration(seconds: 2));
    expect(find.text('Ping'), findsWidgets); // the target screen, on Ping
    // Stopping it saves a second result.
    await tester.tap(find.text('Stop'));
    await tester.pumpAndSettle();
    expect(HistoryStore.instance.entries.length, 2);
  }, variant: both);

  testWidgets('history: show the runs of one network', (tester) async {
    Report run(String target, int minute) => Report(
      tool: 'ping',
      title: 'Ping',
      target: target,
      appVersion: '1.0.0',
      time: clock.now().subtract(Duration(minutes: minute)),
      summary: '0.0% loss',
    );
    final store = HistoryStore.instance;
    store.save(
      run('club.example', 3),
      network: const RunNetwork(
        kind: 'Wi-Fi',
        asn: 9198,
        asName: 'KAZTELECOM-AS, KZ',
      ),
    );
    store.save(
      run('home.example', 2),
      network: const RunNetwork(
        kind: 'Mobile data',
        asn: 21299,
        asName: 'KAR-TEL-AS, KZ',
      ),
    );
    store.save(run('old.example', 1)); // saved before networks were kept
    await pumpApp(tester, FakeNetEngine());
    await tester.tap(find.text('History'));
    await tester.pumpAndSettle();
    expect(find.textContaining('Wi-Fi · KAZTELECOM-AS'), findsOneWidget);
    expect(find.textContaining('Mobile data · KAR-TEL-AS'), findsOneWidget);

    await tester.tap(
      find.byKey(const ValueKey('action:Show runs on one network')),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.text('Mobile data · KAR-TEL-AS'));
    await tester.pumpAndSettle();
    expect(find.text('Runs on Mobile data · KAR-TEL-AS'), findsOneWidget);
    expect(find.text('Ping · home.example'), findsOneWidget);
    expect(find.text('Ping · club.example'), findsNothing);
    expect(find.text('Ping · old.example'), findsNothing);

    await tester.tap(find.text('Show all'));
    await tester.pumpAndSettle();
    expect(find.text('Ping · club.example'), findsOneWidget);
    expect(find.text('Ping · old.example'), findsOneWidget);
  }, variant: both);

  testWidgets('a shared report names the network of the run', (tester) async {
    await openTool(tester, 'Ping');
    await tester.enterText(field, 'example.com');
    await tester.tap(find.text('Start'));
    await tester.pump();
    await tester.pump(const Duration(seconds: 2));
    await tester.tap(find.text('Stop'));
    await tester.pumpAndSettle();
    await shareAs(tester, 'JSON file');
    final json = jsonDecode(shared.lastFileText) as Map<String, Object?>;
    expect(json['network'], {
      'kind': 'Wi-Fi',
      'asn': 64511,
      'as_name': 'EXAMPLE-IX',
    });
    // History has the same network, noted when the run started.
    expect(
      HistoryStore.instance.entries.single.network?.provider,
      'EXAMPLE-IX',
    );
  }, variant: both);

  group('compare two runs', () {
    Report run(String tool, Map<String, Object?> json, {int minute = 0}) =>
        Report(
          tool: tool,
          title: tool,
          target: 'example.com',
          appVersion: '1.0.0',
          time: DateTime(2026, 12, 14, 10, minute),
          json: json,
        );
    Map<String, Object?> ping(double avg, double loss) => {
      'address': '93.184.215.14',
      'summary': {
        'sent': 60,
        'received': 60,
        'loss_pct': loss,
        'avg_ms': avg,
        'min_ms': avg - 1,
        'max_ms': avg + 5,
        'jitter_ms': 1.2,
        'p95_ms': avg + 3,
      },
    };
    Map<String, Object?> trace(List<String?> hops, double avg) => {
      'mode': 'single_path',
      'hops': [
        for (var i = 0; i < hops.length; i++)
          {
            'ttl': i + 1,
            'loss_pct': hops[i] == null ? 100.0 : 0.0,
            'avg_ms': hops[i] == null
                ? null
                : (i == hops.length - 1 ? avg : 5.0),
            'responders': [
              if (hops[i] != null) {'address': hops[i]},
            ],
          },
      ],
    };

    test('ping: slower and more loss, beyond the noise', () {
      final c = compareRuns(
        run('ping', ping(12, 0)),
        run('ping', ping(25, 3)),
      )!;
      expect(c.headline, 'Later run: More loss, slower.');
      final rows = {for (final r in c.sections.first.rows) r.label: r};
      expect(rows['Avg']!.change, Change.worse);
      expect(rows['Avg']!.later, '25 ms');
      expect(rows['Loss']!.change, Change.worse);
      // 12 → 13 ms is jitter, not a change.
      final same = compareRuns(
        run('ping', ping(12, 0)),
        run('ping', ping(13, 0.5)),
      )!;
      expect(same.headline, startsWith('No real change'));
    });

    test('traceroute: a new router, not a silent hop', () {
      final c = compareRuns(
        run(
          'traceroute',
          trace(['192.168.1.1', null, '198.51.100.17', '1.1.1.1'], 20),
        ),
        run(
          'traceroute',
          trace(['192.168.1.1', '10.20.0.1', '198.51.100.99', '1.1.1.1'], 21),
        ),
      )!;
      expect(
        c.headline,
        'The path changed at hop 3; the target answers as before.',
      );
      final route = {for (final r in c.sections[1].rows) r.label: r.change};
      expect(route['Hop 2'], Change.same); // was silent
      expect(route['Hop 3'], Change.differs);
      expect(route['Hop 4'], Change.same);
    });

    test('a comparison shares as text and JSON, grouped by section', () {
      final earlier = run(
        'traceroute',
        trace(['192.168.1.1', null, '198.51.100.17', '1.1.1.1'], 20),
      );
      final later = run(
        'traceroute',
        trace(['192.168.1.1', '10.20.0.1', '198.51.100.99', '1.1.1.1'], 31),
        minute: 30,
      );
      final c = compareRuns(earlier, later)!;
      final r = comparisonReport(earlier, later, c, appVersion: '2.0.0');
      expect(r.heading, 'HopLens 2.0.0 · traceroute comparison · example.com');
      expect(r.fileName('json'), startsWith('hoplens-compare-example.com-'));

      final lines = r.text().split('\n');
      // Both runs and the headline lead, like a report's facts.
      expect(
        lines,
        contains(matches(RegExp(r'^Earlier +2026-12-14 10:00:00 '))),
      );
      expect(lines, contains(matches(RegExp(r'^Later +2026-12-14 10:30:00 '))));
      expect(
        lines,
        contains(matches(RegExp(r'^Result +The path changed at hop 3; '))),
      );
      // A section name on its own line, its rows indented under it; the
      // change is a word, as text has no colour.
      expect(lines, contains('Route'));
      expect(
        lines,
        contains(
          matches(
            RegExp(r'^  Hop 3 +198\.51\.100\.17 +198\.51\.100\.99 +changed$'),
          ),
        ),
      );
      expect(lines, contains(matches(RegExp(r'^  Hop 2 +\* +10\.20\.0\.1$'))));
      expect(lines, contains(matches(RegExp(r'^  Avg +20 ms +31 ms +worse$'))));

      final json = jsonDecode(r.jsonText()) as Map<String, Object?>;
      expect(json['tool'], 'compare');
      expect(json['format'], 'hoplens-compare/1');
      expect(json['compared_tool'], 'traceroute');
      expect((json['earlier'] as Map)['result'], earlier.json);
      final route = (json['sections'] as List).cast<Map>().firstWhere(
        (s) => s['title'] == 'Route',
      );
      expect(
        (route['rows'] as List).cast<Map>().firstWhere(
          (row) => row['label'] == 'Hop 3',
        )['change'],
        'differs',
      );

      // Headings survive storage, like any report table.
      final back = Report.fromStored(r.toStored());
      expect(back.table!.headings, r.table!.headings);
      expect(back.text(), r.text());
    });

    test('bandwidth, LAN and port scans', () {
      final bw = compareRuns(
        run('bandwidth', {
          'server': 'xfr',
          'protocol': 'tcp',
          'direction': 'download',
          'streams': 1,
          'result': {'mbps': 400.0},
        }),
        run('bandwidth', {
          'server': 'xfr',
          'protocol': 'quic',
          'direction': 'download',
          'streams': 1,
          'result': {'mbps': 900.0},
        }),
      )!;
      expect(
        bw.headline,
        'The later test is faster. The tests differ in their settings.',
      );
      final lan = compareRuns(
        run('lan', {
          'hosts': [
            {'address': '192.168.1.1', 'name': 'router'},
            {'address': '192.168.1.9', 'hint': 'Printer'},
          ],
        }),
        run('lan', {
          'hosts': [
            {'address': '192.168.1.1', 'name': 'router'},
            {'address': '192.168.1.10', 'name': 'tv'},
          ],
        }),
      )!;
      expect(lan.headline, 'Devices: 1 new, 1 gone.');
      expect(
        [for (final r in lan.sections.last.rows) (r.label, r.change)],
        [('192.168.1.9', Change.gone), ('192.168.1.10', Change.added)],
      );
      final ports = compareRuns(
        run('ports', {
          'open': [
            {'port': 443, 'service': 'https'},
          ],
        }),
        run('ports', {
          'open': [
            {'port': 443, 'service': 'https'},
          ],
        }),
      )!;
      expect(ports.headline, 'The same open ports.');
      expect(compareRuns(run('ping', {}), run('lan', {})), isNull);
    });
  });

  testWidgets('history: compare a run with an earlier one', (tester) async {
    final semantics = tester.ensureSemantics();
    Report ping(int minute, double avg) => Report(
      tool: 'ping',
      title: 'Ping',
      target: 'example.com',
      appVersion: '1.0.0',
      time: clock.now().subtract(Duration(minutes: minute)),
      summary: 'avg ${avg.toStringAsFixed(0)} ms',
      json: {
        'summary': {'sent': 10, 'loss_pct': 0.0, 'avg_ms': avg},
      },
    );
    HistoryStore.instance
      ..save(ping(30, 12))
      ..save(ping(5, 40));
    await pumpApp(tester, FakeNetEngine());
    await tester.tap(find.text('History'));
    await tester.pumpAndSettle();
    await tester.tap(find.textContaining('avg 40 ms'));
    await tester.pumpAndSettle();
    await tapAction(tester, 'Compare with another run');
    await tester.pumpAndSettle();
    // One other run: it opens straight away, the older one first.
    expect(find.text('Later run: Slower.'), findsOneWidget);
    expect(find.text('12 ms'), findsOneWidget);
    expect(find.text('40 ms'), findsOneWidget);
    // A row reads as one: label, both values, and what changed.
    expect(
      find.bySemanticsLabel(RegExp(r'^Avg\n12 ms\n40 ms\nworse$')),
      findsOneWidget,
    );

    // Shared as text, image or JSON, like any result.
    await shareAs(tester, 'Text');
    final text = shared.texts.single;
    expect(
      text,
      startsWith('HopLens 0.64.0 · Ping comparison · example.com\n'),
    );
    expect(text, contains('Result   Later run: Slower.'));
    expect(text, matches(RegExp(r'\n  Avg +12 ms +40 ms +worse\n')));
    await shareAs(tester, 'JSON file');
    expect(shared.files.last.name, startsWith('hoplens-compare-example.com-'));
    final json = jsonDecode(shared.lastFileText) as Map<String, Object?>;
    expect(json['format'], 'hoplens-compare/1');
    expect(json['headline'], 'Later run: Slower.');
    semantics.dispose();
  }, variant: both);

  test('run network: kind, provider, VPN, cached lookup', () async {
    final probe = RunNetworkProbe.instance..reset();
    final engine = FakeNetEngine();
    final n = (await probe.current(engine))!;
    // Wi-Fi wins over mobile data, which phones keep up on Wi-Fi.
    expect(n.kind, 'Wi-Fi');
    expect(n.vpn, isFalse);
    expect(n.short, 'Wi-Fi · EXAMPLE-IX');
    expect(n.long, 'Wi-Fi · AS64511 EXAMPLE-IX');
    expect(RunNetwork.fromJson(n.toJson())!.long, n.long);

    // The same network within 10 minutes: no new lookup (it would fail).
    engine
      ..noIpv4 = true
      ..noIpv6 = true;
    expect((await probe.current(engine))!.provider, 'EXAMPLE-IX');

    // Offline: the kind alone, and nothing cached.
    probe.reset();
    final offline = (await probe.current(engine))!;
    expect(offline.short, 'Wi-Fi');
    expect(offline.asn, isNull);
    expect(RunNetwork.fromJson({'kind': 1}), isNull);
    expect(
      const RunNetwork(kind: 'Mobile data', vpn: true, asn: 9009).short,
      'Mobile data via VPN · AS9009',
    );
  });

  testWidgets('history: swipe deletes one, Clear deletes all', (tester) async {
    for (final host in ['a.example', 'b.example']) {
      HistoryStore.instance.save(
        Report(
          tool: 'traceroute',
          title: 'Traceroute',
          target: host,
          appVersion: '1.0.0',
          summary: 'reached in 5 hops',
        ),
      );
    }
    await pumpApp(tester, FakeNetEngine());
    await tester.tap(find.text('History'));
    await tester.pumpAndSettle();
    expect(find.text('Traceroute · a.example'), findsOneWidget);
    expect(find.textContaining('reached in 5 hops'), findsNWidgets(2));

    await tester.drag(
      find.text('Traceroute · a.example'),
      const Offset(-600, 0),
    );
    await tester.pumpAndSettle();
    expect(find.text('Traceroute · a.example'), findsNothing);
    expect(HistoryStore.instance.entries.length, 1);

    await tapAction(tester, 'Clear history');
    await tester.pumpAndSettle();
    await tester.tap(find.text('Clear'));
    await tester.pumpAndSettle();
    expect(HistoryStore.instance.entries, isEmpty);
    expect(find.textContaining('Finished runs appear here'), findsOneWidget);
  }, variant: both);

  testWidgets('ping keeps the screen on while it runs', (tester) async {
    final calls = watchKeepAwake(tester);
    await openTool(tester, 'Ping');
    await tester.tap(find.text('Start'));
    await tester.pump();
    await tester.pump(const Duration(seconds: 2));
    expect(calls, [true]);
    await tester.tap(find.text('Stop'));
    await tester.pumpAndSettle();
    expect(calls, [true, false]);
  }, variant: both);

  testWidgets('ping marks the time spent in the background', (tester) async {
    await openTool(tester, 'Ping');
    await tester.tap(find.text('Start'));
    await tester.pump();
    await tester.pump(const Duration(seconds: 3));
    await background(tester, const Duration(seconds: 90));
    // Probes went on here (Android keeps a backgrounded app running for a
    // while); iOS suspends it, and the line then says "no probes".
    expect(
      find.textContaining(
        RegExp(r'In the background .* \(1 min 30 s\) · \d+ probes'),
      ),
      findsOneWidget,
    );
    await tester.tap(find.text('Stop'));
    await tester.pumpAndSettle();
  }, variant: both);

  testWidgets('ping shares a summary as text and JSON', (tester) async {
    await openTool(tester, 'Ping', engine: FakeNetEngine(lossEvery: 4));
    // Nothing to share before a run.
    expect(actionEnabled(tester, 'Share'), isFalse);
    await tester.enterText(field, 'example.com');
    await tester.tap(find.text('Start'));
    await tester.pump();
    await tester.pump(const Duration(seconds: 4));
    await tester.tap(find.text('Stop'));
    await tester.pumpAndSettle();

    await shareAs(tester, 'Text');
    final text = shared.texts.single;
    expect(text, startsWith('HopLens 0.64.0 · Ping · example.com\n'));
    expect(text, contains('Address                93.184.215.14'));
    expect(text, contains('Loss                   20.0%'));
    expect(text, contains('timeout'));
    // An iPad popover needs a place to point at.
    expect(shared.lastOrigin, isNotNull);

    await shareAs(tester, 'JSON file');
    final json = jsonDecode(shared.lastFileText) as Map<String, Object?>;
    expect(json['address'], '93.184.215.14');
    expect((json['summary'] as Map)['sent'], 5);
    expect((json['probes'] as List).length, 5);
    expect(((json['probes'] as List)[3] as Map)['result'], 'timeout');
  }, variant: both);

  testWidgets('traceroute walks hops until the target answers', (tester) async {
    await openTool(tester, 'Traceroute');
    await tester.enterText(field, 'example.com');
    await tester.tap(find.text('Start'));
    await tester.pumpAndSettle();

    expect(find.text('93.184.215.14 reached in 7 hops'), findsOneWidget);
    expect(find.text('192.168.1.1'), findsOneWidget);
    expect(find.text('no reply'), findsOneWidget);
    // Paris traceroute: one flow, so one router of the load-balanced pair.
    expect(find.text('198.51.100.17'), findsOneWidget);
    expect(find.text('198.51.100.21'), findsNothing);
    // The target loses nothing, so that hop only rate-limits ICMP…
    expect(find.text('33% · ICMP limit'), findsOneWidget);
    expect(find.text('Trace again'), findsOneWidget);
    // …and the verdict says so.
    expect(find.textContaining('No loss to the target'), findsOneWidget);
    expect(find.textContaining('drops some replies'), findsOneWidget);
    // Hops are enriched with reverse DNS and origin AS.
    expect(find.text('ae1.core1.ala.example.net'), findsOneWidget);
    expect(find.text('AS64500 · EXAMPLE-TRANSIT'), findsOneWidget);

    // Share → Text: one aligned row per hop, names and AS included.
    await shareAs(tester, 'Text');
    final text = shared.texts.single;
    expect(text, contains('Result   93.184.215.14 reached in 7 hops'));
    expect(text, contains('198.51.100.17 ae1.core1.ala.example.net'));
    expect(text, contains('AS64500 EXAMPLE-TRANSIT'));
    final lines = text.split('\n');
    final header = lines.indexWhere((l) => l.startsWith('#  Host'));
    expect(header, greaterThan(0));
    expect(lines[header + 3], startsWith('3  *'));

    // Below the hops: the map, each hop in its address's country.
    await scrollTo(tester, find.text('Map'));
    const where =
        'Hop 4 in Germany, hops 5–6 in the Netherlands and hop 7 in the '
        'United States (the host).';
    expect(find.text(where), findsOneWidget);
    expect(find.bySemanticsLabel('Map of the trace. $where'), findsOneWidget);
    expect(find.textContaining('IP Geolocation by DB-IP'), findsOneWidget);
    // …and the JSON gives the country of each responder.
    await shareAs(tester, 'JSON file');
    final json = jsonDecode(shared.lastFileText) as Map<String, Object?>;
    final hops = json['hops'] as List;
    expect(
      (((hops[3] as Map)['responders'] as List).single as Map)['country'],
      'DE',
    );
    expect(
      ((hops[0] as Map)['responders'] as List).single,
      isNot(contains('country')),
    );
  }, variant: both);

  group('path graph', () {
    MultipathHop hop(int ttl, Map<String, List<int>> routers, {int? sent}) =>
        MultipathHop(
          ttl: ttl,
          routers: [
            for (final MapEntry(key: a, value: flows) in routers.entries)
              PathRouter(
                address: a,
                flows: Uint16List.fromList(flows),
                avgMs: 1,
                isTarget: a == 'T',
              ),
          ],
          sent: sent ?? routers.values.fold(0, (n, f) => n + f.length),
          lost: 0,
          isFinal: routers.containsKey('T'),
        );
    Map<String, int> links(PathGraph g) => {
      for (final l in g.links)
        '${l.from.address ?? '*'}@${l.from.ttl}→${l.to.address ?? '*'}@${l.to.ttl}':
            l.flows,
    };

    test('a diamond: the extra flows pass the single routers around it', () {
      // MDA: 6 flows at the single-router hops, 11 at the wide one.
      final g = buildPathGraph([
        hop(1, {
          'R': [0, 1, 2, 3, 4, 5],
        }),
        hop(2, {
          'A': [0, 2, 4, 6, 8, 10],
          'B': [1, 3, 5, 7, 9],
        }),
        hop(3, {
          'T': [0, 1, 2, 3, 4, 5],
        }),
      ]);
      expect(g.branches, isTrue);
      expect(g.width, 2);
      expect(links(g), {
        'R@1→A@2': 6,
        'R@1→B@2': 5,
        'A@2→T@3': 6,
        'B@2→T@3': 5,
      });
      expect(
        describePathGraph(g),
        'Path graph, 3 hops. Hop 2: 2 routers, A, 6 flows; B, 5 flows. '
        'The paths meet again at hop 3, T.',
      );
    });

    test('a tap finds the router whose cell holds it', () {
      final g = buildPathGraph([
        hop(1, {
          'R': [0, 1],
        }),
        hop(2, {
          'A': [0],
          'B': [1],
        }),
      ]);
      final layout = GraphLayout(g, const Size(228, 80), 40);
      expect(layout.nodeAt(const Offset(10, 10)), isNull); // TTL gutter
      expect(layout.nodeAt(const Offset(200, 10))!.address, 'R');
      expect(layout.nodeAt(const Offset(60, 50))!.address, 'A');
      expect(layout.nodeAt(const Offset(200, 50))!.address, 'B');
      expect(layout.nodeAt(const Offset(200, 90)), isNull); // below
      expect(layout.center(g.levels[1][1]), const Offset(178, 52));
    });

    test('a silent hop is one "*" every flow passes', () {
      final g = buildPathGraph([
        hop(1, {
          'R': [0, 1, 2],
        }),
        hop(2, {}, sent: 6),
        hop(3, {
          'C': [0, 2],
          'D': [1],
        }),
      ]);
      expect(g.levels[1].single.address, isNull);
      expect(links(g), {'R@1→*@2': 3, '*@2→C@3': 2, '*@2→D@3': 1});
    });

    test('a flow lost at a wide hop links across it', () {
      final g = buildPathGraph([
        hop(1, {
          'R': [0, 1, 2, 3, 4],
        }),
        hop(2, {
          'A': [0, 2],
          'B': [1, 3],
        }, sent: 5), // flow 4 lost
        hop(3, {
          'C': [0, 1, 4],
          'D': [2, 3],
        }),
      ]);
      final l = links(g);
      expect(l['R@1→C@3'], 1); // flow 4 skips hop 2
      expect(l['A@2→C@3'], 1);
      expect(l['A@2→D@3'], 1);
      expect(l['B@2→C@3'], 1);
      expect(l['B@2→D@3'], 1);
      expect(
        describePathGraph(
          buildPathGraph([
            hop(1, {
              'R': [0],
            }),
            hop(2, {
              'T': [0],
            }),
          ]),
        ),
        'Path graph, 2 hops. One router at every hop: no load balancing.',
      );
    });
  });

  testWidgets('traceroute over UDP on Android, ICMP only on iOS', (
    tester,
  ) async {
    final engine = FakeNetEngine();
    await openTool(tester, 'Traceroute', engine: engine);
    await tester.enterText(field, 'example.com');
    if (apple) {
      // iOS gives UDP sockets no Time Exceeded: no choice to make.
      expect(find.text('UDP'), findsNothing);
      return;
    }
    await tapChoice(tester, 'UDP');
    await tester.pumpAndSettle();
    expect(
      find.text('Over UDP to port 33434, as games, calls and QUIC travel'),
      findsOneWidget,
    );
    // (Overview probed the router over ICMP before.)
    engine.traceProtocols.clear();
    await tester.tap(find.text('Start'));
    await tester.pumpAndSettle();
    expect(find.text('93.184.215.14 reached in 7 hops'), findsOneWidget);
    expect(engine.traceProtocols.toSet(), {TraceProtocol.udp});

    // Back to ICMP: the trace runs again over ICMP.
    engine.traceProtocols.clear();
    await tapChoice(tester, 'ICMP');
    await tester.pumpAndSettle();
    expect(engine.traceProtocols.toSet(), {TraceProtocol.icmp});

    // All paths keeps the protocol.
    await tapChoice(tester, 'UDP');
    await tester.pumpAndSettle();
    engine.traceProtocols.clear();
    await tapChoice(tester, 'All paths');
    await tester.pumpAndSettle();
    expect(engine.traceProtocols.toSet(), {TraceProtocol.udp});
  }, variant: both);

  testWidgets('traceroute: all paths finds every router of a hop', (
    tester,
  ) async {
    await openTool(tester, 'Traceroute');
    // A tall phone: the graph and every hop are on screen.
    tester.view.physicalSize = const Size(1170, 7000);
    await tester.pumpAndSettle();
    await tester.enterText(field, 'example.com');

    // Nothing ran yet, so switching mode does not start a trace.
    await tapChoice(tester, 'All paths');
    await tester.pumpAndSettle();
    expect(
      find.text('Every router of every load-balanced path, hop by hop'),
      findsOneWidget,
    );

    await tester.tap(find.text('Start'));
    await tester.pumpAndSettle();
    expect(
      find.text('93.184.215.14 reached in 7 hops · up to 2 paths'),
      findsOneWidget,
    );
    expect(find.text('198.51.100.17'), findsOneWidget);
    expect(find.text('198.51.100.21'), findsOneWidget);
    expect(find.text('6 of 11 flows'), findsOneWidget);
    expect(find.text('5 of 11 flows'), findsOneWidget);
    expect(find.text('load-balanced: 2 routers'), findsOneWidget);
    expect(find.text('6 flows, none answered'), findsOneWidget);
    expect(find.text('6 flows, 2 lost'), findsOneWidget);
    // The diamond at hop 4, drawn above the list and read out.
    expect(find.text('Paths'), findsOneWidget);
    expect(
      find.bySemanticsLabel(
        'Path graph, 7 hops. Hop 4: 2 routers, 198.51.100.17, 6 flows; '
        '198.51.100.21, 5 flows. The paths meet again at hop 5, 203.0.113.9.',
      ),
      findsOneWidget,
    );

    // Tapping a router in the graph opens its hop actions: hop 4's second
    // router sits in the right half of the 4th of 7 rows.
    final graph = tester.getRect(find.byType(PathGraphView));
    final row = graph.height / 7;
    Offset cell(int level, double x) => Offset(
      graph.left + GraphLayout.gutter + (graph.width - GraphLayout.gutter) * x,
      graph.top + row * (level + 0.5),
    );
    await tester.tapAt(cell(2, 0.5)); // hop 3: "*", nothing to act on
    await tester.pumpAndSettle();
    expect(find.text('Ping this hop'), findsNothing);
    await tester.tapAt(cell(3, 0.75));
    await tester.pumpAndSettle();
    expect(find.text('198.51.100.21'), findsNWidgets(2)); // list + sheet
    expect(find.text('Ping this hop'), findsOneWidget);
    if (apple) {
      await tester.tap(find.text('Cancel'));
    } else {
      await tester.tapAt(const Offset(20, 20));
    }
    await tester.pumpAndSettle();

    // A router of the load-balanced hop has the usual hop actions.
    await tester.tap(find.text('198.51.100.21'));
    await tester.pumpAndSettle();
    expect(
      find.textContaining(RegExp(r'^Hop 4 · .* · 2 paths$')),
      findsOneWidget,
    );
    expect(find.text('Path MTU to this hop'), findsOneWidget);
    if (apple) {
      await tester.tap(find.text('Cancel'));
    } else {
      await tester.tapAt(const Offset(20, 20));
    }
    await tester.pumpAndSettle();

    // Back to a single path: traces again, one router per hop.
    await tapChoice(tester, 'Single path');
    await tester.pumpAndSettle();
    expect(find.text('93.184.215.14 reached in 7 hops'), findsOneWidget);
    expect(find.text('198.51.100.21'), findsNothing);
  }, variant: both);

  testWidgets('path MTU: the PPPoE router reports 1492', (tester) async {
    await openTool(tester, 'Path MTU');
    await tester.enterText(field, 'example.com');
    await tester.tap(find.text('Start'));
    await tester.pumpAndSettle();

    expect(
      find.text('Path MTU to 93.184.215.14 · 3 sizes tested'),
      findsOneWidget,
    );
    expect(find.text('1492 bytes'), findsNWidgets(2)); // result + probe row
    expect(find.text('Typical of PPPoE (DSL, fibre)'), findsOneWidget);
    expect(find.text('1452 bytes'), findsOneWidget); // TCP MSS
    expect(find.text('Too big · 192.168.1.1 reports MTU 1492'), findsOneWidget);
    expect(find.text('Test again'), findsOneWidget);

    // The reporting router has the hop actions.
    await tester.tap(find.text('192.168.1.1'));
    await tester.pumpAndSettle();
    expect(find.text('Ping this hop'), findsOneWidget);
  }, variant: both);

  test('black hole: where large packets vanish, in words', () {
    MtuHop h(int ttl, String? router, {bool target = false}) => MtuHop(
      ttl: ttl,
      router: router,
      isTarget: target,
      smallAnswered: true,
      largeReached: false,
    );
    BlackHoleHops t({int? reached, String? by, int? lost}) => BlackHoleHops(
      small: 1200,
      large: 1201,
      hops: [h(1, '10.0.0.1'), h(2, '10.0.0.2'), h(3, null, target: true)],
      reachedTtl: reached,
      reachedBy: by,
      lostAt: lost,
    );
    expect(
      blackHoleWhere(t(reached: 2, by: '10.0.0.2', lost: 3)),
      'Packets of 1201 bytes reach 10.0.0.2 (hop 2) and vanish before the '
      'target (hop 3).',
    );
    expect(
      blackHoleWhere(t(lost: 1)),
      'Packets of 1201 bytes do not reach even hop 1, 10.0.0.1: your own '
      'router or its link drops them.',
    );
    expect(blackHoleWhere(t()), startsWith('Where they vanish could not'));
  });

  testWidgets('path MTU: a black hole is found by timeouts', (tester) async {
    await openTool(
      tester,
      'Path MTU',
      engine: FakeNetEngine()..mtuBlackHole = true,
    );
    await tester.tap(find.text('Start'));
    await tester.pumpAndSettle();

    expect(find.text('1428 bytes'), findsWidgets);
    expect(
      find.text('Black hole: larger packets vanish silently'),
      findsOneWidget,
    );
    // Hop by hop: where the large packets stop.
    await scrollTo(tester, find.textContaining('Packets of 1429 bytes'));
    expect(
      find.text(
        'Packets of 1429 bytes reach 10.20.0.1 (hop 2) and vanish before '
        'hop 4 (198.51.100.17). The hops between do not answer, so the drop '
        'is somewhere from hop 2 to hop 4.',
      ),
      findsOneWidget,
    );
    expect(find.text('1429 bytes pass'), findsNWidgets(2));
    expect(find.text('not answering'), findsOneWidget); // hop 3
    expect(find.text('1429 bytes lost'), findsNWidgets(4)); // 4–6, target
    // A router in it has the hop actions.
    await tester.tap(find.text('10.20.0.1'));
    await tester.pumpAndSettle();
    expect(find.text('Ping this hop'), findsOneWidget);
    if (apple) {
      await tester.tap(find.text('Cancel'));
    } else {
      await tester.tapAt(const Offset(20, 20));
    }
    await tester.pumpAndSettle();
    // The log below shows the sizes that vanished.
    await tester.dragUntilVisible(
      find.text('1440 bytes'),
      find.byType(Scrollable).first,
      const Offset(0, -200),
    );
    await tester.pumpAndSettle();
    expect(find.text('No answer'), findsWidgets);
  }, variant: both);

  testWidgets('path MTU: jumbo frames on the LAN', (tester) async {
    await openTool(
      tester,
      'Path MTU',
      engine: FakeNetEngine()..jumboPasses = true,
    );
    await tester.enterText(field, '192.168.1.20');
    await tester.tap(find.text('Start'));
    await tester.pumpAndSettle();
    expect(find.text('9000 bytes'), findsWidgets);
    expect(find.textContaining('Jumbo frames: the usual size'), findsOne);
    expect(find.text('9000 bytes (jumbo)'), findsOneWidget);
  }, variant: both);

  testWidgets('path MTU: a switch without jumbo frames', (tester) async {
    await openTool(
      tester,
      'Path MTU',
      engine: FakeNetEngine()..jumboPasses = false,
    );
    await tester.enterText(field, '192.168.1.20');
    await tester.tap(find.text('Start'));
    await tester.pumpAndSettle();
    expect(find.text('Jumbo frames do not get through'), findsOneWidget);
    expect(
      find.textContaining("This device's link takes 9000 bytes, but packets "),
      findsOneWidget,
    );
    await scrollTo(tester, find.textContaining('Packets of 1501 bytes'));
    expect(
      find.text(
        'Packets of 1501 bytes do not reach the target on your own network: '
        "a switch on the way or the target's own link drops them.",
      ),
      findsOneWidget,
    );
  }, variant: both);

  testWidgets('path MTU: a plain error on an IPv6-only network', (
    tester,
  ) async {
    await openTool(tester, 'Path MTU', engine: FakeNetEngine()..noIpv4 = true);
    await tester.enterText(field, '192.0.2.1');
    await tester.tap(find.text('Start'));
    await tester.pumpAndSettle();
    // The IPv4 literal goes through NAT64, so the test still runs.
    expect(
      find.text('Path MTU to 64:ff9b::c000:201 · 3 sizes tested'),
      findsOneWidget,
    );
    expect(find.text('1432 bytes'), findsOneWidget); // TCP MSS over IPv6
  }, variant: both);

  Future<void> lookup(WidgetTester tester, String query) async {
    // The query field; results may hold selectable text too.
    await tester.enterText(field.first, query);
    await tester.testTextInput.receiveAction(TextInputAction.search);
    await tester.pumpAndSettle();
  }

  testWidgets('DNS lookup shows records and switches type', (tester) async {
    await openTool(tester, 'DNS / WHOIS / ASN');
    await lookup(tester, 'example.com');

    expect(find.text('104.16.132.229'), findsOneWidget);
    expect(find.text('via 1.1.1.1:53 · 18 ms · No Error'), findsOneWidget);

    if (apple) {
      // HIG: a pull-down choice (action sheet), not chips.
      await tester.tap(find.text('Record type'));
      await tester.pumpAndSettle();
    }
    await tester.tap(find.text('MX'));
    await tester.pumpAndSettle();
    expect(find.text('10 mx1.example.net'), findsOneWidget);
    expect(find.text('104.16.132.229'), findsNothing);
  }, variant: both);

  testWidgets('ASN lookup for a public and a private address', (tester) async {
    await openTool(tester, 'DNS / WHOIS / ASN');
    await tapChoice(tester, 'ASN');
    await tester.pumpAndSettle();

    await lookup(tester, '1.1.1.1');
    expect(find.text('AS13335'), findsOneWidget);
    expect(find.text('CLOUDFLARENET, US'), findsOneWidget);
    expect(find.text('1.1.1.0/24'), findsOneWidget);

    await lookup(tester, '192.168.1.1');
    expect(
      find.text('192.168.1.1 is private, reserved or not announced in BGP'),
      findsOneWidget,
    );
  }, variant: both);

  testWidgets('DNS server: network, custom, and the blocked-public hint', (
    tester,
  ) async {
    final engine = FakeNetEngine()..publicDnsBlocked = true;
    await openTool(tester, 'DNS / WHOIS / ASN', engine: engine);
    await lookup(tester, 'example.com');

    // Public resolvers time out: say so and offer the network's server.
    expect(find.text('The DNS server did not answer.'), findsOneWidget);
    await tester.tap(find.text('Use this network’s DNS server'));
    await tester.pumpAndSettle();
    expect(engine.lastDnsServer, '192.168.1.1');
    expect(find.text('via 192.168.1.1:53 · 18 ms · No Error'), findsOneWidget);
    expect(find.text('192.168.1.1'), findsOneWidget); // the tile's detail
    expect(find.text('This network'), findsOneWidget);

    // Custom: the address field appears; the choice is kept.
    await tester.tap(find.text('DNS server'));
    await tester.pumpAndSettle();
    await tapChoice(tester, 'Custom');
    await tester.pumpAndSettle();
    expect(find.text('Enter the DNS server’s IP address.'), findsNothing);
    await tester.enterText(field.at(1), '9.9.9.9');
    await tester.testTextInput.receiveAction(TextInputAction.search);
    await tester.pumpAndSettle();
    expect(engine.lastDnsServer, '9.9.9.9');
    expect(find.text('via 9.9.9.9:53 · 18 ms · No Error'), findsOneWidget);
    final prefs = await SharedPreferences.getInstance();
    expect(prefs.getString('dnsServerMode'), 'custom');
    expect(prefs.getString('dnsCustomServer'), '9.9.9.9');
  }, variant: both);

  testWidgets('DNS server: a phone that reports none asks for one', (
    tester,
  ) async {
    SharedPreferences.setMockInitialValues({'dnsServerMode': 'network'});
    final engine = FakeNetEngine()..systemDns = const [];
    await openTool(tester, 'DNS / WHOIS / ASN', engine: engine);
    await lookup(tester, 'example.com');
    expect(
      find.textContaining('This phone did not report its DNS servers.'),
      findsOneWidget,
    );
    expect(find.text('Not reported by this phone'), findsOneWidget);
  }, variant: both);

  testWidgets('lookup pivots: NS → A, AS → WHOIS', (tester) async {
    await openTool(tester, 'DNS / WHOIS / ASN');
    if (apple) {
      await tester.tap(find.text('Record type'));
      await tester.pumpAndSettle();
    }
    await tester.tap(find.text('NS'));
    await tester.pumpAndSettle();
    await lookup(tester, 'example.com');

    final ns = find.byKey(const ValueKey('action:Look up ns3.cloudflare.com'));
    await tester.ensureVisible(ns);
    await tester.tap(ns);
    await tester.pumpAndSettle();
    // A new page: the name server's addresses.
    expect(find.text('104.16.132.229'), findsOneWidget);
    final asn = find.byKey(
      const ValueKey('action:Origin AS of 104.16.132.229'),
    );
    expect(asn, findsOneWidget);

    Navigator.of(tester.element(asn)).pop();
    await tester.pumpAndSettle();
    expect(find.text('ns3.cloudflare.com'), findsOneWidget);

    await tester.scrollUntilVisible(
      find.text('ASN'),
      -200,
      scrollable: find.byType(Scrollable).last,
    );
    await tester.pumpAndSettle();
    await tapChoice(tester, 'ASN');
    await tester.pumpAndSettle();
    await lookup(tester, '1.1.1.1');
    final whois = find.text('WHOIS for AS13335');
    await tester.scrollUntilVisible(
      whois,
      200,
      scrollable: find.byType(Scrollable).last,
    );
    await tester.tap(whois);
    await tester.pumpAndSettle();
    expect(find.textContaining('Domain Name: AS13335'), findsOneWidget);
  }, variant: both);

  test('DNS pivots follow names and addresses only', () {
    DnsRecord r(String type, String data) =>
        DnsRecord(name: 'example.com', rtype: type, ttl: 300, data: data);
    expect(dnsPivot(r('A', '192.0.2.1'))?.mode, LookupMode.asn);
    expect(dnsPivot(r('AAAA', '2001:db8::1'))?.query, '2001:db8::1');
    expect(dnsPivot(r('NS', 'ns1.example.net'))?.query, 'ns1.example.net');
    expect(dnsPivot(r('MX', '10 mx.example.net'))?.query, 'mx.example.net');
    expect(dnsPivot(r('MX', '0 .')), isNull); // null MX (RFC 7505)
    expect(
      dnsPivot(r('SRV', '10 5 5060 sip.example.net'))?.query,
      'sip.example.net',
    );
    expect(
      dnsPivot(r('SOA', 'ns1.example.net. admin.example.net. 1 2 3 4 5'))
          ?.query,
      'ns1.example.net',
    );
    expect(dnsPivot(r('TXT', 'v=spf1 -all')), isNull);
    expect(dnsPivot(r('CNAME', 'www.example.net'))?.mode, LookupMode.dns);
  });

  testWidgets('WHOIS shows the referral chain', (tester) async {
    await openTool(tester, 'DNS / WHOIS / ASN');
    await tapChoice(tester, 'WHOIS');
    await tester.pumpAndSettle();
    await lookup(tester, 'example.com');

    expect(find.text('whois.iana.org'), findsOneWidget);
    expect(find.text('whois.verisign-grs.com'), findsOneWidget);
    expect(find.textContaining('Domain Name: EXAMPLE.COM'), findsOneWidget);
  }, variant: both);

  testWidgets('network info shows public IPs, first hop and interfaces', (
    tester,
  ) async {
    await openTool(tester, 'Network info');

    // Wi-Fi (the router is in its subnet); the hop past it is private.
    expect(find.text('Behind NAT, possibly twice'), findsOneWidget);
    expect(find.text('IPv6 works'), findsOneWidget);
    expect(find.text('203.0.113.77'), findsOneWidget);
    expect(find.text('203.0.113.0/24 · KZ'), findsOneWidget);
    expect(find.text('2001:db8:4a:1::23'), findsOneWidget); // public IPv6
    expect(find.text('2001:db8:4a::/48 · KZ'), findsOneWidget);
    final list = find.byType(Scrollable).last;
    await tester.scrollUntilVisible(
      find.text('Wi-Fi  wlan0', findRichText: true),
      200,
      scrollable: list,
    );
    expect(find.text('192.168.1.1'), findsOneWidget); // first hop
    expect(find.text('192.168.1.23/24'), findsOneWidget);
    await tester.scrollUntilVisible(
      find.text('carrier NAT'),
      200,
      scrollable: list,
    );
    expect(find.text('100.72.14.9/30'), findsOneWidget);
    expect(
      find.text('Mobile data  rmnet_data0', findRichText: true),
      findsOneWidget,
    );

    await tester.scrollUntilVisible(
      find.text('Loopback  lo', findRichText: true),
      200,
      scrollable: list,
    );
    expect(find.text('127.0.0.1/8'), findsOneWidget);
  }, variant: both);

  testWidgets('network info without IPv6', (tester) async {
    await openTool(
      tester,
      'Network info',
      engine: FakeNetEngine()..noIpv6 = true,
    );

    expect(find.textContaining('no IPv6 connectivity'), findsOneWidget);
    expect(find.text('No IPv6 on this network'), findsOneWidget);
    expect(find.text('203.0.113.77'), findsOneWidget);
  }, variant: both);

  test('connection verdict: NAT, CGNAT, no NAT, IPv6-only', () {
    PublicIp ip(String a) => PublicIp(ip: a);
    NetInterface iface(String name, String a, int len) => NetInterface(
      name: name,
      up: true,
      loopback: false,
      addresses: [
        IfAddress(ip: a, prefixLen: len, scope: 'test', isIpv6: false),
      ],
    );
    final wifi = iface('wlan0', '192.168.1.23', 24);
    final mobile = iface('pdp_ip0', '10.71.4.9', 32);
    String judge({
      PublicIp? v4,
      PublicIp? v6,
      List<NetInterface> ifaces = const [],
      String? hop1,
      String? hop2,
    }) => judgeNetwork(
      v4: v4,
      v6: v6,
      interfaces: ifaces,
      hop1: hop1,
      hop2: hop2,
    ).ipv4.headline;

    final pub = ip('203.0.113.7');
    expect(
      judge(v4: pub, ifaces: [wifi], hop1: '192.168.1.1', hop2: '198.51.100.1'),
      'Behind your router’s NAT',
    );
    expect(
      judge(v4: pub, ifaces: [wifi], hop1: '192.168.1.1', hop2: '100.80.0.1'),
      'Carrier-grade NAT behind your router',
    );
    // Mobile data with a private address: the operator's NAT, even with
    // Wi-Fi off and a silent first hop.
    expect(judge(v4: pub, ifaces: [mobile]), 'Carrier-grade NAT (CGNAT)');
    // Wi-Fi wins over mobile data when the router is in its subnet.
    expect(
      judge(v4: pub, ifaces: [mobile, wifi], hop1: '192.168.1.1'),
      'Behind your router’s NAT',
    );
    expect(
      judge(v4: pub, ifaces: [iface('en0', '203.0.113.7', 24)]),
      'Public IPv4, no NAT',
    );
    expect(judge(v6: ip('2001:db8::1')), 'IPv6-only network');
    expect(judge(), 'No internet connection found');

    expect(interfaceKind('en0'), InterfaceKind.wifi);
    expect(interfaceKind('pdp_ip1'), InterfaceKind.mobile);
    expect(interfaceKind('ccmni0'), InterfaceKind.mobile);
    expect(interfaceKind('utun3'), InterfaceKind.vpn);
    expect(interfaceKind('bridge100'), InterfaceKind.hotspot);
    expect(interfaceKind('awdl0'), InterfaceKind.peer);
    expect(interfaceKind('en5'), InterfaceKind.ethernet);
    expect(interfaceKind('anpi0'), InterfaceKind.other);
  });

  testWidgets('path monitor runs rounds, shows per-hop loss, exports JSON', (
    tester,
  ) async {
    await openTool(tester, 'Path monitor');

    await tester.enterText(field, 'example.com');
    await tester.tap(find.text('Start'));
    await tester.pump(); // resolve + first round
    for (var i = 0; i < 5; i++) {
      await tester.pump(const Duration(seconds: 1));
    }

    expect(find.textContaining('Round 6 · 7 hops'), findsOneWidget);
    expect(find.text('192.168.1.1'), findsOneWidget);
    expect(find.text('no reply'), findsOneWidget); // hop 3
    expect(find.text('silent'), findsOneWidget); // never answers: not loss
    // ECMP hop 4: the other responder is shown as "+1".
    expect(find.textContaining('+1', findRichText: true), findsOneWidget);
    // The target loses nothing, so hop 5's loss is ICMP rate limiting.
    expect(find.textContaining('No loss to the target'), findsOneWidget);
    await scrollTo(tester, find.text('33% loss')); // rounds 3 and 6 lost
    expect(find.text('ICMP limit'), findsOneWidget);

    // Share → JSON file: the hop table plus the whole session.
    await shareAs(tester, 'JSON file');
    final file = shared.files.single;
    expect(file.mimeType, 'application/json');
    expect(file.name, startsWith('hoplens-monitor-example.com-'));
    final json = jsonDecode(shared.lastFileText) as Map<String, Object?>;
    expect(json['tool'], 'monitor');
    expect((json['session'] as Map)['format'], 'hoplens-monitor/1');
    expect((json['hops'] as List).length, 7);
    // Every probe of the session went out on one flow (Paris).
    expect(json['flow'], 41231);

    // Share → Text: an mtr-style table.
    await shareAs(tester, 'Text');
    final text = shared.texts.single;
    expect(text, startsWith('HopLens 0.64.0 · Path monitor · example.com'));
    expect(text, matches(RegExp(r'#  Host .* AS .* Loss  Snt  Last')));
    expect(text, contains('192.168.1.1'));
    expect(
      text,
      matches(RegExp(r'\nPath +one flow \(Paris\), ICMP id 41231\n')),
    );
    await scrollTo(tester, find.textContaining('(flow 41231)'));

    await tester.tap(find.text('Pause'));
    // The loop's wait for the next round ends.
    await tester.pump(const Duration(seconds: 2));
    await tester.pumpAndSettle();
    expect(find.text('Resume'), findsOneWidget);
  }, variant: both);

  testWidgets('path monitor pauses, resumes and starts a new session', (
    tester,
  ) async {
    Future<void> rounds(int n) async {
      for (var i = 0; i < n; i++) {
        await tester.pump(const Duration(seconds: 1));
      }
    }

    Future<void> pause() async {
      await tester.tap(find.text('Pause'));
      await tester.pump(const Duration(seconds: 2));
      await tester.pumpAndSettle();
    }

    await openTool(tester, 'Path monitor');
    await tester.enterText(field, 'example.com');
    await tester.tap(find.text('Start'));
    await tester.pump();
    await rounds(2);
    expect(find.textContaining('Round 3 · 7 hops'), findsOneWidget);

    // Pause keeps the session; it is in History already.
    await pause();
    expect(find.textContaining('Paused · Round 3'), findsOneWidget);
    expect(find.text('New session'), findsOneWidget);
    expect(HistoryStore.instance.entries.single.summary, contains('3 rounds'));

    // Resume continues the statistics, with a mark where it paused.
    await tester.pump(const Duration(seconds: 30));
    await tester.tap(find.text('Resume'));
    await tester.pump();
    await rounds(1);
    expect(find.textContaining('Round 5 · 7 hops'), findsOneWidget);
    expect(
      find.textContaining(RegExp(r'^Paused .*\(3\d s\)$')),
      findsOneWidget,
    );

    // Pausing again updates the same History entry.
    await pause();
    expect(HistoryStore.instance.entries.single.summary, contains('5 rounds'));

    // New session: counting starts over, the last one stays in History.
    await tester.tap(find.text('New session'));
    await tester.pump();
    await rounds(1);
    expect(find.textContaining('Round 2 · 7 hops'), findsOneWidget);
    expect(find.textContaining(RegExp(r'^Paused ')), findsNothing);
    await pause();
    expect(HistoryStore.instance.entries, hasLength(2));

    // Another host while paused: Start, not Resume.
    await tester.enterText(field, '1.1.1.1');
    await tester.pump();
    expect(find.text('Resume'), findsNothing);
    expect(find.text('Start'), findsOneWidget);
    expect(find.text('New session'), findsNothing);
  }, variant: both);

  testWidgets('path monitor: shared or per-hop scale, kept', (tester) async {
    await openTool(tester, 'Path monitor');
    await tester.tap(find.text('Start'));
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    expect(find.text('Shared scale'), findsOneWidget);
    await tapChoice(tester, 'Scale per hop');
    await tester.pump();
    await scrollTo(tester, find.textContaining('each hop on its own scale'));
    final prefs = await SharedPreferences.getInstance();
    expect(prefs.getString('monitorScale'), 'perHop');
    await tester.tap(find.text('Pause'));
    await tester.pump(const Duration(seconds: 2));
    await tester.pumpAndSettle();
  }, variant: both);

  testWidgets('bandwidth: an xfr server found on this network', (tester) async {
    final engine = FakeNetEngine();
    await openTool(tester, 'Bandwidth', engine: engine);
    await tester.tap(find.text('Servers nearby'));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 100));
    expect(
      find.text('Looking for xfr servers on this network…'),
      findsOneWidget,
    );
    await tester.pumpAndSettle();
    expect(engine.browsed, ['_xfr._tcp']);
    expect(find.text('2 xfr servers on this network'), findsOneWidget);
    expect(find.text('192.168.1.60:5202'), findsOneWidget);
    await tester.tap(find.text('lab-box (2)'));
    await tester.pumpAndSettle();
    expect(find.text('192.168.1.60:5202'), findsOneWidget); // in the field
    expect(find.text('Start test'), findsOneWidget);

    // None announced: what to do instead.
    engine.nearby = const [];
    await tester.tap(find.text('Servers nearby'));
    await tester.pumpAndSettle();
    expect(find.text('No xfr server announced itself'), findsOneWidget);
    expect(find.textContaining('--no-mdns'), findsOneWidget);
  }, variant: both);

  testWidgets('path monitor keeps the screen on, marks the background', (
    tester,
  ) async {
    final calls = watchKeepAwake(tester);
    await openTool(tester, 'Path monitor');
    await tester.tap(find.text('Start'));
    await tester.pump();
    for (var i = 0; i < 3; i++) {
      await tester.pump(const Duration(seconds: 1));
    }
    expect(calls, [true]);
    await background(tester, const Duration(minutes: 2));
    expect(
      find.textContaining(
        RegExp(r'In the background .* \(2 min\) · \d+ rounds'),
      ),
      findsOneWidget,
    );
    await tester.tap(find.text('Pause'));
    await tester.pump(const Duration(seconds: 2));
    await tester.pumpAndSettle();
    expect(calls, [true, false]);
  }, variant: both);

  testWidgets('bandwidth test shows live throughput and a summary', (
    tester,
  ) async {
    await openTool(tester, 'Bandwidth');
    await tester.enterText(field.first, '192.168.1.10');
    await tapChoice(tester, '5 s');
    await tester.tap(find.text('Start test'));
    await tester.pump();
    await tester.pump(const Duration(seconds: 2));

    expect(find.text('Now'), findsOneWidget);
    expect(find.text('Stop'), findsOneWidget);

    await tester.pump(const Duration(seconds: 4));
    await tester.pumpAndSettle();
    expect(find.text('Average'), findsOneWidget);
    expect(figure('856 Mbit/s'), findsOneWidget);
    await scrollTo(tester, find.text('Retransmits'));
    expect(find.text('Retransmits'), findsOneWidget);
    expect(find.text('Start test'), findsOneWidget);

    // Kept in the history, and shareable.
    final entry = HistoryStore.instance.entries.single;
    expect(entry.tool, 'bandwidth');
    expect(entry.summary, contains('TCP download'));
    await shareAs(tester, 'JSON file');
    final json = jsonDecode(shared.lastFileText) as Map<String, Object?>;
    expect(json['tool'], 'bandwidth');
    expect((json['result'] as Map)['mbps'], greaterThan(0));
    expect((json['intervals'] as List), isNotEmpty);
  }, variant: both);

  testWidgets('bandwidth explains an unreachable server', (tester) async {
    await openTool(tester, 'Bandwidth');
    await tester.enterText(field.first, FakeNetEngine.deadServer);
    await tester.tap(find.text('Start test'));
    await tester.pump(const Duration(seconds: 2));
    await tester.pumpAndSettle();

    expect(
      find.textContaining('Is an xfr server running there?'),
      findsOneWidget,
    );
    expect(find.text('Start test'), findsOneWidget);
  }, variant: both);

  testWidgets('bandwidth: a public iperf3 server from the list', (
    tester,
  ) async {
    // The asset loads with real I/O, outside the test's fake clock.
    await tester.runAsync(loadPublicServers);
    final engine = FakeNetEngine();
    await openTool(tester, 'Bandwidth', engine: engine);
    await tapChoice(tester, 'iperf3');
    await tester.pumpAndSettle();
    // iperf3 has no QUIC and no pre-shared key.
    expect(find.text('QUIC'), findsNothing);
    expect(find.text('Pre-shared key (optional)'), findsNothing);

    await tester.tap(find.text('Public servers'));
    await tester.pumpAndSettle();
    // Continents in alphabetical order; the list's licence and date below.
    expect(
      find.textContaining(RegExp(r'Africa \(', caseSensitive: false)),
      findsOneWidget,
    );
    await tester.enterText(find.byType(EditableText), 'alwyzon');
    await tester.pumpAndSettle();
    expect(
      find.textContaining(RegExp(r'Europe \(1\)', caseSensitive: false)),
      findsOneWidget,
    );
    await tester.tap(find.textContaining('Vienna · Alwyzon'));
    await tester.pumpAndSettle();

    expect(find.text('iperf3-vie-at.alwyzon.net:5201'), findsOneWidget);
    expect(
      find.textContaining('Vienna · Alwyzon · ports 5201'),
      findsOneWidget,
    );
    expect(find.textContaining('on mobile data'), findsOneWidget);

    await tester.tap(find.text('Start test'));
    await tester.pump(const Duration(seconds: 12));
    await tester.pumpAndSettle();
    final run = engine.lastBandwidth!;
    expect(run.kind, BwServer.iperf3);
    expect(run.server, 'iperf3-vie-at.alwyzon.net:5201');
    expect(run.extraPorts, [for (var p = 5202; p <= 5210; p++) p]);
  }, variant: both);

  testWidgets('bandwidth: the nearest public servers by ping', (tester) async {
    await tester.runAsync(loadPublicServers);
    final engine = FakeNetEngine();
    await openTool(tester, 'Bandwidth', engine: engine);
    await tapChoice(tester, 'iperf3');
    await tester.pumpAndSettle();
    await tester.tap(find.text('Public servers'));
    await tester.pumpAndSettle();
    expect(
      find.textContaining('One ping to each listed server'),
      findsOneWidget,
    );

    await tester.tap(find.text('Find the nearest'));
    await tester.pumpAndSettle();
    final list = await loadPublicServers();
    expect(
      find.textContaining(
        '${list.servers.length} of ${list.servers.length} '
        'servers answered',
      ),
      findsOneWidget,
    );
    // The five fastest, with their round-trip time; each also in its
    // continent's list.
    final nearest = find.ancestor(
      of: find.text('Measure again'),
      matching: find.byType(AdaptiveSection),
    );
    expect(
      find.descendant(of: nearest, matching: find.textContaining(' ms')),
      findsNWidgets(5),
    );
    final first = find
        .descendant(of: nearest, matching: find.textContaining(' · '))
        .first;
    final title = tester.widget<Text>(first).data!;
    await tester.tap(first);
    await tester.pumpAndSettle();
    // Back on the bandwidth screen with that server picked.
    expect(find.textContaining(title.split(' · ').first), findsOneWidget);
    expect(find.textContaining('on mobile data'), findsOneWidget);
  }, variant: both);

  testWidgets('bandwidth: an IPv4 iperf3 server over NAT64, no UDP', (
    tester,
  ) async {
    // The asset loads with real I/O, outside the test's fake clock.
    await tester.runAsync(loadPublicServers);
    final engine = FakeNetEngine()..noIpv4 = true;
    await openTool(tester, 'Bandwidth', engine: engine);
    await tapChoice(tester, 'iperf3');
    await tester.pumpAndSettle();
    await tester.tap(find.text('Public servers'));
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(EditableText), 'Schruns');
    await tester.pumpAndSettle();
    await tester.tap(find.textContaining('Schruns ·'));
    await tester.pumpAndSettle();
    // This server offers no UDP.
    expect(find.text('UDP'), findsNothing);

    await tester.tap(find.text('Start test'));
    await tester.pump(const Duration(seconds: 12));
    await tester.pumpAndSettle();
    final run = engine.lastBandwidth!;
    expect(run.server, '[${FakeNetEngine.nat64('194.208.89.3')}]:5200');
    expect(run.extraPorts, [5201, 5202]);
    expect(run.protocol, BwProtocol.tcp);
  }, variant: both);

  test('report text: aligned columns, numbers to the right', () {
    final r = Report(
      tool: 'ping',
      title: 'Ping',
      target: '2001:db8::1',
      appVersion: '1.2.3',
      time: DateTime.utc(2026, 12, 13, 10, 5, 7),
      facts: const [('Address', '2001:db8::1'), ('Loss', '0.0%')],
      table: const ReportTable(
        columns: [
          ReportColumn('#', numeric: true),
          ReportColumn('Host'),
          ReportColumn('Avg', numeric: true),
        ],
        rows: [
          ['1', 'router.lan', '1.23'],
          ['10', 'a', '123.4'],
        ],
      ),
      notes: const ['A note'],
    );
    expect(
      r.text(),
      'HopLens 1.2.3 · Ping · 2001:db8::1\n'
      '2026-12-13 10:05:07 UTC+00:00\n'
      '\n'
      'Address  2001:db8::1\n'
      'Loss     0.0%\n'
      '\n'
      ' #  Host          Avg\n'
      ' 1  router.lan   1.23\n'
      '10  a           123.4\n'
      '\n'
      'A note\n',
    );
    expect(r.fileName('png'), 'hoplens-ping-2001-db8-1-20261213-100507.png');
    final json = jsonDecode(r.jsonText()) as Map<String, Object?>;
    expect(json['time'], '2026-12-13T10:05:07+00:00');
    expect(json['version'], '1.2.3');
  });

  testWidgets('all paths: the graph is kept in History and in the image', (
    tester,
  ) async {
    await openTool(tester, 'Traceroute');
    tester.view.physicalSize = const Size(1170, 7000);
    await tester.pumpAndSettle();
    await tester.enterText(field, 'example.com');
    await tapChoice(tester, 'All paths');
    await tester.pumpAndSettle();
    await tester.tap(find.text('Start'));
    await tester.pumpAndSettle();

    // The saved result rebuilds the graph from its JSON.
    final entry = HistoryStore.instance.entries.single;
    final report = HistoryStore.instance.read(entry.id)!;
    expect(report.chart, isA<PathGraphView>());
    expect(report.chartOwnHeight, isTrue);
    final graph = (report.chart! as PathGraphView).graph;
    expect(graph.levels.length, 7);
    expect(graph.levels[3].length, 2); // hop 4's two routers

    // The image draws it above the router table, as tall as it needs.
    await tester.pumpWidget(
      MaterialApp(
        home: SingleChildScrollView(child: ReportView(report: report)),
      ),
    );
    expect(find.byType(PathGraphView), findsOneWidget);
    expect(tester.getSize(find.byType(PathGraphView)).height, greaterThan(120));
    final png = await tester.runAsync(
      () => renderReportPng(tester.element(find.byType(ReportView)), report),
    );
    expect(png!.sublist(1, 4), [0x50, 0x4E, 0x47]); // "PNG"
  });

  test('a single-path trace or one without a split has no stored graph', () {
    expect(storedPathGraph({'mode': 'single_path', 'hops': []}), isNull);
    expect(
      storedPathGraph({
        'mode': 'all_paths',
        'hops': [
          {
            'ttl': 1,
            'sent': 6,
            'lost': 0,
            'routers': [
              {
                'address': '10.0.0.1',
                'flows': [1, 2],
              },
            ],
          },
        ],
      }),
      isNull,
    );
  });

  testWidgets('report image renders as a PNG', (tester) async {
    await tester.pumpWidget(
      const Directionality(textDirection: TextDirection.ltr, child: SizedBox()),
    );
    final context = tester.element(find.byType(SizedBox));
    final png = await tester.runAsync(
      () => renderReportPng(
        context,
        Report(
          tool: 'trace',
          title: 'Traceroute',
          target: '1.1.1.1',
          appVersion: '1.2.3',
          table: const ReportTable(
            columns: [ReportColumn('#', numeric: true), ReportColumn('Host')],
            rows: [
              ['1', '192.168.1.1'],
            ],
          ),
        ),
      ),
    );
    // PNG signature, and a real image (2 × 600 px wide).
    expect(png!.sublist(0, 8), [
      0x89,
      0x50,
      0x4E,
      0x47,
      0x0D,
      0x0A,
      0x1A,
      0x0A,
    ]);
    final width = ByteData.sublistView(png, 16, 20).getUint32(0);
    expect(width, 1200);
  });

  testWidgets('a comparison renders as a PNG, its sections set apart', (
    tester,
  ) async {
    Report trace(String hop3, double avg, int day) => Report(
      tool: 'traceroute',
      title: 'Traceroute',
      target: '1.1.1.1',
      appVersion: '1.2.3',
      time: DateTime(2026, 12, day, 9),
      json: {
        'mode': 'single_path',
        'hops': [
          for (final (i, a) in ['192.168.1.1', hop3, '1.1.1.1'].indexed)
            {
              'ttl': i + 1,
              'loss_pct': 0.0,
              'avg_ms': i == 2 ? avg : 3.0,
              'responders': [
                {'address': a},
              ],
            },
        ],
      },
    );
    final a = trace('10.0.0.1', 12, 7);
    final b = trace('10.0.0.9', 30, 8);
    final r = comparisonReport(a, b, compareRuns(a, b)!, appVersion: '1.2.3');
    await tester.pumpWidget(
      MaterialApp(
        home: SingleChildScrollView(child: ReportView(report: r)),
      ),
    );
    // Section names stand alone, in the label style.
    for (final title in ['Target', 'Route']) {
      final t = tester.widget<Text>(find.text(title));
      expect(
        t.style?.color,
        Theme.of(tester.element(find.text(title))).colorScheme.primary,
      );
    }
    expect(find.text('changed'), findsOneWidget);
    final png = await tester.runAsync(
      () => renderReportPng(tester.element(find.byType(ReportView)), r),
    );
    expect(png!.sublist(1, 4), [0x50, 0x4E, 0x47]); // "PNG"
  });

  test('errors are explained in plain words', () {
    expect(
      explainError('1.1.1.1:53: no answer (timeout)').message,
      'The DNS server did not answer.',
    );
    expect(
      explainError('whois.iana.org:43: Connection refused (os error 111)')
          .message,
      'The WHOIS server did not answer.',
    );
    expect(
      explainError('cannot send ICMP probes: Permission denied (os error 13)')
          .message,
      'This phone does not let apps send ping packets.',
    );
    expect(
      explainError('cannot connect to 192.0.2.1: Connection refused').message,
      'The host refused the connection.',
    );
    // Already worded for people, or unknown: unchanged and without a step.
    const route =
        'This network has no IPv4 route. Try a host name or an IPv6 address.';
    expect(explainError(route), (message: route, next: null));
    expect(explainError('something odd'), (
      message: 'something odd',
      next: null,
    ));
  });

  test('history files: saved, listed from the index, limited', () {
    final dir = Directory.systemTemp.createTempSync('hoplens-history');
    addTearDown(() => dir.deleteSync(recursive: true));
    final store = HistoryStore.instance..open(dir);
    addTearDown(store.reset);
    for (var i = 0; i < HistoryStore.limit + 2; i++) {
      store.save(
        Report(
          tool: 'ping',
          title: 'Ping',
          target: 'host$i.example',
          appVersion: '1.0.0',
          time: DateTime(2026, 12, 13, 10).add(Duration(minutes: i)),
          facts: const [('Loss', '0.0%')],
          json: {
            'probes': [
              {'rtt_ms': 1.5},
            ],
          },
        ),
      );
    }
    // The two oldest went, files included.
    expect(store.entries.length, HistoryStore.limit);
    expect(store.entries.first.target, 'host${HistoryStore.limit + 1}.example');
    expect(store.entries.last.target, 'host2.example');
    final files = dir.listSync().whereType<File>().length;
    expect(files, HistoryStore.limit + 1); // plus index.json

    // Opening the folder again reads the index.
    store.open(dir);
    final newest = store.entries.first;
    final report = store.read(newest.id)!;
    expect(report.facts, [('Loss', '0.0%')]);
    expect(report.chart, isNotNull); // ping's bars, rebuilt from the JSON
    store.delete(newest.id);
    store.open(dir);
    expect(store.entries.length, HistoryStore.limit - 1);

    // The network is added after the save, kept in the file and the index,
    // and kept when the same session is saved again.
    final id = store.entries.first.id;
    store.attachNetwork(id, const RunNetwork(kind: 'Wi-Fi', asn: 9198));
    store.open(dir);
    expect(store.entries.first.network?.short, 'Wi-Fi · AS9198');
    File('${dir.path}/index.json').deleteSync(); // rebuilt from the files
    store.open(dir);
    expect(store.entries.firstWhere((e) => e.id == id).network?.kind, 'Wi-Fi');
  });

  group('left with Back', () {
    /// The Overview tab's badge: how many measurements run off screen.
    Finder badge(String n) =>
        find.descendant(of: find.byType(Badge), matching: find.text(n));

    Future<void> overview(WidgetTester tester) async {
      await tester.tap(find.text('Overview'));
      await tester.pumpAndSettle();
    }

    /// "Round 7 · …" in the Overview strip → 7.
    int round(WidgetTester tester) {
      final text = tester
          .widget<Text>(find.textContaining(RegExp(r'^(Done · )?Round \d+')))
          .data!;
      return int.parse(RegExp(r'Round (\d+)').firstMatch(text)!.group(1)!);
    }

    testWidgets('a path monitor keeps measuring, listed on Overview', (
      tester,
    ) async {
      await openTool(tester, 'Path monitor');
      await tester.enterText(field, 'example.com');
      await tester.tap(find.text('Start'));
      await tester.pump();
      await tester.pump(const Duration(seconds: 2));

      await goBack(tester);
      await overview(tester);
      expect(find.text('Path monitor · example.com'), findsOneWidget);
      expect(
        find.textContaining(RegExp(r'^Round \d+ · target \d+ ms, 0% loss$')),
        findsOneWidget,
      );
      expect(badge('1'), findsWidgets);
      expect(HistoryStore.instance.entries, isEmpty); // not ended

      // Rounds go on off screen.
      final before = round(tester);
      await tester.pump(const Duration(seconds: 3));
      expect(round(tester), greaterThanOrEqualTo(before + 2));

      // A tap returns to the same session, still running.
      final now = round(tester);
      await tester.tap(find.text('Path monitor · example.com'));
      await tester.pumpAndSettle();
      expect(find.text('Pause'), findsOneWidget);
      expect(
        find.textContaining(RegExp('Round ${now + 0}|Round ${now + 1}')),
        findsOneWidget,
      );
      expect(LiveMeasurements.instance.away, isEmpty);

      // Left again, then stopped from the strip: paused and saved.
      await goBack(tester);
      expect(find.text('Path monitor · example.com'), findsOneWidget);
      await tester.tap(find.text('Stop'));
      await tester.pump(const Duration(seconds: 2));
      await tester.pumpAndSettle();
      expect(find.textContaining(RegExp(r'^Done · Round \d+')), findsOneWidget);
      expect(badge('1'), findsNothing);
      expect(HistoryStore.instance.entries.single.tool, 'monitor');

      // Cleared once looked at.
      await tapAction(tester, 'Clear Path monitor · example.com');
      await tester.pumpAndSettle();
      expect(find.text('Path monitor · example.com'), findsNothing);
      expect(LiveMeasurements.instance.away, isEmpty);
    }, variant: both);

    testWidgets('a bandwidth test finishes off screen', (tester) async {
      await openTool(tester, 'Bandwidth');
      await tester.enterText(field.first, '192.168.1.10');
      await tapChoice(tester, '5 s');
      await tester.tap(find.text('Start test'));
      await tester.pump();
      await tester.pump(const Duration(seconds: 2));

      await goBack(tester);
      await overview(tester);
      expect(find.text('xfr · 192.168.1.10'), findsOneWidget);
      expect(find.textContaining(RegExp(r'^\d of 5 s · ')), findsOneWidget);

      await tester.pump(const Duration(seconds: 5));
      await tester.pumpAndSettle();
      // The line, and the notice that it ended.
      expect(find.textContaining('Done · ↓'), findsNWidgets(2));
      expect(HistoryStore.instance.entries.single.tool, 'bandwidth');

      // Its result is still there; leaving it now ends it.
      await tester.tap(find.text('xfr · 192.168.1.10').first); // the line
      await tester.pumpAndSettle();
      expect(find.text('Average'), findsOneWidget);
      await goBack(tester);
      expect(find.text('xfr · 192.168.1.10'), findsNothing);
      expect(LiveMeasurements.instance.away, isEmpty);
      await tester.pump(const Duration(seconds: 7)); // the notice's timer
    }, variant: both);

    testWidgets('a ping that is not running closes as before', (tester) async {
      await openTool(tester, 'Ping');
      await tester.enterText(field, 'example.com');
      await tester.tap(find.text('Start'));
      await tester.pump();
      await tester.pump(const Duration(seconds: 2));
      await tester.tap(find.text('Stop'));
      await tester.pumpAndSettle();

      await goBack(tester);
      expect(LiveMeasurements.instance.away, isEmpty);
      await overview(tester);
      expect(find.textContaining('Ping · '), findsNothing);
    }, variant: both);

    /// A 5-second xfr test, left with Back after its first second.
    Future<void> leaveBandwidth(WidgetTester tester) async {
      await openTool(tester, 'Bandwidth');
      await tester.enterText(field.first, '192.168.1.10');
      await tapChoice(tester, '5 s');
      await tester.tap(find.text('Start test'));
      await tester.pump();
      await tester.pump(const Duration(seconds: 1));
      await goBack(tester);
    }

    void lifecycle(WidgetTester tester, List<AppLifecycleState> states) {
      for (final s in states) {
        tester.binding.handleAppLifecycleStateChanged(s);
      }
    }

    testWidgets('its end shows a notice that opens it', (tester) async {
      final notices = FakeNotices(tester);
      await leaveBandwidth(tester);
      expect(notices.measuring, [true]);

      await tester.pump(const Duration(seconds: 5));
      await tester.pumpAndSettle(); // the notice slides in
      // In the app: a notice, not a notification.
      expect(find.textContaining('Done · ↓'), findsOneWidget);
      expect(notices.posted, isEmpty);
      expect(notices.measuring, [true, false]);

      // Open: Overview, then the test's own screen with its result.
      if (apple) {
        await tester.tap(find.textContaining('Done · ↓'));
      } else {
        await tester.tap(find.text('Open'));
      }
      await tester.pumpAndSettle();
      expect(find.text('Average'), findsOneWidget);
      await goBack(tester);
      expect(find.text('Host, IP address or AS number'), findsOneWidget);
      expect(find.text('xfr · 192.168.1.10'), findsNothing);
      await tester.pump(const Duration(seconds: 7)); // the notice's timer
    }, variant: both);

    testWidgets('in the background: a notification; a tap opens it', (
      tester,
    ) async {
      final notices = FakeNotices(tester);
      await leaveBandwidth(tester);
      lifecycle(tester, [
        AppLifecycleState.inactive,
        AppLifecycleState.hidden,
        AppLifecycleState.paused,
      ]);
      await tester.pump(const Duration(seconds: 5));

      final posted = notices.posted.single;
      expect(posted['title'], 'xfr · 192.168.1.10');
      expect(posted['body'], startsWith('↓ 856'));
      expect(notices.measuring, [true, false]);

      lifecycle(tester, [
        AppLifecycleState.hidden,
        AppLifecycleState.inactive,
        AppLifecycleState.resumed,
      ]);
      await tester.pump();
      expect(find.textContaining('Done · ↓'), findsNothing); // no notice too
      await notices.tap(posted['id']! as int);
      await tester.pumpAndSettle();
      expect(find.text('Average'), findsOneWidget);
    }, variant: both);

    testWidgets('the first Back from a measurement offers notifications', (
      tester,
    ) async {
      final notices = FakeNotices(tester, permission: 'undetermined');
      Future<void> leave() async {
        await goBack(tester);
        await tester.pump(const Duration(milliseconds: 500));
        await tester.pumpAndSettle();
      }

      await openTool(tester, 'Path monitor');
      await tester.enterText(field, 'example.com');
      await tester.tap(find.text('Start'));
      await tester.pump();
      await tester.pump(const Duration(seconds: 1));
      await leave();
      expect(find.text('Tell you when it ends?'), findsOneWidget);
      await tester.tap(find.text('Allow'));
      await tester.pumpAndSettle();
      expect(notices.called('request'), isTrue);

      // Asked once: not on the next Back.
      notices.calls.clear();
      await tester.tap(find.text('Overview'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Path monitor · example.com'));
      await tester.pumpAndSettle();
      await leave();
      expect(find.text('Tell you when it ends?'), findsNothing);
      expect(notices.called('request'), isFalse);

      await tester.tap(find.text('Stop'));
      await tester.pump(const Duration(seconds: 2));
      await tester.pumpAndSettle();
      // Stopped by the user: no notice.
      expect(find.textContaining(RegExp(r'Done · Round')), findsOneWidget);
    }, variant: both);

    testWidgets('the target screen keeps the tool that runs', (tester) async {
      await pumpApp(tester, FakeNetEngine());
      await tester.enterText(field, 'example.com');
      await tester.testTextInput.receiveAction(TextInputAction.go);
      await tester.pumpAndSettle(); // the trace, done
      await tapChoice(tester, 'Ping');
      await tester.pump();
      await tester.pump(const Duration(seconds: 3));

      await goBack(tester);
      // Only what was running is listed.
      expect(find.text('Ping · example.com'), findsOneWidget);
      expect(find.textContaining('Traceroute · '), findsNothing);
      expect(
        find.textContaining(RegExp(r'^\d+ probes · avg ')),
        findsOneWidget,
      );

      // Back to the same screen and tool, still pinging (its spinner turns,
      // so the page never settles).
      await tester.tap(find.text('Ping · example.com'));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 600));
      expect(find.text('Stop'), findsOneWidget);
      await tester.tap(find.text('Stop'));
      await tester.pumpAndSettle();
      await goBack(tester);
      expect(find.text('Ping · example.com'), findsNothing);
      expect(
        HistoryStore.instance.entries.map((e) => e.tool),
        contains('ping'),
      );
    }, variant: both);
  });
}

/// An error that prints as [text].
class _Text {
  const _Text(this.text);

  final String text;

  @override
  String toString() => text;
}
