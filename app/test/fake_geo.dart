import 'dart:io';

import 'package:hoplens/trace/geo.dart';

/// The bundled map data, read from disk as the app reads it.
World world() => World.decode(File('assets/geo/world.bin').readAsBytesSync());

/// A Geo for widget tests: [world]'s countries with addresses of the
/// documentation ranges placed in made-up ones.
Geo fakeGeo(World w) => Geo(
  world: w,
  date: '2026-12-23',
  countryOf: (ip) => switch (ip) {
    _ when ip.startsWith('198.51.100.') || ip.startsWith('2001:db8:200:') =>
      'DE',
    _ when ip.startsWith('203.0.113.') || ip.startsWith('2001:db8:300:') =>
      'NL',
    '93.184.215.14' || '2606:2800:21f:cb07:6820:80da:af6b:8b2c' => 'US',
    _ => null,
  },
);
