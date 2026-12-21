// Device tests: the built app on an emulator, a simulator or a phone, with
// the real Rust core (RustNetEngine) instead of FakeNetEngine.
//
//   cd app && flutter test integration_test -d <device id>
//
// Checks that need the internet run with --dart-define=HOPLENS_LIVE=true.
// CI runs them in the "device" jobs of android.yml (emulators) and ios.yml
// (simulator). Real phones, and what only they can show: docs/testing.md.

import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:hoplens/about/report_problem.dart';
import 'package:hoplens/main.dart';
import 'package:hoplens/net/net_engine.dart';
import 'package:hoplens/share/report.dart';
import 'package:hoplens/share/report_image.dart';
import 'package:hoplens/ui/keep_awake.dart';
import 'package:hoplens/ui/notify.dart';
import 'package:hoplens/src/rust/frb_generated.dart';
import 'package:hoplens/subnet/subnet_screen.dart' show SubnetScreen;
import 'package:hoplens/target/target_screen.dart';
import 'package:hoplens/ui/adaptive.dart' show mediumWidth;
import 'package:integration_test/integration_test.dart';
import 'package:material_ui/material_ui.dart'
    show NavigationBar, NavigationRail;
import 'package:shared_preferences/shared_preferences.dart';

const _live = bool.fromEnvironment('HOPLENS_LIVE');

/// Bandwidth servers the CI host runs for these tests (docs/testing.md):
/// iperf3 on port 5301, xfr on 5201 with [_xfrPsk]. Unset on a phone.
const _bwHost = String.fromEnvironment('HOPLENS_BW_HOST');
const _xfrPsk = 'hoplens-ci';

