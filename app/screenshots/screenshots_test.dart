// Renders the README screenshots into docs/screenshots/{android,ios}/.
//
// Not part of the regular test run (lives outside test/). Regenerate with:
//   cd app && flutter test screenshots --update-goldens
//
// Every screen is rendered twice: Android (Material 3, Roboto) and iOS (HIG,
// Cupertino widgets). Real fonts are loaded so the images look like the app
// instead of the blocky test font: Roboto and Material Icons from the Flutter
// SDK, CupertinoIcons from its package, and Inter (if installed, else Roboto)
// standing in for SF Pro, which cannot be redistributed. Network results come
// from FakeNetEngine, so the images are deterministic.

import 'dart:convert';
import 'dart:io';

import 'package:clock/clock.dart';

import 'package:cupertino_ui/cupertino_ui.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:hoplens/about/licenses_screen.dart';
import 'package:hoplens/bandwidth/bandwidth_screen.dart';
import 'package:hoplens/bandwidth/public_server_picker.dart';
import 'package:hoplens/bandwidth/public_servers.dart';
import 'package:hoplens/lookup/dns_settings.dart';
import 'package:hoplens/lookup/lookup_screen.dart';
import 'package:hoplens/history/compare.dart';
import 'package:hoplens/mtu/path_mtu_screen.dart';
import 'package:hoplens/history/compare_screen.dart';
import 'package:hoplens/history/history_store.dart';
import 'package:hoplens/net/run_network.dart';
import 'package:hoplens/bandwidth/saved_servers.dart';
import 'package:hoplens/wol/wake_devices.dart';
import 'package:hoplens/doctor/doctor_baseline.dart';
import 'package:hoplens/workspace/workspace_targets.dart';
import 'package:hoplens/home/saved_targets.dart';
import 'package:hoplens/main.dart';
import 'package:hoplens/monitor/path_monitor_screen.dart';
import 'package:hoplens/net/net_engine.dart' show BwServer, HopInfo;
import 'package:hoplens/netinfo/network_info_screen.dart';
import 'package:hoplens/share/report.dart';
import 'package:hoplens/share/report_image.dart';
import 'package:hoplens/ping/ping_screen.dart';
import 'package:hoplens/about/report_problem.dart' show readDevice;
import 'package:hoplens/doctor/doctor_screen.dart';
import 'package:hoplens/doctor/saved_runs.dart';
import 'package:hoplens/subnet/subnet_screen.dart';
import 'package:hoplens/tls/tls_screen.dart';
import 'package:hoplens/trace/geo.dart';
import 'package:hoplens/trace/traceroute_screen.dart';
import 'package:hoplens/wol/wake_screen.dart';
import 'package:hoplens/workspace/workspace_screen.dart';
import 'package:material_ui/material_ui.dart';

import '../test/fake_geo.dart';
import '../test/fake_net_engine.dart';

import 'package:shared_preferences/shared_preferences.dart';

const _logicalSize = Size(390, 844); // iPhone 15-class viewport
const _pixelRatio = 2.0;

Future<void> _loadFont(String family, List<String> paths) async {
  final loader = FontLoader(family);
  for (final p in paths) {
    final bytes = File(p).readAsBytesSync();
    loader.addFont(Future.value(ByteData.view(bytes.buffer)));
  }
  await loader.load();
}

String get _sdkFonts =>
    '${Platform.environment['FLUTTER_ROOT']}/bin/cache/artifacts/material_fonts';

