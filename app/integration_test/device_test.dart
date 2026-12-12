// Device tests: the built app on an emulator, a simulator or a phone, with
// the real Rust core (RustNetEngine) instead of FakeNetEngine.
//
//   cd app && flutter test integration_test -d <device id>
//
// Checks that need the internet run with --dart-define=HOPLENS_LIVE=true.
// CI runs them in the "device" jobs of android.yml (emulators) and ios.yml
// (simulator). Real phones, and what only they can show: docs/testing.md.

import 'package:flutter_test/flutter_test.dart';
import 'package:hoplens/main.dart';
import 'package:hoplens/net/net_engine.dart';
import 'package:hoplens/src/rust/frb_generated.dart';
import 'package:hoplens/target/target_screen.dart';
import 'package:integration_test/integration_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

const _live = bool.fromEnvironment('HOPLENS_LIVE');
const _engine = RustNetEngine();

/// Pumps frames in real time until [finder] matches or [timeout] passes.
Future<void> _pumpUntil(
  WidgetTester tester,
  Finder finder, {
  Duration timeout = const Duration(seconds: 30),
}) async {
  final deadline = DateTime.now().add(timeout);
  while (finder.evaluate().isEmpty) {
    if (DateTime.now().isAfter(deadline)) {
      fail('Timed out after ${timeout.inSeconds} s waiting for $finder');
    }
    await Future<void>.delayed(const Duration(milliseconds: 200));
    await tester.pump();
  }
}

void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();

  setUpAll(() async {
    await RustLib.init();
    // The iOS Local Network explanation is shown once; not under test here.
    final prefs = await SharedPreferences.getInstance();
    await prefs.setBool('localNetworkExplained', true);
  });

  group('Rust core on the device', () {
    test('reports the app version', () {
      expect(_engine.appVersion, matches(RegExp(r'^\d+\.\d+\.\d+$')));
    });

    test('lists network interfaces with addresses', () async {
      final interfaces = await _engine.interfaces();
      expect(interfaces.expand((i) => i.addresses), isNotEmpty);
    });

    test('resolves localhost', () async {
      expect(await _engine.resolve('localhost'), anyOf('127.0.0.1', '::1'));
    });

    for (final ip in ['127.0.0.1', '::1']) {
      test('pings $ip through an ICMP datagram socket', () async {
        final result = await _engine.ping(
          ip,
          seq: 1,
          timeout: const Duration(seconds: 2),
        );
        expect(result.kind, ProbeKind.echoReply);
        expect(result.rttMs, isNotNull);
      });
    }

    test('traceroute to 127.0.0.1 ends at the first hop', () async {
      final hop = await _engine.traceHop('127.0.0.1', ttl: 1, firstSeq: 10);
      expect(hop.isFinal, isTrue);
      expect(hop.responders, contains('127.0.0.1'));
    });

    test('DNS lookup over the network', () async {
      final result = await _engine.dnsQuery('example.com', 'A');
      expect(result.records, isNotEmpty);
    }, skip: !_live);
  });

  testWidgets('target screen traces 127.0.0.1 with the real core', (
    tester,
  ) async {
    await tester.pumpWidget(
      const HopLensApp(
        engine: _engine,
        home: TargetScreen(engine: _engine, host: '127.0.0.1'),
      ),
    );
    await _pumpUntil(tester, find.text('127.0.0.1 reached in 1 hop'));
  });
}
