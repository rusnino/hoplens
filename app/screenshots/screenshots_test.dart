// Renders the README screenshots into docs/screenshots/.
//
// Not part of the regular test run (lives outside test/). Regenerate with:
//   cd app && flutter test screenshots --update-goldens
//
// Uses the real Roboto and Material Icons fonts shipped with the Flutter SDK,
// so the images look like the app instead of the blocky test font.

import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:hoplens/main.dart';
import 'package:material_ui/material_ui.dart';

const _logicalSize = Size(390, 844); // iPhone 15-class viewport
const _pixelRatio = 2.0;

Future<void> _loadFont(String family, List<String> files) async {
  final fonts = '${Platform.environment['FLUTTER_ROOT']}'
      '/bin/cache/artifacts/material_fonts';
  final loader = FontLoader(family);
  for (final f in files) {
    final bytes = File('$fonts/$f').readAsBytesSync();
    loader.addFont(Future.value(ByteData.view(bytes.buffer)));
  }
  await loader.load();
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

  for (final mode in [ThemeMode.light, ThemeMode.dark]) {
    testWidgets('home screen (${mode.name})', (tester) async {
      tester.view.physicalSize = _logicalSize * _pixelRatio;
      tester.view.devicePixelRatio = _pixelRatio;
      addTearDown(tester.view.reset);

      await tester.pumpWidget(HopLensApp(themeMode: mode));
      await tester.pumpAndSettle();

      await expectLater(
        find.byType(HopLensApp),
        matchesGoldenFile('../../docs/screenshots/home-${mode.name}.png'),
      );
    });
  }
}
