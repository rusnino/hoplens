import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:hoplens/main.dart';
import 'package:material_ui/material_ui.dart';

import 'fake_net_engine.dart';

void main() {
  testWidgets('home screen lists the diagnostic tools', (tester) async {
    await tester.pumpWidget(HopLensApp(engine: FakeNetEngine()));

    expect(find.text('HopLens'), findsOneWidget);
    expect(find.text('Ping'), findsOneWidget);
    expect(find.text('Traceroute'), findsOneWidget);
    expect(find.text('Path monitor'), findsOneWidget);
  });

  testWidgets('ping runs, shows stats and stops', (tester) async {
    await tester.pumpWidget(HopLensApp(engine: FakeNetEngine(lossEvery: 4)));

    await tester.tap(find.text('Ping'));
    await tester.pumpAndSettle();
    expect(find.text('Host or IPv4 address'), findsOneWidget);

    await tester.enterText(find.byType(TextField), 'example.com');
    await tester.tap(find.text('Start'));
    await tester.pump(); // resolve
    await tester.pump(const Duration(seconds: 4)); // 1 immediate + 4 periodic

    expect(find.text('Pinging 93.184.215.14'), findsOneWidget);
    expect(find.text('Stop'), findsOneWidget);
    expect(find.textContaining('reply from 93.184.215.14'), findsWidgets);
    expect(find.text('timeout'), findsOneWidget); // seq 4 is lost
    expect(find.text('20.0%'), findsOneWidget); // 1 of 5 lost

    await tester.tap(find.text('Stop'));
    await tester.pump();
    expect(find.text('Start'), findsOneWidget);
  });

  testWidgets('traceroute walks hops until the target answers', (tester) async {
    await tester.pumpWidget(HopLensApp(engine: FakeNetEngine()));

    await tester.tap(find.text('Traceroute'));
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(TextField), 'example.com');
    await tester.tap(find.text('Start'));
    await tester.pumpAndSettle();

    expect(find.text('93.184.215.14 reached in 7 hops'), findsOneWidget);
    expect(find.text('192.168.1.1'), findsOneWidget);
    expect(find.text('no reply'), findsOneWidget);
    expect(find.text('load-balanced: 2 paths'), findsOneWidget);
    expect(find.text('33% loss'), findsOneWidget);
    expect(find.text('Start'), findsOneWidget);
    // Hops are enriched with reverse DNS and origin AS.
    expect(find.text('ae1.core1.ala.example.net'), findsOneWidget);
    expect(find.text('AS64500 · EXAMPLE-TRANSIT'), findsNWidgets(2));
  });

  Future<void> openLookup(WidgetTester tester) async {
    await tester.pumpWidget(HopLensApp(engine: FakeNetEngine()));
    await tester.tap(find.text('DNS / WHOIS / ASN'));
    await tester.pumpAndSettle();
  }

  testWidgets('DNS lookup shows records and switches type', (tester) async {
    await openLookup(tester);
    await tester.enterText(find.byType(TextField), 'example.com');
    await tester.testTextInput.receiveAction(TextInputAction.search);
    await tester.pumpAndSettle();

    expect(find.text('104.16.132.229'), findsOneWidget);
    expect(find.text('via 1.1.1.1:53 · 18 ms · No Error'), findsOneWidget);

    await tester.tap(find.text('MX'));
    await tester.pumpAndSettle();
    expect(find.text('10 mx1.example.net'), findsOneWidget);
    expect(find.text('104.16.132.229'), findsNothing);
  });

  testWidgets('ASN lookup for a public and a private address', (tester) async {
    await openLookup(tester);
    await tester.tap(find.text('ASN'));
    await tester.pumpAndSettle();

    await tester.enterText(find.byType(TextField), '1.1.1.1');
    await tester.testTextInput.receiveAction(TextInputAction.search);
    await tester.pumpAndSettle();
    expect(find.text('AS13335'), findsOneWidget);
    expect(find.text('CLOUDFLARENET, US'), findsOneWidget);
    expect(find.text('1.1.1.0/24'), findsOneWidget);

    await tester.enterText(find.byType(TextField), '192.168.1.1');
    await tester.testTextInput.receiveAction(TextInputAction.search);
    await tester.pumpAndSettle();
    expect(
      find.text('192.168.1.1 is private, reserved or not announced in BGP'),
      findsOneWidget,
    );
  });

  testWidgets('WHOIS shows the referral chain', (tester) async {
    await openLookup(tester);
    await tester.tap(find.text('WHOIS'));
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(TextField), 'example.com');
    await tester.testTextInput.receiveAction(TextInputAction.search);
    await tester.pumpAndSettle();

    expect(find.text('whois.iana.org'), findsOneWidget);
    expect(find.text('whois.verisign-grs.com'), findsOneWidget);
    expect(find.textContaining('Domain Name: EXAMPLE.COM'), findsOneWidget);
  });

  testWidgets('network info shows public IPs, first hop and interfaces', (
    tester,
  ) async {
    await tester.pumpWidget(HopLensApp(engine: FakeNetEngine()));
    await tester.tap(find.text('Network info'));
    await tester.pumpAndSettle();

    expect(find.text('203.0.113.77'), findsOneWidget);
    expect(find.text('203.0.113.0/24 · KZ'), findsOneWidget);
    expect(find.text('2001:db8:4a:1::23'), findsOneWidget); // public IPv6
    expect(find.text('2001:db8:4a::/48 · KZ'), findsOneWidget);
    expect(find.text('192.168.1.1'), findsOneWidget); // first hop
    expect(find.text('wlan0'), findsOneWidget);
    expect(find.text('192.168.1.23/24'), findsOneWidget);
    final list = find.byType(Scrollable).first;
    await tester.scrollUntilVisible(
      find.text('carrier NAT'),
      200,
      scrollable: list,
    );
    expect(find.text('100.72.14.9/30'), findsOneWidget);

    await tester.scrollUntilVisible(find.text('lo'), 200, scrollable: list);
    expect(find.text('127.0.0.1/8'), findsOneWidget);
  });

  testWidgets('network info without IPv6', (tester) async {
    await tester.pumpWidget(HopLensApp(engine: FakeNetEngine()..noIpv6 = true));
    await tester.tap(find.text('Network info'));
    await tester.pumpAndSettle();

    expect(find.textContaining('no IPv6 connectivity'), findsOneWidget);
    expect(find.text('203.0.113.77'), findsOneWidget);
  });

  testWidgets('path monitor runs rounds, shows per-hop loss, exports JSON', (
    tester,
  ) async {
    await tester.pumpWidget(HopLensApp(engine: FakeNetEngine()));
    await tester.tap(find.text('Path monitor'));
    await tester.pumpAndSettle();

    await tester.enterText(find.byType(TextField), 'example.com');
    await tester.tap(find.text('Start'));
    await tester.pump(); // resolve + first round
    for (var i = 0; i < 5; i++) {
      await tester.pump(const Duration(seconds: 1));
    }

    expect(find.textContaining('Round 6 · 7 hops'), findsOneWidget);
    expect(find.text('192.168.1.1'), findsOneWidget);
    expect(find.text('no reply'), findsOneWidget); // hop 3
    expect(find.text('100% loss'), findsOneWidget);
    expect(find.text('33% loss'), findsOneWidget); // hop 5: rounds 3 and 6 lost
    // ECMP hop 4: the other responder is shown as "+1".
    expect(find.textContaining('+1', findRichText: true), findsOneWidget);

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
    await tester.tap(find.byTooltip('Copy session as JSON'));
    await tester.pump(); // clipboard write completes
    await tester.pump(const Duration(milliseconds: 300)); // snackbar in
    expect(copied, contains('"format":"hoplens-monitor/1"'));
    expect(find.text('Session JSON copied to clipboard'), findsOneWidget);

    await tester.tap(find.text('Stop'));
    await tester.pumpAndSettle(const Duration(seconds: 2));
    expect(find.text('Start'), findsOneWidget);
  });

  Future<void> openBandwidth(WidgetTester tester) async {
    tester.view.physicalSize = const Size(1170, 2532);
    tester.view.devicePixelRatio = 3;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(HopLensApp(engine: FakeNetEngine()));
    await tester.tap(find.text('Bandwidth'));
    await tester.pumpAndSettle();
  }

  testWidgets('bandwidth test shows live throughput and a summary', (
    tester,
  ) async {
    await openBandwidth(tester);
    await tester.enterText(find.byType(TextField).first, '192.168.1.10');
    await tester.tap(find.text('5 s'));
    await tester.tap(find.text('Start test'));
    await tester.pump();
    await tester.pump(const Duration(seconds: 2));

    expect(find.text('Now'), findsOneWidget);
    expect(find.text('Stop'), findsOneWidget);

    await tester.pump(const Duration(seconds: 4));
    await tester.pumpAndSettle();
    expect(find.text('Average'), findsOneWidget);
    expect(find.text('856 Mbit/s'), findsOneWidget);
    expect(find.text('Retransmits'), findsOneWidget);
    expect(find.text('Start test'), findsOneWidget);
  });

  testWidgets('bandwidth explains an unreachable server', (tester) async {
    await openBandwidth(tester);
    await tester.enterText(
      find.byType(TextField).first,
      FakeNetEngine.deadServer,
    );
    await tester.tap(find.text('Start test'));
    await tester.pump(const Duration(seconds: 2));
    await tester.pumpAndSettle();

    expect(
      find.textContaining('Is an xfr server running there?'),
      findsOneWidget,
    );
    expect(find.text('Start test'), findsOneWidget);
  });
}
