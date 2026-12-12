import 'package:flutter_test/flutter_test.dart';
import 'package:hoplens/main.dart';
import 'package:material_ui/material_ui.dart';

import 'fake_engine.dart';

void main() {
  testWidgets('home screen lists the diagnostic tools', (tester) async {
    await tester.pumpWidget(HopLensApp(engine: FakePingEngine()));

    expect(find.text('HopLens'), findsOneWidget);
    expect(find.text('Ping'), findsOneWidget);
    expect(find.text('Traceroute'), findsOneWidget);
    expect(find.text('Path monitor'), findsOneWidget);
  });

  testWidgets('ping runs, shows stats and stops', (tester) async {
    await tester.pumpWidget(HopLensApp(engine: FakePingEngine(lossEvery: 4)));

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
    await tester.pumpWidget(HopLensApp(engine: FakePingEngine()));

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
  });
}
