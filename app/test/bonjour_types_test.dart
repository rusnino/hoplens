// The LAN scan's Bonjour types must be declared for iOS, and stay within
// what Android allows an app at once (lib/net/nearby.dart).
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:hoplens/net/nearby.dart';

void main() {
  test('every Bonjour type is declared in Info.plist', () {
    final plist = File('ios/Runner/Info.plist').readAsStringSync();
    final declared = RegExp(
      r'<key>NSBonjourServices</key>\s*<array>(.*?)</array>',
      dotAll: true,
    ).firstMatch(plist)!.group(1)!;
    for (final type in [xfrServiceType, ...localServiceKinds.keys]) {
      expect(declared, contains('<string>$type</string>'), reason: type);
    }
  });

  test('at most nine types: Android allows ten requests (one resolves)', () {
    expect(localServiceKinds.length, lessThanOrEqualTo(9));
  });
}
