import 'package:flutter_test/flutter_test.dart';
import 'package:hoplens/main.dart';

void main() {
  testWidgets('home screen lists the diagnostic tools', (tester) async {
    await tester.pumpWidget(const HopLensApp());

    expect(find.text('HopLens'), findsOneWidget);
    expect(find.text('Ping'), findsOneWidget);
    expect(find.text('Traceroute'), findsOneWidget);
    expect(find.text('Path monitor'), findsOneWidget);
  });
}
