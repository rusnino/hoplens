import 'dart:convert';

import 'package:flutter/services.dart' show rootBundle;

/// The bundled snapshot of public iperf3 servers (app/tool/iperf3_servers.py).
const publicServersAsset = 'assets/iperf3/servers.json';

/// A public iperf3 server from the Public iPerf3 Serverlist.
class PublicServer {
  const PublicServer({
    required this.host,
    required this.firstPort,
    required this.lastPort,
    required this.reverse,
    required this.udp,
    required this.ipv6,
    required this.continent,
    required this.country,
    required this.city,
    required this.provider,
    this.gbps,
  });

  factory PublicServer.fromJson(Map<String, dynamic> j) {
    final ports = (j['ports'] as List).cast<int>();
    return PublicServer(
      host: j['host'] as String,
      firstPort: ports.first,
      lastPort: ports.last,
      reverse: j['reverse'] as bool? ?? false,
      udp: j['udp'] as bool? ?? false,
      ipv6: j['ipv6'] as bool? ?? false,
      continent: j['continent'] as String? ?? '',
      country: j['country'] as String? ?? '',
      city: j['city'] as String? ?? '',
      provider: j['provider'] as String? ?? '',
      gbps: j['gbps'] as String?,
    );
  }

  final String host;

  /// Each port runs one test at a time; the range offers several.
  final int firstPort;
  final int lastPort;

  /// Supports download (iperf3 -R) and UDP.
  final bool reverse;
  final bool udp;
  final bool ipv6;
  final String continent;

  /// ISO 3166 code, e.g. "AT".
  final String country;
  final String city;
  final String provider;

  /// Link speed as listed: "10" or "2x25" (Gbit/s).
  final String? gbps;

  /// The ports after the first, tried while one is busy.
  List<int> get extraPorts => [
    for (var p = firstPort + 1; p <= lastPort; p++) p,
  ];

  /// "iperf.example.net:5201", "[2001:db8::1]:5201".
  String get address =>
      host.contains(':') ? '[$host]:$firstPort' : '$host:$firstPort';

  /// "5201" or "5201–5210", never broken across lines.
  String get portLabel =>
      firstPort == lastPort ? '$firstPort' : '$firstPort–\u2060$lastPort';

  /// The country's flag, from its two letters.
  String get flag => country.length == 2
      ? String.fromCharCodes(
          country.toUpperCase().codeUnits.map((c) => 0x1F1E6 + c - 0x41),
        )
      : '';

  /// "10 Gbit/s", "2×100 Gbit/s", never broken across lines.
  String? get speed =>
      gbps == null ? null : '${gbps!.replaceAll('x', '×')}\u00a0Gbit/\u2060s';

  bool matches(String query) {
    final q = query.trim().toLowerCase();
    if (q.isEmpty) return true;
    return [
      host,
      city,
      country,
      provider,
      continent,
    ].any((f) => f.toLowerCase().contains(q));
  }
}

class PublicServerList {
  const PublicServerList({required this.fetched, required this.servers});

  /// When the snapshot was taken (YYYY-MM-DD).
  final String fetched;
  final List<PublicServer> servers;

  /// Continents with their servers, in alphabetical order.
  Map<String, List<PublicServer>> byContinent(String query) {
    final out = <String, List<PublicServer>>{};
    for (final s in servers.where((s) => s.matches(query))) {
      out.putIfAbsent(s.continent, () => []).add(s);
    }
    return Map.fromEntries(
      out.entries.toList()..sort((a, b) => a.key.compareTo(b.key)),
    );
  }
}

PublicServerList parsePublicServers(String json) {
  final doc = jsonDecode(json) as Map<String, dynamic>;
  return PublicServerList(
    fetched: doc['fetched'] as String? ?? '',
    servers: [
      for (final s in doc['servers'] as List)
        PublicServer.fromJson(s as Map<String, dynamic>),
    ],
  );
}

PublicServerList? _loaded;

/// The bundled list, read once.
Future<PublicServerList> loadPublicServers() async => _loaded ??=
    parsePublicServers(await rootBundle.loadString(publicServersAsset));

/// The list's licence, shown under Open-source licenses.
const publicServersLicense = '''MIT License

Copyright (c) 2022 R0GGER

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.''';