Future<void> _loadFonts() async {
  final roboto = [
    for (final w in ['Regular', 'Medium', 'Bold']) '$_sdkFonts/Roboto-$w.ttf',
  ];
  await _loadFont('Roboto', roboto);
  await _loadFont('MaterialIcons', ['$_sdkFonts/MaterialIcons-Regular.otf']);

  const inter = '/usr/share/fonts/opentype/inter';
  final hasInter = File('$inter/Inter-Regular.otf').existsSync();
  List<String> sf(String face) => hasInter
      ? [
          for (final w in ['Regular', 'Medium', 'SemiBold', 'Bold'])
            '$inter/$face-$w.otf',
        ]
      : roboto;
  // Flags in the iperf3 server list (see _withEmoji).
  const emoji = '/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf';
  if (File(emoji).existsSync()) await _loadFont('NotoColorEmoji', [emoji]);
  await _loadFont('CupertinoSystemText', sf('Inter'));
  await _loadFont('CupertinoSystemDisplay', sf('InterDisplay'));

  // The package's location, from the resolved package config.
  final config = File('.dart_tool/package_config.json');
  final packages =
      (jsonDecode(config.readAsStringSync()) as Map)['packages'] as List;
  final icons = packages.cast<Map>().firstWhere(
    (p) => p['name'] == 'cupertino_icons',
  );
  final root = config.absolute.uri.resolve(icons['rootUri'] as String);
  await _loadFont('packages/cupertino_icons/CupertinoIcons', [
    '${root.toFilePath()}/assets/CupertinoIcons.ttf',
  ]);
}

/// Flag emoji. Phones fall back to their emoji font on their own; the test
/// engine has no font fallback, so the emoji font is named in the theme.
Widget _withEmoji(Widget child) => Builder(
  builder: (context) {
    const emoji = ['NotoColorEmoji'];
    final material = Theme.of(context);
    final cupertino = CupertinoTheme.of(context);
    return Theme(
      data: material.copyWith(
        textTheme: material.textTheme.apply(fontFamilyFallback: emoji),
      ),
      child: CupertinoTheme(
        data: cupertino.copyWith(
          textTheme: cupertino.textTheme.copyWith(
            textStyle: cupertino.textTheme.textStyle.copyWith(
              fontFamilyFallback: emoji,
            ),
          ),
        ),
        child: child,
      ),
    );
  },
);

Future<void> _shoot(
  WidgetTester tester,
  HopLensApp app,
  String path, {
  Future<void> Function(WidgetTester tester)? steps,
  Size size = _logicalSize,
}) async {
  tester.view.physicalSize = size * _pixelRatio;
  tester.view.devicePixelRatio = _pixelRatio;
  addTearDown(tester.view.reset);

  await tester.pumpWidget(app);
  await tester.pumpAndSettle();
  if (steps != null) await steps(tester);
  await expectLater(
    find.byType(HopLensApp),
    matchesGoldenFile('../../docs/screenshots/$path.png'),
  );
}

