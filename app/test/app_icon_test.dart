// The iOS 26 Liquid Glass icon (ios/Runner/AppIcon.icon) is written by
// hand: its manifest must name layers that exist, and the Xcode project
// must build it into the app (docs/store/listing.md#graphics).
import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

void main() {
  const bundle = 'ios/Runner/AppIcon.icon';

  test('every layer the icon names is an SVG on the 1024 canvas', () {
    final manifest = jsonDecode(
      File('$bundle/icon.json').readAsStringSync(),
    ) as Map<String, Object?>;
    final groups = manifest['groups']! as List;
    expect(groups, isNotEmpty);
    final names = [
      for (final g in groups)
        for (final l in (g as Map)['layers'] as List) (l as Map)['image-name'],
    ];
    expect(names, unorderedEquals(['hop.svg', 'path.svg', 'lens.svg']));
    for (final name in names) {
      final svg = File('$bundle/Assets/$name').readAsStringSync();
      expect(svg, contains('viewBox="0 0 1024 1024"'), reason: '$name');
      // A layer has no background: the icon's fill is the background.
      expect(svg, isNot(contains('<rect')), reason: '$name');
    }
    expect(manifest['fill'], isA<Map<String, Object?>>());
  });

  test('the Xcode project builds it into the app as AppIcon', () {
    final project = File('ios/Runner.xcodeproj/project.pbxproj')
        .readAsStringSync();
    expect(
      project,
      contains(
        'lastKnownFileType = folder.iconcomposer.icon; path = AppIcon.icon;',
      ),
    );
    expect(project, contains('/* AppIcon.icon in Resources */,'));
    // The asset catalog's flat icons stay for iOS 15 to 18.
    expect(
      'ASSETCATALOG_OTHER_FLAGS = "--enable-icon-stack-fallback-generation=disabled";'
          .allMatches(project)
          .length,
      3,
    );
  });
}