/// One bandwidth run against the host's servers; its summary.
Future<BwSummary> _bandwidth({
  required BwServer kind,
  required int port,
  required BwProtocol protocol,
  required BwDirection direction,
  String? psk,
}) async {
  final run = _engine.startBandwidth(
    kind: kind,
    server: '$_bwHost:$port',
    protocol: protocol,
    direction: direction,
    duration: const Duration(seconds: 3),
    bitrateMbps: protocol == BwProtocol.udp ? 20 : null,
    psk: psk,
  );
  try {
    final events = await run.events.toList();
    return events.map((e) => e.result).whereType<BwSummary>().single;
  } finally {
    run.dispose();
  }
}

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
      final shown = find
          .byType(Text)
          .evaluate()
          .map((e) => (e.widget as Text).data)
          .nonNulls
          .take(40)
          .join(' | ');
      fail(
        'Timed out after ${timeout.inSeconds} s waiting for $finder; '
        'on screen: $shown',
      );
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

  group('bandwidth against real servers on the host', () {
    // An iperf3 server closes its listening socket while it tidies up after
    // a test, so one started right after the last is refused: give it time.
    setUp(() => Future<void>.delayed(const Duration(seconds: 2)));

    test('iperf3: TCP download', () async {
      final r = await _bandwidth(
        kind: BwServer.iperf3,
        port: 5301,
        protocol: BwProtocol.tcp,
        direction: BwDirection.download,
      );
      expect(r.mbps, greaterThan(1));
      expect(r.bytes.toInt(), greaterThan(0));
    });

    test('iperf3: TCP upload, retransmits counted on Android', () async {
      final r = await _bandwidth(
        kind: BwServer.iperf3,
        port: 5301,
        protocol: BwProtocol.tcp,
        direction: BwDirection.upload,
      );
      expect(r.mbps, greaterThan(1));
      // The phone's own TCP_INFO; iOS has no public equivalent.
      expect(r.retransmits != null, Platform.isAndroid);
      expect(r.rttMs, isNotNull);
    });

    test('iperf3: UDP upload at a fixed rate', () async {
      final r = await _bandwidth(
        kind: BwServer.iperf3,
        port: 5301,
        protocol: BwProtocol.udp,
        direction: BwDirection.upload,
      );
      expect(r.mbps, inInclusiveRange(5, 25));
      expect(r.udpLossPct, isNotNull);
    });

    test('xfr: TCP both ways with a pre-shared key', () async {
      final r = await _bandwidth(
        kind: BwServer.xfr,
        port: 5201,
        protocol: BwProtocol.tcp,
        direction: BwDirection.bidir,
        psk: _xfrPsk,
      );
      expect(r.sendMbps, greaterThan(1));
      expect(r.recvMbps, greaterThan(1));
    });

    test('xfr: QUIC download with a pre-shared key', () async {
      final r = await _bandwidth(
        kind: BwServer.xfr,
        port: 5201,
        protocol: BwProtocol.quic,
        direction: BwDirection.download,
        psk: _xfrPsk,
      );
      expect(r.mbps, greaterThan(1));
    });

    test('xfr: a wrong key is refused', () async {
      await expectLater(
        _bandwidth(
          kind: BwServer.xfr,
          port: 5201,
          protocol: BwProtocol.tcp,
          direction: BwDirection.download,
          psk: 'wrong',
        ),
        throwsA(anything),
      );
    });
  }, skip: _bwHost.isEmpty ? 'HOPLENS_BW_HOST is not set' : null);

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

    test('Paris traceroute: one flow, bound to its id', () async {
      final flow = randomFlowBase();
      final hop = await _engine.traceHop(
        '127.0.0.1',
        ttl: 1,
        firstSeq: 20,
        flow: flow,
      );
      expect(hop.isFinal, isTrue);
      expect(hop.probes.map((p) => p.kind), everyElement(ProbeKind.echoReply));
    });

    test('looking for xfr servers nearby returns', () async {
      // NWBrowser / NsdManager through the platform channel. The emulator's
      // and the simulator's networks have no xfr server announcing itself;
      // the call has to come back, with whatever it found.
      final found = await _engine.nearbyServers(
        '_xfr._tcp',
        timeout: const Duration(seconds: 2),
      );
      expect(found, isA<List<NearbyServer>>());
    });

    test('looking for the LAN scan\'s Bonjour types returns', () async {
      // Nine types at once: within Android's ten requests per app, and each
      // declared for iOS (NSBonjourServices) — an undeclared one fails.
      final found = await _engine.localServices(
        localServiceKinds.keys.toList(),
        timeout: const Duration(seconds: 3),
      );
      debugPrint('bonjour: ${found.length} services');
      expect(found, isA<List<LocalService>>());
    });

    test('UDP traces: Android only', () {
      // iOS gives UDP sockets no Time Exceeded.
      expect(_engine.udpTraceSupported, Platform.isAndroid);
    });

    for (final ip in ['127.0.0.1', '::1']) {
      if (Platform.isAndroid) {
        test('UDP Paris trace to $ip: Port Unreachable is the reply', () async {
          final hop = await _engine.traceHop(
            ip,
            ttl: 1,
            firstSeq: 30,
            flow: randomFlowBase(),
            protocol: TraceProtocol.udp,
          );
          expect(hop.isFinal, isTrue);
          expect(
            hop.probes.map((p) => p.kind),
            everyElement(ProbeKind.echoReply),
          );
          expect(hop.responders, [ip]);
        });
      }

      test('all-paths trace to $ip: one router, six flows', () async {
        final hop = await _engine.traceHopMultipath(
          ip,
          ttl: 1,
          firstSeq: 100,
          flowBase: randomFlowBase(),
        );
        expect(hop.isFinal, isTrue);
        expect(hop.sent, 6);
        expect(hop.lost, 0);
        expect(hop.routers.single.isTarget, isTrue);
        expect(hop.routers.single.flows, hasLength(6));
      });

      test('path MTU to $ip with Don\'t Fragment set', () async {
        final events = await _engine.pathMtu(ip).toList();
        final result = events.last.result!;
        // Loopback is larger than Ethernet: the largest size tried passes.
        expect(result.mtu, 1500);
        expect(result.exact, isTrue);
        expect(result.blackHole, isFalse);
        expect(events.where((e) => e.probe != null), hasLength(2));
      });
    }

    test('LAN networks: private IPv4 subnets, a /24 at most', () async {
      final list = await _engine.lanNetworks();
      for (final n in list) {
        expect(int.parse(n.cidr.split('/').last), greaterThanOrEqualTo(24));
        expect(n.hosts, inInclusiveRange(1, 254));
      }
    });

    test('LAN scan of loopback finds this device by ping', () async {
      final events = await _engine.lanScan('127.0.0.1/32').toList();
      final host = events.map((e) => e.host).nonNulls.last;
      expect(host.address, '127.0.0.1');
      expect(host.pingMs, isNotNull);
      expect(host.isSelf, isTrue);
      expect(events.first.phase, LanPhase.ping);
      // No IPv6 all-nodes ping on loopback (nor anywhere on iOS).
      expect(events.where((e) => e.phase == LanPhase.ipv6), isEmpty);
    });

    test('port scan of a local listener: open, with its banner', () async {
      final server = await ServerSocket.bind(InternetAddress.loopbackIPv4, 0);
      server.listen((s) {
        s.write('SSH-2.0-HopLensDevice\r\n');
      });
      addTearDown(server.close);
      final events = await _engine.scanPorts('127.0.0.1', [
        server.port,
      ]).toList();
      final open = events.map((e) => e.openPort).nonNulls.single;
      expect(open.port, server.port);
      expect(open.banner, 'SSH-2.0-HopLensDevice');
      expect(events.last.done, 1);
    });

    test(
      'TLS check through the core: a plain-text server, a closed port',
      () async {
        // A greeting instead of a TLS record: the handshake reads as plain
        // text, a verdict, not an error.
        final server = await ServerSocket.bind(InternetAddress.loopbackIPv4, 0);
        server.listen((s) {
          s.write('220 mx.hoplens.test ESMTP\r\n');
        });
        addTearDown(server.close);
        final r = await _engine.tlsCheck('127.0.0.1:${server.port}');
        expect(r.verdict, 'handshake_failed');
        expect(r.summary, contains('plain text'));
        expect(r.chain, isEmpty);
        expect(r.address, '127.0.0.1');

        // Nothing listens: no connection, an error that says so.
        final closed = await ServerSocket.bind(InternetAddress.loopbackIPv4, 0);
        final port = closed.port;
        await closed.close();
        await expectLater(
          _engine.tlsCheck('127.0.0.1:$port'),
          throwsA(predicate((e) => '$e'.contains('refused the connection'))),
        );
      },
    );

    test(
      "TLS check through the core: this phone's own verifier answers",
      () async {
        // A self-signed certificate on loopback: neither Mozilla's roots
        // nor the phone trust it, and the phone's own verifier was asked
        // (on Android only once MainActivity handed it the JVM).
        final context = SecurityContext()
          ..useCertificateChainBytes(utf8.encode(_testCert))
          ..usePrivateKeyBytes(utf8.encode(_testKey));
        final server = await SecureServerSocket.bind(
          InternetAddress.loopbackIPv4,
          0,
          context,
        );
        server.listen(
          (s) => s.listen((_) {}, onError: (_) {}),
          onError: (_) {},
        );
        addTearDown(server.close);
        final r = await _engine.tlsCheck('127.0.0.1:${server.port}');
        expect(r.chain, isNotEmpty);
        expect(r.publicTrusted, isFalse);
        expect(r.deviceTrusted, isFalse, reason: 'the phone was not asked');
        expect(r.verdict, 'untrusted');
      },
    );

    test('errors of streaming calls arrive in the stream', () async {
      await expectLater(
        _engine.lanScan('not a subnet').toList(),
        throwsA(predicate((e) => '$e'.contains('not an IPv4 subnet'))),
      );
      await expectLater(
        _engine.scanPorts('127.0.0.1', const []).toList(),
        throwsA(predicate((e) => '$e'.contains('0 ports'))),
      );
    });

    test('iperf3: busy on every port, explained', () async {
      // An iperf3 server already testing someone: it reads our cookie and
      // answers ACCESS_DENIED (-1). Two ports, both busy.
      Future<ServerSocket> busyServer() async {
        final server = await ServerSocket.bind(InternetAddress.loopbackIPv4, 0);
        server.listen((s) {
          var got = 0;
          s.listen((data) {
            got += data.length;
            if (got >= 37) {
              s.add([0xFF]);
              s.close();
            }
          }, onError: (_) {});
        });
        addTearDown(server.close);
        return server;
      }

      final first = await busyServer();
      final second = await busyServer();
      final run = _engine.startBandwidth(
        kind: BwServer.iperf3,
        server: '127.0.0.1:${first.port}',
        extraPorts: [second.port],
        protocol: BwProtocol.tcp,
        direction: BwDirection.upload,
        duration: const Duration(seconds: 2),
      );
      addTearDown(run.dispose);
      await expectLater(
        run.events.toList(),
        throwsA(
          predicate((e) => '$e'.contains('busy with other tests (2 ports')),
        ),
      );
    });

    test('DNS lookup over the network', () async {
      final result = await _engine.dnsQuery('example.com', 'A');
      expect(result.records, isNotEmpty);
    }, skip: !_live);

    test('DNS lookup through the network\'s own servers', () async {
      final servers = await _engine.systemDnsServers();
      final result = await _engine.dnsQuery(
        'example.com',
        'A',
        server: servers.join(','),
      );
      expect(result.records, isNotEmpty);
    }, skip: !_live);
  });

  test('reads the DNS servers the system uses', () async {
    final servers = await _engine.systemDnsServers();
    debugPrint('system DNS servers: $servers');
    expect(servers, isNotEmpty);
    for (final s in servers) {
      expect(InternetAddress.tryParse(s), isNotNull, reason: s);
    }
  });

  test('keeps the screen on and lets it sleep again', () async {
    KeepAwake.acquire();
    expect(await KeepAwake.isOn(), isTrue);
    KeepAwake.release();
    expect(await KeepAwake.isOn(), isFalse);
  });

  test('names the system and phone for a bug report', () async {
    final device = await readDevice();
    debugPrint('device: $device');
    expect(device, isNotNull);
    // An iPad names its system iPadOS ("iPadOS 26.5").
    expect(device!.system, matches(RegExp(r'^(Android \d|iOS \d|iPadOS \d)')));
    expect(device.model, isNotEmpty);
  });

  test('notifications: the platform answers; posting never fails', () async {
    // Not asked here (that would show the system's prompt): whatever the
    // answer, the native side is there and posting is safe without it.
    final permission = await MeasurementNotices.permission();
    debugPrint('notification permission: $permission');
    expect(permission, isNotNull);
    await MeasurementNotices.measuring(true);
    await MeasurementNotices.post(
      id: 1,
      title: 'Traceroute · 127.0.0.1',
      body: '127.0.0.1 reached in 1 hop',
    );
    await MeasurementNotices.measuring(false);
  });

  testWidgets('a report renders as a PNG on the device', (tester) async {
    await tester.pumpWidget(
      const Directionality(textDirection: TextDirection.ltr, child: SizedBox()),
    );
    final context = tester.element(find.byType(SizedBox));
    final png = await renderReportPng(
      context,
      Report(
        tool: 'traceroute',
        title: 'Traceroute',
        target: '127.0.0.1',
        appVersion: _engine.appVersion,
        facts: const [('Address', '127.0.0.1')],
        table: const ReportTable(
          columns: [ReportColumn('#', numeric: true), ReportColumn('Host')],
          rows: [
            ['1', '127.0.0.1'],
          ],
        ),
      ),
    );
    expect(png.sublist(0, 4), [0x89, 0x50, 0x4E, 0x47]);
    // 600 logical pixels at 2×.
    expect(ByteData.sublistView(png, 16, 20).getUint32(0), 1200);
  });

  // The whole app at this device's own size: a phone, the Pixel Tablet
  // (1280 × 800 dp) and the unfolded Pixel Fold in CI (android.yml). An
  // overflow anywhere fails the test. Live only: Overview asks for this
  // network's public addresses as it opens.
  testWidgets('the app at this screen\'s size: its navigation and a tool', (
    tester,
  ) async {
    await tester.pumpWidget(const HopLensApp(engine: _engine));
    await tester.pump(const Duration(seconds: 1));
    final view = tester.view;
    final width = view.physicalSize.width / view.devicePixelRatio;
    debugPrint(
      'Screen: ${width.round()} × '
      '${(view.physicalSize.height / view.devicePixelRatio).round()} dp',
    );
    if (Platform.isAndroid) {
      // Android: the rail from 600 dp, the bottom bar below.
      final wide = mediumWidth(width);
      expect(find.byType(NavigationRail), wide ? findsOneWidget : findsNothing);
      expect(find.byType(NavigationBar), wide ? findsNothing : findsOneWidget);
    }
    await tester.tap(find.text('Tools').first);
    await _pumpUntil(tester, find.text('Traceroute'));
    final subnet = find.text('Subnet calculator');
    await tester.scrollUntilVisible(
      subnet,
      200,
      scrollable: find
          .ancestor(
            of: find.text('Traceroute').first,
            matching: find.byType(Scrollable),
          )
          .first,
    );
    // A tap while the list still glides after the drag only stops it: let it
    // come to rest, and tap again if the page did not open.
    final page = find.byType(SubnetScreen);
    for (var i = 0; i < 5 && page.evaluate().isEmpty; i++) {
      await Future<void>.delayed(const Duration(milliseconds: 700));
      await tester.pump();
      await tester.ensureVisible(subnet.last);
      await tester.pump();
      await tester.tap(subnet.last, warnIfMissed: false);
      await Future<void>.delayed(const Duration(milliseconds: 700));
      await tester.pump();
    }
    await _pumpUntil(tester, page);
  }, skip: !_live);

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

    // All paths: the same target through the multipath engine.
    await tester.tap(find.text('All paths'));
    await _pumpUntil(
      tester,
      find.text('127.0.0.1 reached in 1 hop · one path'),
    );

    // Path MTU of loopback, through the MTU tab.
    await tester.tap(find.text('MTU'));
    await _pumpUntil(tester, find.text('1500 bytes'));
  });
}

