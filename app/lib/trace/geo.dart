// Offline geolocation for the map of a trace (docs/trace-map.md): which
// country an address is registered in (DB-IP Lite) and the countries'
// outlines (Natural Earth), both shipped with the app and read here.
// app/tool/geo_data.py writes the two files and describes their layout.

import 'dart:convert' show Utf8Decoder;
import 'dart:io' show InternetAddress, InternetAddressType, gzip;
import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart' show rootBundle;

/// A country a hop can be placed in: ISO 3166 code, English name and the
/// point its hops are drawn at (Natural Earth's label point).
class GeoCountry {
  const GeoCountry(this.code, this.name, this.lon, this.lat);

  final String code;
  final String name;
  final double lon;
  final double lat;

  /// The name inside a sentence: "the Netherlands", "the Bahamas".
  String get inSentence {
    if (name.startsWith('The ')) return 'the ${name.substring(4)}';
    final the =
        name.startsWith('United ') ||
        name.endsWith('Islands') ||
        name.endsWith('Republic') ||
        name.endsWith('Lands') ||
        const {
          'Netherlands',
          'Caribbean Netherlands',
          'Philippines',
          'Maldives',
          'Comoros',
        }.contains(name);
    return the ? 'the $name' : name;
  }
}

/// One shape of the world map: a country's rings, each a flat list of
/// longitude, latitude pairs; [code] is null for land without one.
class GeoShape {
  const GeoShape(this.code, this.rings);

  final String? code;
  final List<Float32List> rings;
}

class _Reader {
  _Reader(this.data, String magic) {
    if (String.fromCharCodes(data.sublist(0, 4)) != magic || data[4] != 1) {
      throw const FormatException('not a HopLens map file of version 1');
    }
    pos = 5;
  }

  final Uint8List data;
  late int pos;

  int u8() => data[pos++];

  int u16() => (data[pos++] << 8) | data[pos++];

  int i16() => u16().toSigned(16);

  int u32() => (u16() << 16) | u16();

  String text(int n) {
    final s = String.fromCharCodes(data, pos, pos + n);
    pos += n;
    return s;
  }

  String utf8(int n) {
    final s = const Utf8Decoder().convert(data, pos, pos + n);
    pos += n;
    return s;
  }

  /// An unsigned varint of up to 64 bits (wrapping into Dart's signed int).
  int varint() {
    var v = 0;
    var shift = 0;
    while (true) {
      final b = data[pos++];
      v |= (b & 0x7f) << shift;
      if (b < 0x80) return v;
      shift += 7;
    }
  }

  int zigzag() {
    final v = varint();
    return (v >>> 1) ^ -(v & 1);
  }
}

/// The world map: every country a hop can be in, and the outlines.
class World {
  const World(this.countries, this.shapes);

  final Map<String, GeoCountry> countries;
  final List<GeoShape> shapes;

  /// Reads `world.bin` (gzip).
  static World decode(Uint8List packed) {
    final r = _Reader(Uint8List.fromList(gzip.decode(packed)), 'HLWD');
    final countries = <String, GeoCountry>{};
    for (var n = r.u16(); n > 0; n--) {
      final code = r.text(2);
      final name = r.utf8(r.u8());
      final lon = r.i16() / 100;
      final lat = r.i16() / 100;
      countries[code] = GeoCountry(code, name, lon, lat);
    }
    final shapes = <GeoShape>[];
    for (var n = r.u16(); n > 0; n--) {
      final code = r.text(2);
      final rings = <Float32List>[];
      for (var k = r.u16(); k > 0; k--) {
        final points = r.u16();
        final ring = Float32List(points * 2);
        var x = 0, y = 0;
        for (var i = 0; i < points; i++) {
          x += r.zigzag();
          y += r.zigzag();
          ring[2 * i] = x / 10;
          ring[2 * i + 1] = y / 10;
        }
        rings.add(ring);
      }
      shapes.add(GeoShape(code == '--' ? null : code, rings));
    }
    return World(countries, shapes);
  }
}

/// Which country each address range is registered in (DB-IP Lite): range
/// starts in order, each with its country; IPv6 by /64.
class IpCountries {
  IpCountries._(
    this.date,
    this._codes,
    this._v4,
    this._v4c,
    this._v6,
    this._v6c,
  );

  /// When the data was fetched (YYYY-MM-DD).
  final String date;
  final List<String> _codes;
  final Uint32List _v4;
  final Uint8List _v4c;

  /// The top 64 bits of each IPv6 start, sign bit flipped so that signed
  /// order is the addresses' order.
  final Int64List _v6;
  final Uint8List _v6c;

  static const _flip = -9223372036854775808; // 1 << 63