void main() {
  setUpAll(_loadFonts);
  // The map of a trace places the fake world's addresses (fake_geo.dart).
  // ignore: invalid_use_of_visible_for_testing_member
  setUpAll(() => Geo.debugOverride = fakeGeo(world()));
  // Explanations already seen, as after the first use.
  setUp(() {
    // Test helpers; this folder is not test/, so the analyzer asks.
    // ignore: invalid_use_of_visible_for_testing_member
    SharedPreferences.setMockInitialValues({
      'localNetworkExplained': true,
      'scanNoticeAccepted': true,
    });
    readDevice = () async => (system: 'Android 15', model: 'Pixel 9');
    // ignore: invalid_use_of_visible_for_testing_member
    SavedTargets.instance.reset();
    // ignore: invalid_use_of_visible_for_testing_member
    SavedServers.instance.reset();
    // ignore: invalid_use_of_visible_for_testing_member
    WakeDevices.instance.reset();
    // ignore: invalid_use_of_visible_for_testing_member
    DoctorBaseline.instance.reset();
    // ignore: invalid_use_of_visible_for_testing_member
    WorkspaceTargets.instance.reset();
    // ignore: invalid_use_of_visible_for_testing_member
    HistoryStore.instance.reset();
    // ignore: invalid_use_of_visible_for_testing_member
    DnsSettings.instance.reset();
  });

  final engine = FakeNetEngine(lossEvery: 23);

  // The bundled iperf3 server list, read from disk: no asset I/O in the test.
  Future<PublicServerList> servers() async =>
      parsePublicServers(File('assets/iperf3/servers.json').readAsStringSync());

  /// Overview → type a target → Go: the target screen traces it.
  Future<void> openTarget(WidgetTester tester) async {
    await tester.enterText(find.byType(EditableText), '1.1.1.1');
    await tester.testTextInput.receiveAction(TextInputAction.go);
    await tester.pumpAndSettle();
  }

  final shots = <String, (Widget? home, Future<void> Function(WidgetTester)?)>{
    'overview': (null, null),
    // Favourites under the search field, one of them named (recent
    // targets are at the end).
    'overview-saved': (
      null,
      (tester) async {
        await _savedTargets(tester);
      },
    ),
    // Edit favourites: rename, drag to reorder, remove.
    'favourites': (
      null,
      (tester) async {
        await _savedTargets(tester);
        await tester.tap(find.text('Edit'));
        await tester.pumpAndSettle();
      },
    ),
    'target-trace': (null, openTarget),
    'trace-all-paths': (
      null,
      (tester) async {
        await openTarget(tester);
        await tester.tap(find.text('All paths'));
        await tester.pumpAndSettle();
      },
    ),
    'lan-scan': (
      null,
      (tester) async {
        await tester.tap(find.text('Devices on this network'));
        await tester.pumpAndSettle();
        await tester.tap(find.text('Scan'));
        await tester.pumpAndSettle();
      },
    ),
    'port-scan': (
      null,
      (tester) async {
        await tester.enterText(find.byType(EditableText), '192.168.1.1');
        await tester.testTextInput.receiveAction(TextInputAction.go);
        await tester.pumpAndSettle();
        await tester.tap(find.text('Ports'));
        await tester.pumpAndSettle();
        await tester.tap(find.text('Scan'));
        await tester.pumpAndSettle();
      },
    ),
    'target-mtu': (
      null,
      (tester) async {
        await openTarget(tester);
        await tester.tap(find.text('MTU'));
        await tester.pumpAndSettle();
      },
    ),
    // A PMTU black hole, located hop by hop.
    'mtu-black-hole': (
      PathMtuScreen(
        engine: FakeNetEngine()..mtuBlackHole = true,
        autoStart: true,
      ),
      (tester) async {
        await tester.drag(find.byType(Scrollable).first, const Offset(0, -260));
        await tester.pumpAndSettle();
      },
    ),
    'hop-actions': (
      null,
      (tester) async {
        await openTarget(tester);
        await tester.tap(find.text('198.51.100.17'));
        await tester.pumpAndSettle();
      },
    ),
    // iOS: touch and hold a hop for its AS in a context menu (Android opens
    // the hop actions above instead).
    'hop-preview': (
      null,
      (tester) async {
        await openTarget(tester);
        final hold = await tester.startGesture(
          tester.getCenter(find.text('198.51.100.17')),
        );
        await tester.pump(const Duration(seconds: 1));
        await tester.pumpAndSettle();
        await hold.up();
        await tester.pumpAndSettle();
      },
    ),
    'ping': (
      PingScreen(
        engine: engine,
        initialHost: '1.1.1.1',
        initialResults: [
          for (var seq = 1; seq <= 48; seq++)
            FakeNetEngine.sample('1.1.1.1', seq, lossEvery: 23),
        ],
      ),
      null,
    ),
    'monitor': (
      PathMonitorScreen(
        engine: engine,
        initialSnapshot: FakeNetEngine.monitorSnapshot('1.1.1.1', 48),
        initialTime: DateTime(2026, 12, 13, 15, 10, 5),
      ),
      null,
    ),
    'bandwidth': (
      BandwidthScreen(
        engine: engine,
        initialServer: 'nas.lan',
        initialSamples: FakeNetEngine.bandwidthSamples(10),
        initialResult: FakeNetEngine.bandwidthSummary(10),
      ),
      null,
    ),
    'bandwidth-iperf3': (
      _withEmoji(
        BandwidthScreen(
          engine: engine,
          initialKind: BwServer.iperf3,
          loadServers: servers,
        ),
      ),
      (tester) async {
        await tester.tap(find.text('Public servers'));
        await tester.pumpAndSettle();
        await tester.enterText(find.byType(EditableText), 'Frankfurt');
        await tester.pumpAndSettle();
        await tester.tap(find.textContaining('Frankfurt · Clouvider'));
        await tester.pumpAndSettle();
      },
    ),
    'public-servers': (
      _withEmoji(PublicServerPicker(engine: engine, load: servers)),
      (tester) async {
        await tester.tap(find.text('Find the nearest'));
        await tester.pumpAndSettle();
      },
    ),
    'share-sheet': (
      null,
      (tester) async {
        await openTarget(tester);
        await tester.tap(find.byKey(const ValueKey('action:Share')));
        await tester.pumpAndSettle();
      },
    ),
    // The image Share makes, here from a simulated monitor session.
    'report-image': (_ReportShot(engine), null),
    'compare': (_compareShot(), null),
    'compare-image': (_compareImageShot(engine.appVersion), null),
    'history': (
      null,
      (tester) async {
        _sampleHistory(engine);
        await tester.tap(find.text('History'));
        await tester.pumpAndSettle();
      },
    ),
    'history-detail': (
      null,
      (tester) async {
        _sampleHistory(engine);
        await tester.tap(find.text('History'));
        await tester.pumpAndSettle();
        await tester.tap(find.text('Path monitor · 1.1.1.1'));
        await tester.pumpAndSettle();
      },
    ),
    // An all-paths trace kept in History: its page (and image) has the
    // Paths graph, rebuilt from the stored JSON.
    'history-paths': (
      null,
      // A fixed clock: the saved result shows its time.
      (tester) =>
          withClock(Clock.fixed(DateTime(2026, 12, 13, 15, 10, 5)), () async {
            await openTarget(tester);
            await tester.tap(find.text('All paths'));
            await tester.pumpAndSettle();
            Navigator.of(tester.element(find.text('All paths'))).pop();
            await tester.pumpAndSettle();
            await tester.tap(find.text('History'));
            await tester.pumpAndSettle();
            await tester.tap(find.textContaining('Traceroute · 1.1.1.1').first);
            await tester.pumpAndSettle();
          }),
    ),
    'netinfo': (NetworkInfoScreen(engine: engine), null),
    'lookup-dns': (
      LookupScreen(
        engine: engine,
        initialQuery: 'cloudflare.com',
        initialType: 'NS',
        autoRun: true,
      ),
      null,
    ),
    'lookup-asn': (
      LookupScreen(
        engine: engine,
        initialQuery: '1.1.1.1',
        initialMode: LookupMode.asn,
        autoRun: true,
      ),
      null,
    ),
    'tls-check': (
      TlsCheckScreen(
        engine: engine,
        initialTarget: 'example.com',
        autoStart: true,
      ),
      null,
    ),
    // The map below a trace: each hop in its address's country.
    'trace-map': (
      TracerouteScreen(
        engine: engine,
        initialHost: 'example.com',
        autoStart: true,
      ),
      (tester) async {
        await tester.pumpAndSettle();
        await tester.scrollUntilVisible(
          find.textContaining('IP Geolocation by DB-IP'),
          200,
          scrollable: find.byType(Scrollable).hitTestable().first,
        );
        await tester.pumpAndSettle();
      },
    ),
    // An antivirus that scans HTTPS: its own certificate for every site.
    'tls-intercepted': (
      TlsCheckScreen(
        engine: engine,
        initialTarget: 'intercepted.test',
        autoStart: true,
      ),
      null,
    ),
    // Every layer fine, with a host checked at the end.
    'doctor': (
      DoctorScreen(
        engine: engine,
        initialTarget: 'example.com',
        autoStart: true,
      ),
      null,
    ),
    // A captive portal on another router, compared with the run saved
    // when it worked.
    'doctor-changed': (
      DoctorScreen(
        engine: FakeNetEngine()
          ..doctorGateway = '10.0.0.1'
          ..doctorScenario = 'portal',
        autoStart: true,
      ),
      (tester) async {
        await DoctorBaseline.instance.save(
          jsonEncode({
            'format': 'hoplens-doctor/1',
            'time': '2026-12-17 09:12 +0500',
            'steps': [
              for (final (layer, status, summary) in const [
                ('gateway', 'ok', '192.168.1.1: 3/3 replies, 4.1 ms'),
                ('web', 'ok', 'no captive portal (HTTP 204 in 95 ms)'),
              ])
                {'layer': layer, 'status': status, 'summary': summary},
            ],
            'facts': {'gateway': '192.168.1.1'},
          }),
          DateTime(2026, 12, 17, 9, 12),
          network: 'Wi-Fi · KAR-TEL-AS',
          kind: 'Wi-Fi',
          gateway: '192.168.1.1',
        );
        await tester.pumpAndSettle();
        await tester.scrollUntilVisible(
          find.text('Then: 192.168.1.1\nNow: 10.0.0.1'),
          200,
          scrollable: find.byType(Scrollable).hitTestable().first,
        );
        await tester.pumpAndSettle();
      },
    ),
    // The doctor's saved runs: one per network, and a computer's opened
    // from a file.
    'doctor-runs': (
      SavedRunsPage(engine: engine),
      (tester) async {
        String run(String gateway, String status, String layer) => jsonEncode({
          'format': 'hoplens-doctor/1',
          'time': '2026-12-17 09:12 +0500',
          'steps': <Object>[],
          'facts': {'gateway': gateway},
          'verdict': {'layer': layer, 'status': status, 'text': ''},
        });
        final store = DoctorBaseline.instance;
        await store.save(
          run('192.168.1.1', 'fail', 'dns'),
          DateTime(2026, 12, 16, 19, 58),
          network: 'ruslans-mac',
          gateway: '192.168.1.1',
          file: true,
        );
        await store.save(
          run('10.120.0.1', 'warn', 'mtu'),
          DateTime(2026, 12, 15, 18, 40),
          network: 'Mobile data · KAR-TEL-AS',
          kind: 'Mobile data',
        );
        await store.save(
          run('192.168.0.1', 'ok', ''),
          DateTime(2026, 12, 18, 21, 5),
          network: 'Wi-Fi · KAZAKHTELECOM-AS',
          kind: 'Wi-Fi',
          gateway: '192.168.0.1',
        );
        await store.save(
          run('192.168.1.1', 'ok', ''),
          DateTime(2026, 12, 19, 10, 15),
          network: 'Wi-Fi · KAR-TEL-AS',
          kind: 'Wi-Fi',
          gateway: '192.168.1.1',
        );
        await tester.pumpAndSettle();
      },
    ),
    // Hosts pinned side by side, a minute of pings each.
    'workspace': (WorkspaceScreen(engine: engine), _workspace),
    // This phone's own network, worked out.
    'subnet-calculator': (SubnetScreen(engine: engine), null),
    // A saved computer woken and answering ping. Android only: iOS lets
    // apps broadcast only with Apple's multicast entitlement.
    'wake-on-lan': (
      WakeOnLanScreen(engine: engine),
      (tester) async {
        await WakeDevices.instance.save(
          const WakeDevice(
            name: 'Office PC',
            mac: '00:1a:2b:3c:4d:5e',
            host: '192.168.1.20',
          ),
        );
        await WakeDevices.instance.save(
          const WakeDevice(name: 'NAS', mac: 'b8:27:eb:12:34:56'),
        );
        await tester.pumpAndSettle();
        engine.asleepFor['192.168.1.20'] = 5;
        final fields = find.byType(EditableText);
        await tester.enterText(fields.at(0), '00:1a:2b:3c:4d:5e');
        await tester.enterText(fields.at(1), '192.168.1.20');
        await tester.pump();
        await tester.tap(find.text('Wake'));
        for (var i = 0; i < 8; i++) {
          await tester.pump(const Duration(seconds: 2));
        }
        await tester.pumpAndSettle();
      },
    ),
    // Rust crates from the bundled asset; Flutter's own list is long and
    // below the fold, so it is left empty here.
    'licenses': (LicensesScreen(flutter: () => const Stream.empty()), null),
    'license-detail': (
      LicenseDetailScreen(
        package: parseRustLicenses(
          File('assets/licenses/rust.json').readAsStringSync(),
        ).firstWhere((p) => p.name == 'rustls'),
      ),
      null,
    ),
  };

  // Screens only one platform has.
  const iosOnly = {'hop-preview'};
  const androidOnly = {'wake-on-lan'};

  for (final platform in [TargetPlatform.android, TargetPlatform.iOS]) {
    final dir = platform == TargetPlatform.iOS ? 'ios' : 'android';
    for (final mode in [ThemeMode.light, ThemeMode.dark]) {
      for (final MapEntry(key: name, value: (home, steps)) in shots.entries) {
        if (dir == 'android' && iosOnly.contains(name)) continue;
        if (dir == 'ios' && androidOnly.contains(name)) continue;
        testWidgets('$dir $name (${mode.name})', (tester) async {
          // Cupertino widgets read the platform from the theme, but text
          // selection and scroll physics read the global default.
          debugDefaultTargetPlatformOverride = platform;
          // flutter_test draws elevation as a black outline; real shadows here.
          debugDisableShadows = false;
          addTearDown(() {
            debugDefaultTargetPlatformOverride = null;
            debugDisableShadows = true;
          });
          await _shoot(
            tester,
            HopLensApp(
              engine: engine,
              themeMode: mode,
              platform: platform,
              home: home,
            ),
            '$dir/$name-${mode.name}',
            steps: steps,
          );
        });
      }
    }
  }

  // Store screenshots for tablets (docs/store/listing.md): a 13" iPad on
  // its side (2752 × 2064, as App Store Connect asks for iPad apps) and a
  // 10" Android tablet (2560 × 1600), with the sidebar or the rail and lists
  // beside what was opened from them. Light only.
  final tablet = <String, Future<void> Function(WidgetTester)>{
    'overview': (_) async {},
    // A router chosen in the graph: who runs it, beside the paths.
    'trace-all-paths': (tester) async {
      await openTarget(tester);
      await tester.tap(find.text('All paths'));
      await tester.pumpAndSettle();
      await tester.tap(
        find.bySemanticsLabel(RegExp(r'198\.51\.100\.17')).first,
      );
      await tester.pumpAndSettle();
    },
    'tools-traceroute': (tester) async {
      await tester.tap(find.text('Tools'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Traceroute'));
      await tester.pumpAndSettle();
      await tester.enterText(find.byType(EditableText).last, '1.1.1.1');
      await tester.tap(find.text('Start').last);
      await tester.pumpAndSettle();
    },
    'workspace': (tester) async {
      await tester.tap(find.text('Tools'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Workspace'));
      await tester.pumpAndSettle();
      await _workspace(tester);
    },
    'history-detail': (tester) async {
      _sampleHistory(engine);
      await tester.tap(find.text('History'));
      await tester.pumpAndSettle();
      await tester.tap(find.text('Path monitor · 1.1.1.1'));
      await tester.pumpAndSettle();
    },
  };
  for (final (platform, dir, size) in [
    (TargetPlatform.iOS, 'ipad-13', const Size(1376, 1032)),
    (TargetPlatform.android, 'android-tablet-10', const Size(1280, 800)),
  ]) {
    for (final MapEntry(key: name, value: steps) in tablet.entries) {
      testWidgets('store $dir $name', (tester) async {
        debugDefaultTargetPlatformOverride = platform;
        debugDisableShadows = false;
        addTearDown(() {
          debugDefaultTargetPlatformOverride = null;
          debugDisableShadows = true;
        });
        await _shoot(
          tester,
          HopLensApp(
            engine: engine,
            themeMode: ThemeMode.light,
            platform: platform,
          ),
          'store/$dir/$name',
          steps: steps,
          size: size,
        );
      });
    }
  }
}

/// Four hosts pinned to the workspace, a minute of pings each.
Future<void> _workspace(WidgetTester tester) async {
  for (final t in ['192.168.1.1', '1.1.1.1', '8.8.8.8', 'example.com']) {
    await WorkspaceTargets.instance.add(t);
  }
  await SavedTargets.instance.toggleFavourite('192.168.1.1');
  await SavedTargets.instance.rename('192.168.1.1', 'Club router');
  for (var i = 0; i < 60; i++) {
    await tester.pump(const Duration(seconds: 1));
  }
}

/// A path monitor report as Share renders it: light, whatever the theme.
/// A report as its shared image, scaled to the screen (600 points wide).
class _ImageShot extends StatelessWidget {
  const _ImageShot(this.report);

  final Report report;

  @override
  Widget build(BuildContext context) {
    final theme = ThemeData(
      colorSchemeSeed: Colors.teal,
      platform: Theme.of(context).platform,
    );
    return Theme(
      data: theme,
      child: ColoredBox(
        color: theme.colorScheme.surface,
        child: SafeArea(
          child: SingleChildScrollView(
            child: FittedBox(
              child: SizedBox(width: 600, child: ReportView(report: report)),
            ),
          ),
        ),
      ),
    );
  }
}

class _ReportShot extends StatefulWidget {
  const _ReportShot(this.engine);

  final FakeNetEngine engine;

  @override
  State<_ReportShot> createState() => _ReportShotState();
}

class _ReportShotState extends State<_ReportShot> {
  final snap = FakeNetEngine.monitorSnapshot('1.1.1.1', 48);
  final info = <String, HopInfo>{};

  @override
  void initState() {
    super.initState();
    for (final h in snap.hops) {
      final ip = h.address;
      if (ip == null) continue;
      widget.engine.hopInfo(ip).then((i) => setState(() => info[ip] = i));
    }
  }

  @override
  Widget build(BuildContext context) {
    final theme = ThemeData(
      colorSchemeSeed: Colors.teal,
      platform: Theme.of(context).platform,
    );
    return Theme(
      data: theme,
      child: ColoredBox(
        color: theme.colorScheme.surface,
        child: SafeArea(
          // The image is 600 points wide: scaled to the screen here.
          child: SingleChildScrollView(
            child: FittedBox(
              child: SizedBox(
                width: 600,
                child: ReportView(
                  report: monitorReport(
                    host: '1.1.1.1',
                    address: '1.1.1.1',
                    snap: snap,
                    info: info,
                    intervalSec: 1,
                    appVersion: widget.engine.appVersion,
                    time: DateTime(2026, 12, 13, 15, 10, 5),
                    network: const RunNetwork(
                      kind: 'Wi-Fi',
                      asn: 64511,
                      asName: 'EXAMPLE-ISP',
                    ),
                  ),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// A week of saved runs, as the History tab shows them (simulated data).
void _sampleHistory(FakeNetEngine engine) {
  final store = HistoryStore.instance;
  Report entry(
    String tool,
    String title,
    String target,
    DateTime time,
    String summary,
  ) => Report(
    tool: tool,
    title: title,
    target: target,
    appVersion: engine.appVersion,
    time: time,
    summary: summary,
  );
  // Documentation AS numbers (RFC 5398) for a home and a mobile network.
  const home = RunNetwork(kind: 'Wi-Fi', asn: 64511, asName: 'EXAMPLE-ISP');
  const mobile = RunNetwork(
    kind: 'Mobile data',
    asn: 64512,
    asName: 'EXAMPLE-MOBILE',
  );
  store
    ..save(
      entry(
        'lan',
        'LAN scan',
        '192.168.1.0/24',
        DateTime(2026, 12, 7, 19, 12),
        '12 devices on 192.168.1.0/24',
      ),
      network: home,
    )
    ..save(
      entry(
        'ports',
        'Port scan',
        '192.168.1.1',
        DateTime(2026, 12, 7, 19, 20),
        '4 open · 96 closed',
      ),
      network: home,
    )
    ..save(
      entry(
        'traceroute',
        'Traceroute',
        'example.com',
        DateTime(2026, 12, 8, 9, 41),
        '93.184.215.14 reached in 7 hops · No loss to the target, 23 ms.',
      ),
      network: mobile,
    )
    ..save(
      entry(
        'ping',
        'Ping',
        'example.com',
        DateTime(2026, 12, 8, 9, 44),
        '0.0% loss · avg 14.8 ms · 60 probes',
      ),
      network: mobile,
    )
    ..save(
      entry(
        'bandwidth',
        'Bandwidth',
        'fra.speedtest.clouvider.net:5200',
        DateTime(2026, 12, 8, 20, 58),
        '↓ 856 Mbit/s · TCP download',
      ),
      network: home,
    )
    ..save(
      monitorReport(
        host: '1.1.1.1',
        address: '1.1.1.1',
        snap: FakeNetEngine.monitorSnapshot('1.1.1.1', 48),
        info: const {},
        intervalSec: 1,
        appVersion: engine.appVersion,
        time: DateTime(2026, 12, 8, 21, 4),
      ),
      network: home,
    );
}

/// Two traceroutes of one target a day apart: the path changed at hop 3 and
/// the target got slower.
/// Favourites (one named, as the user would) and recent targets.
Future<void> _savedTargets(WidgetTester tester) async {
  // ignore: invalid_use_of_visible_for_testing_member
  SharedPreferences.setMockInitialValues({
    'localNetworkExplained': true,
    'favouriteTargets': ['nas.lan', '192.168.1.1', '1.1.1.1', 'AS13335'],
    'favouriteNames': '{"nas.lan":"Office NAS","192.168.1.1":"Club router"}',
    'recentTargets': ['example.com', '9.9.9.9'],
  });
  // ignore: invalid_use_of_visible_for_testing_member
  SavedTargets.instance.reset();
  await tester.runAsync(SavedTargets.instance.load);
  await tester.pumpAndSettle();
}

CompareScreen _compareShot() {
  final (earlier, later) = _compareRuns();
  return CompareScreen(earlier: earlier, later: later);
}

/// The comparison as the image Share makes.
Widget _compareImageShot(String appVersion) {
  final (earlier, later) = _compareRuns();
  return _ImageShot(
    comparisonReport(
      earlier,
      later,
      compareRuns(earlier, later)!,
      appVersion: appVersion,
      time: DateTime(2026, 12, 8, 21, 15),
    ),
  );
}

/// Two traceroutes to example.com a day apart: the path changed at hop 3.
(Report, Report) _compareRuns() {
  Report trace(
    DateTime time,
    RunNetwork network,
    List<String?> hops,
    double avg,
  ) => Report(
    tool: 'traceroute',
    title: 'Traceroute',
    target: 'example.com',
    appVersion: '1.0.0',
    time: time,
    network: network,
    json: {
      'hops': [
        for (var i = 0; i < hops.length; i++)
          {
            'ttl': i + 1,
            'loss_pct': hops[i] == null ? 100.0 : (i == 4 ? 2.5 : 0.0),
            'avg_ms': i == hops.length - 1 ? avg : 1.3 + i * 3,
            'responders': [
              if (hops[i] != null) {'address': hops[i]},
            ],
          },
      ],
    },
  );
  const home = RunNetwork(kind: 'Wi-Fi', asn: 64511, asName: 'EXAMPLE-ISP');
  return (
    trace(DateTime(2026, 12, 7, 19, 30), home, [
      '192.168.1.1',
      '10.20.0.1',
      '198.51.100.17',
      '203.0.113.9',
      '203.0.113.130',
      '93.184.215.14',
    ], 23.4),
    trace(DateTime(2026, 12, 8, 21, 2), home, [
      '192.168.1.1',
      '10.20.0.1',
      '198.51.100.41',
      '203.0.113.77',
      null,
      '93.184.215.14',
    ], 38.9),
  );
}