/// A throwaway self-signed server certificate (an end entity, not a CA:
/// a self-signed CA reads as `invalid`) and its key, for the loopback TLS
/// server of one test only: not a secret, trusted by nothing.
const _testCert = '''
-----BEGIN CERTIFICATE-----
MIIB0zCCAXmgAwIBAgIUdazy6RZXfMT+JarajgN9R1DN/SkwCgYIKoZIzj0EAwIw
HjEcMBoGA1UEAwwTSG9wTGVucyBkZXZpY2UgdGVzdDAgFw0yNjEyMTkwMzQxMjZa
GA8yMTI2MTEyNTAzNDEyNlowHjEcMBoGA1UEAwwTSG9wTGVucyBkZXZpY2UgdGVz
dDBZMBMGByqGSM49AgEGCCqGSM49AwEHA0IABJpF3mOzDbDGX4ZsBo4Ub3cKDXOU
Jag9bX6+Qd8wS8BSftDZx8NFLWHbTqk+bQMst2rOTbMXpRluE1kziJoCH2KjgZIw
gY8wHQYDVR0OBBYEFODz3+YKvnFqwCEDL0grjuH46DPGMB8GA1UdIwQYMBaAFODz
3+YKvnFqwCEDL0grjuH46DPGMBoGA1UdEQQTMBGHBH8AAAGCCWxvY2FsaG9zdDAM
BgNVHRMBAf8EAjAAMA4GA1UdDwEB/wQEAwIHgDATBgNVHSUEDDAKBggrBgEFBQcD
ATAKBggqhkjOPQQDAgNIADBFAiEAsNEl5fX7JrPnM+8Uox1R3eW+f+mntcN3+eEe
UO/6b3ICICksk5A3IeDDk6oUD91Vi8+AElyRM6Khheb4IMQKt0pH
-----END CERTIFICATE-----
''';

const _testKey = '''
-----BEGIN PRIVATE KEY-----
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgx3tsr4yECVCQSpD+
43oYf48v5w1K1JqTsaSFG2oxuCGhRANCAASaRd5jsw2wxl+GbAaOFG93Cg1zlCWo
PW1+vkHfMEvAUn7Q2cfDRS1h206pPm0DLLdqzk2zF6UZbhNZM4iaAh9i
-----END PRIVATE KEY-----
''';