  /// Reads `ip-countries.bin` (gzip).
  static IpCountries decode(Uint8List packed) {
    final r = _Reader(Uint8List.fromList(gzip.decode(packed)), 'HLIP');
    final date = r.text(r.u8());
    final codes = [for (var n = r.u8(); n > 0; n--) r.text(2)];
    final n4 = r.u32();
    final v4 = Uint32List(n4), v4c = Uint8List(n4);
    var s = 0;
    for (var i = 0; i < n4; i++) {
      s += r.varint();
      v4[i] = s;
      v4c[i] = r.u8();
    }
    final n6 = r.u32();
    final v6 = Int64List(n6), v6c = Uint8List(n6);
    s = 0;
    for (var i = 0; i < n6; i++) {
      s += r.varint();
      v6[i] = s ^ _flip;
      v6c[i] = r.u8();
    }
    return IpCountries._(date, codes, v4, v4c, v6, v6c);
  }

  /// The country code [ip] is registered in, or null: private, reserved
  /// and unknown addresses have none. A NAT64 address (64:ff9b::/96) is
  /// looked up by the IPv4 address in it.
  String? of(String ip) {
    final pct = ip.indexOf('%');
    final addr = InternetAddress.tryParse(pct < 0 ? ip : ip.substring(0, pct));
    if (addr == null) return null;
    final b = addr.rawAddress;
    int index;
    if (addr.type == InternetAddressType.IPv4) {
      index = _v4c[_last(_v4.length, (i) => _v4[i] <= _u32(b, 0))];
    } else if (_nat64(b)) {
      index = _v4c[_last(_v4.length, (i) => _v4[i] <= _u32(b, 12))];
    } else {
      final key = ((_u32(b, 0) << 32) | _u32(b, 4)) ^ _flip;
      index = _v6c[_last(_v6.length, (i) => _v6[i] <= key)];
    }
    final code = _codes[index];
    return code == 'ZZ' ? null : code;
  }

  static int _u32(Uint8List b, int at) =>
      (b[at] << 24) | (b[at + 1] << 16) | (b[at + 2] << 8) | b[at + 3];

  static bool _nat64(Uint8List b) =>
      b[0] == 0 &&
      b[1] == 0x64 &&
      b[2] == 0xff &&
      b[3] == 0x9b &&
      b.sublist(4, 12).every((x) => x == 0);

  /// The last index whose start is not past the address (index 0 starts
  /// at the first address, so there always is one).
  static int _last(int length, bool Function(int i) notPast) {
    var lo = 0, hi = length - 1;
    while (lo < hi) {
      final mid = (lo + hi + 1) >> 1;
      if (notPast(mid)) {
        lo = mid;
      } else {
        hi = mid - 1;
      }
    }
    return lo;
  }
}

/// The map data: the world, and the country of an address.
class Geo {
  Geo({required this.world, required this.countryOf, this.date});

  final World world;
  final String? Function(String ip) countryOf;

  /// When the address data was fetched (YYYY-MM-DD).
  final String? date;

  /// The country [ip] is registered in, if the map has a point for it.
  GeoCountry? country(String ip) => world.countries[countryOf(ip)];

  /// Tests and screenshots put a Geo with their own addresses here.
  @visibleForTesting
  static Geo? debugOverride;

  static Geo? _loaded;
  static Future<Geo?>? _loading;

  /// The map data once loaded ([load]), or null.
  static Geo? get ready => debugOverride ?? _loaded;

  /// Loads the bundled data once (some 0.1 s, off the UI isolate); null
  /// if it cannot be read.
  static Future<Geo?> load() {
    if (ready case final geo?) return SynchronousFuture(geo);
    return _loading ??= _load();
  }

  static Future<Geo?> _load() async {
    try {
      final world = await rootBundle.load('assets/geo/world.bin');
      final ips = await rootBundle.load('assets/geo/ip-countries.bin');
      final (w, c) = await compute(_decodeBoth, (
        world.buffer.asUint8List(world.offsetInBytes, world.lengthInBytes),
        ips.buffer.asUint8List(ips.offsetInBytes, ips.lengthInBytes),
      ));
      return _loaded = Geo(world: w, countryOf: c.of, date: c.date);
    } catch (e) {
      debugPrint('map data: $e');
      return null;
    }
  }

  static (World, IpCountries) _decodeBoth((Uint8List, Uint8List) files) =>
      (World.decode(files.$1), IpCountries.decode(files.$2));
}

/// The Natural Earth projection (Šavrič, Jenny, Patterson, Petrovič and
/// Hurni, 2011) of a longitude and latitude in degrees: x within ±2.74,
/// y within ±1.42, north up (y grows to the south, as on a canvas).
(double, double) naturalEarth(double lon, double lat) {
  final l = lon * math.pi / 180;
  final p = lat * math.pi / 180;
  final p2 = p * p, p4 = p2 * p2;
  final x =
      l *
      (0.8707 -
          0.131979 * p2 +
          p4 * (-0.013791 + p4 * (0.003971 * p2 - 0.001529 * p4)));
  final y =
      p *
      (1.007226 +
          p2 * (0.015085 + p4 * (-0.044475 + 0.028874 * p2 - 0.005916 * p4)));
  return (x, -y);
}
