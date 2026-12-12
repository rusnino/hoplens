// Renders the README screenshots into docs/screenshots/.
//
// Not part of the regular test run (lives outside test/). Regenerate with:
//   cd app && flutter test screenshots --update-goldens
//
// Uses the real Roboto and Material Icons fonts shipped with the Flutter SDK,
// so the images look like the app instead of the blocky test font. Network
// results come from FakeNetEngine, so the images are deterministic.

import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:hoplens/main.dart';
import 'package:hoplens/bandwidth/bandwidth_screen.dart';
import 'package:hoplens/lookup/lookup_screen.dart';
import 'package:hoplens/monitor/path_monitor_screen.dart';
import 'package:hoplens/netinfo/network_info_screen.dart';
import 'package:hoplens/ping/ping_screen.dart';
import 'package:hoplens/trace/traceroute_screen.dart';
import 'package:material_ui/material_ui.dart';

import '../test/fake_net_engine.dart';

const _logicalSize = Size(390, 844); // iPhone 15-class viewport
const _pixelRatio = 2.0;

Future<void> _loadFont(String family, List<String> files) async {
  final fonts =
      '${Platform.environment['FLUTTER_ROOT']}'
      '/bin/cache/artifacts/material_fonts';
  final loader = FontLoader(family);
  for (final f in files) {
    final bytes = File('$fonts/$f').readAsBytesSync();
    loader.addFont(Future.value(ByteData.view(bytes.buffer)));
  }
  await loader.load();
}

Future<void> _shoot(WidgetTester tester, HopLensApp app, String name) async {
  tester.view.physicalSize = _logicalSize * _pixelRatio;
  tester.view.devicePixelRatio = _pixelRatio;
  addTearDown(tester.view.reset);

  await tester.pumpWidget(app);
  await tester.pumpAndSettle();
  await expectLater(
    find.byType(HopLensApp),
    matchesGoldenFile('../../docs/screenshots/$name.png'),
  );
}

void main() {
  setUpAll(() async {
    await _loadFont('Roboto', [
      'Roboto-Regular.ttf',
      'Roboto-Medium.ttf',
      'Roboto-Bold.ttf',
    ]);
    await _loadFont('MaterialIcons', ['MaterialIcons-Regular.otf']);
  });

  final engine = FakeNetEngine(lossEvery: 23);

  for (final mode in [ThemeMode.light, ThemeMode.dark]) {
    testWidgets('home screen (${mode.name})', (tester) async {
      await _shoot(
        tester,
        HopLensApp(engine: engine, themeMode: mode),
        'home-${mode.name}',
      );
    });

    testWidgets('ping screen (${mode.name})', (tester) async {
      const ip = '1.1.1.1';
      await _shoot(
        tester,
        HopLensApp(
          engine: engine,
          themeMode: mode,
          home: PingScreen(
            engine: engine,
            initialHost: ip,
            initialResults: [
              for (var seq = 1; seq <= 48; seq++)
                FakeNetEngine.sample(ip, seq, lossEvery: 23),
            ],
          ),
        ),
        'ping-${mode.name}',
      );
    });

    testWidgets('traceroute screen (${mode.name})', (tester) async {
      const ip = '1.1.1.1';
      await _shoot(
        tester,
        HopLensApp(
          engine: engine,
          themeMode: mode,
          home: TracerouteScreen(
            engine: engine,
            initialHost: ip,
            initialHops: [
              for (var ttl = 1; ttl <= 7; ttl++)
                FakeNetEngine.hop(ip, ttl, firstSeq: ttl * 3 - 2),
            ],
          ),
        ),
        'traceroute-${mode.name}',
      );
    });

    testWidgets('bandwidth (${mode.name})', (tester) async {
      await _shoot(
        tester,
        HopLensApp(
          engine: engine,
          themeMode: mode,
          home: BandwidthScreen(
            engine: engine,
            initialServer: 'nas.lan',
            initialSamples: FakeNetEngine.bandwidthSamples(10),
            initialResult: FakeNetEngine.bandwidthSummary(10),
          ),
        ),
        'bandwidth-${mode.name}',
      );
    });

    testWidgets('path monitor (${mode.name})', (tester) async {
      await _shoot(
        tester,
        HopLensApp(
          engine: engine,
          themeMode: mode,
          home: PathMonitorScreen(
            engine: engine,
            initialSnapshot: FakeNetEngine.monitorSnapshot('1.1.1.1', 48),
          ),
        ),
        'monitor-${mode.name}',
      );
    });

    testWidgets('network info (${mode.name})', (tester) async {
      await _shoot(
        tester,
        HopLensApp(
          engine: engine,
          themeMode: mode,
          home: NetworkInfoScreen(engine: engine),
        ),
        'netinfo-${mode.name}',
      );
    });

    testWidgets('lookup DNS (${mode.name})', (tester) async {
      await _shoot(
        tester,
        HopLensApp(
          engine: engine,
          themeMode: mode,
          home: LookupScreen(
            engine: engine,
            initialQuery: 'cloudflare.com',
            initialType: 'NS',
            autoRun: true,
          ),
        ),
        'lookup-dns-${mode.name}',
      );
    });

    testWidgets('lookup ASN (${mode.name})', (tester) async {
      await _shoot(
        tester,
        HopLensApp(
          engine: engine,
          themeMode: mode,
          home: LookupScreen(
            engine: engine,
            initialQuery: '1.1.1.1',
            initialMode: LookupMode.asn,
            autoRun: true,
          ),
        ),
        'lookup-asn-${mode.name}',
      );
    });
  }
}
