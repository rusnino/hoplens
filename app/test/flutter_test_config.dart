import 'dart:async';

import 'package:hoplens/trace/geo.dart';

import 'fake_geo.dart';

/// Before every test file here: the map of a trace places the fake world's
/// documentation addresses (fake_geo.dart), without loading the bundled
/// data through an isolate.
Future<void> testExecutable(FutureOr<void> Function() testMain) async {
  Geo.debugOverride = fakeGeo(world());
  await testMain();
}
