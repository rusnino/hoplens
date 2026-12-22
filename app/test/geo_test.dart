import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:hoplens/trace/geo.dart';
import 'package:hoplens/trace/trace_map.dart';

import 'fake_geo.dart';

void main() {
  late IpCountries ips;
  setUpAll(() {
    ips = IpCountries.decode(
      File('assets/geo/ip-countries.bin').readAsBytesSync(),
    );
  });

  test('countries of addresses, from DB-IP Lite', () {
    expect(ips.of('8.8.8.8'), 'US');
    expect(ips.of('77.88.8.8'), 'RU');
    expect(ips.of('95.59.0.1'), 'KZ');
    expect(ips.of('1.1.1.1'), 'AU');
    expect(ips.of('2a00:1450:4001::1'), 'DE');
    expect(ips.of('2a02:6b8::feed:0ff'), 'RU');
    expect(ips.of('2001:4860:4860::8888'), 'CA'); // as DB-IP has it
    // NAT64: the IPv4 address inside.
    expect(ips.of('64:ff9b::808:808'), 'US');
    expect(ips.of('fe80::1%en0'), isNull);
    for (final none in [
      '10.0.0.1',
      '192.168.1.1',
      '100.64.0.1',
      '127.0.0.1',
      '0.0.0.0',
      '255.255.255.255',
      '198.51.100.17',
      'fd12::1',
      '::1',
      '2001:db8::1',
      'not an address',
    ]) {
      expect(ips.of(none), isNull, reason: none);
    }
    expect(ips.date, matches(RegExp(r'^\d{4}-\d{2}-\d{2}$')));
  });

  test('every country of the addresses has a point and a name', () {
    final w = world();
    expect(w.countries['DE']?.name, 'Germany');
    expect(w.countries['US']?.name, 'United States');
    expect(w.countries['HK']?.name, 'Hong Kong');
    expect(w.countries['RE']?.name, 'Réunion');
    expect(w.countries['CN']?.name, 'China');
    expect(w.countries['BS']?.inSentence, 'the Bahamas');
    expect(w.countries['KY']?.inSentence, 'the Cayman Islands');
    expect(w.countries['KZ']?.inSentence, 'Kazakhstan');
    final kz = w.countries['KZ']!;
    expect(kz.lon, inInclusiveRange(46, 88));
    expect(kz.lat, inInclusiveRange(40, 56));
    expect(w.countries.length, greaterThan(240));
    expect(w.shapes.length, greaterThan(170));
    expect(w.shapes.where((s) => s.code == 'RU'), hasLength(1));
  });

  test('a trace placed by country, with its legs', () {
    final geo = fakeGeo(world());
    final places = placeTrace(geo, [
      (ttl: 1, addresses: ['192.168.1.1'], target: false),
      (ttl: 2, addresses: ['198.51.100.1'], target: false),
      (ttl: 3, addresses: <String>[], target: false),
      (ttl: 4, addresses: ['198.51.100.17', '203.0.113.9'], target: false),
      (ttl: 5, addresses: ['203.0.113.10'], target: false),
      (ttl: 6, addresses: ['93.184.215.14'], target: true),
    ]);
    expect([for (final s in places.stops) s.country.code], ['DE', 'NL', 'US']);
    expect([for (final s in places.stops) s.hops], ['2, 4', '4–5', '6']);
    expect(
      [for (final (a, b) in places.legs) '${a.country.code}>${b.country.code}'],
      ['DE>NL', 'NL>US'],
    );
    expect(
      places.description,
      'Hops 2, 4 in Germany, hops 4–5 in the Netherlands and hop 6 in the '
      'United States (the host).',
    );
    expect(
      placeTrace(geo, [
        (ttl: 7, addresses: ['93.184.215.14'], target: true),
      ]).description,
      'Hop 7 in the United States (the host).',
    );
    expect(
      placeTrace(geo, [
        (ttl: 1, addresses: ['10.0.0.1'], target: false),
      ]).stops,
      isEmpty,
    );
  });

  test('the Natural Earth projection', () {
    expect(naturalEarth(0, 0), (0.0, -0.0));
    final (x, _) = naturalEarth(180, 0);
    expect(x, closeTo(2.7353, 1e-3));
    final (_, y) = naturalEarth(0, 90);
    expect(y, closeTo(-1.4224, 1e-3));
  });
}
