import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../bandwidth/public_servers.dart';
import '../ui/adaptive.dart';

/// Licences of the Rust crates linked into the native core, generated from
/// `app/rust/Cargo.lock` by `app/tool/rust_licenses.py` (cargo-about).
const rustLicensesAsset = 'assets/licenses/rust.json';

/// One licence text that applies to a package.
class PackageLicense {
  const PackageLicense(this.entry, {this.id});

  final LicenseEntry entry;

  /// SPDX identifier, when known (Rust crates).
  final String? id;
}

/// A package (a Rust crate, a Dart package or a library in the Flutter
/// engine) and the licences that apply to it.
class LicensedPackage {
  LicensedPackage(this.name, {this.version});

  final String name;
  final String? version;
  final List<PackageLicense> licenses = [];

  /// "0.23.49 · MIT" for crates, "3 licenses" for packages with several.
  String? get subtitle {
    final ids = {
      for (final l in licenses)
        if (l.id != null) l.id!,
    };
    if (version != null) return [version!, ids.join(', ')].join(' · ');
    return licenses.length > 1 ? '${licenses.length} licenses' : null;
  }
}

int _byName(LicensedPackage a, LicensedPackage b) {
  final byName = a.name.toLowerCase().compareTo(b.name.toLowerCase());
  return byName != 0 ? byName : (a.version ?? '').compareTo(b.version ?? '');
}

List<LicensedPackage> _sorted(Iterable<LicensedPackage> packages) =>
    packages.toList()..sort(_byName);

/// Parses [rustLicensesAsset]: `{"licenses": [{"id", "crates": ["name
/// version"], "text"}]}` into crates sorted by name.
List<LicensedPackage> parseRustLicenses(String source) {
  final data = jsonDecode(source) as Map<String, dynamic>;
  final crates = <String, LicensedPackage>{};
  for (final item in (data['licenses'] as List).cast<Map<String, dynamic>>()) {
    final names = (item['crates'] as List).cast<String>();
    final license = PackageLicense(
      LicenseEntryWithLineBreaks(names, item['text'] as String),
      id: item['id'] as String,
    );
    for (final crate in names) {
      final space = crate.lastIndexOf(' ');
      crates
          .putIfAbsent(
            crate,
            () => LicensedPackage(
              crate.substring(0, space),
              version: crate.substring(space + 1),
            ),
          )
          .licenses
          .add(license);
    }
  }
  return _sorted(crates.values);
}

/// Loads the Rust crates' licences bundled with the app.
Future<List<LicensedPackage>> loadRustLicenses() async {
  // load() + utf8 instead of loadString(): large assets would be decoded in
  // another isolate, which widget tests cannot wait for.
  final data = await rootBundle.load(rustLicensesAsset);
  return parseRustLicenses(
    utf8.decode(
      data.buffer.asUint8List(data.offsetInBytes, data.lengthInBytes),
    ),
  );
}

/// Groups licence entries (Flutter's [LicenseRegistry]) by package.
Future<List<LicensedPackage>> collectLicenses(
  Stream<LicenseEntry> entries,
) async {
  final packages = <String, LicensedPackage>{};
  await for (final entry in entries) {
    for (final name in entry.packages) {
      packages
          .putIfAbsent(name, () => LicensedPackage(name))
          .licenses
          .add(PackageLicense(entry));
    }
  }
  return _sorted(packages.values);
}

Stream<LicenseEntry> _registry() => LicenseRegistry.licenses;

/// Third-party licences: the Rust crates of the network core and the
/// Flutter engine, framework and Dart packages of the app.
class LicensesScreen extends StatefulWidget {
  const LicensesScreen({
    super.key,
    this.rust = loadRustLicenses,
    this.flutter = _registry,
  });

  final Future<List<LicensedPackage>> Function() rust;
  final Stream<LicenseEntry> Function() flutter;

  @override
  State<LicensesScreen> createState() => _LicensesScreenState();
}

class _LicensesScreenState extends State<LicensesScreen> {
  late final _packages = (
    widget.rust(),
    collectLicenses(widget.flutter()),
  ).wait;

  static const _title = 'Open-source licenses';

  @override
  Widget build(BuildContext context) => FutureBuilder(
    future: _packages,
    builder: (context, snapshot) {
      if (snapshot.hasError) {
        return const AdaptivePage(
          title: _title,
          children: [Text('The licenses could not be loaded.')],
        );
      }
      final data = snapshot.data;
      if (data == null) {
        return const AdaptivePage(
          title: _title,
          children: [
            Padding(
              padding: EdgeInsets.all(32),
              child: Center(child: AdaptiveSpinner()),
            ),
          ],
        );
      }
      final (rust, flutter) = data;
      return AdaptivePage(
        title: _title,
        children: [
          AdaptiveSection(
            header: 'Rust core',
            footer:
                '${rust.length} crates in the network core: probes, lookups '
                'and bandwidth tests.',
            children: [for (final p in rust) _PackageTile(package: p)],
          ),
          AdaptiveSection(
            header: 'Flutter and Dart',
            footer:
                'The Flutter engine and framework, the libraries they '
                'include, and the Dart packages the app uses.',
            children: [for (final p in flutter) _PackageTile(package: p)],
          ),
          AdaptiveSection(
            header: 'Data',
            footer:
                'The public iperf3 servers offered for bandwidth tests, '
                'the Certificate Transparency logs browsers trust, which the '
                'TLS check checks SCTs against, and the countries of IP '
                'addresses and the world map that a trace is drawn on.',
            children: [
              _PackageTile(package: _serverList),
              _PackageTile(package: _ctLogList),
              _PackageTile(package: _dbIp),
              _PackageTile(package: _naturalEarth),
            ],
          ),
        ],
      );
    },
  );
}

final _serverList = LicensedPackage('Public iPerf3 Serverlist')
  ..licenses.add(
    const PackageLicense(
      LicenseEntryWithLineBreaks([
        'Public iPerf3 Serverlist',
      ], publicServersLicense),
      id: 'MIT',
    ),
  );

/// Chromium's list of Certificate Transparency logs, in the core
/// (core/tls/src/ct_logs.rs; core/tls/LICENSE.chromium).
final _ctLogList =
    LicensedPackage('Certificate Transparency log list (Chromium)')
      ..licenses.add(
        const PackageLicense(
          LicenseEntryWithLineBreaks([
            'Certificate Transparency log list (Chromium)',
          ], chromiumLicense),
          id: 'BSD-3-Clause',
        ),
      );

/// DB-IP's IP to Country Lite database, for the map of a trace
/// (app/assets/geo/ip-countries.bin, app/tool/geo_data.py).
final _dbIp = LicensedPackage('IP to Country Lite (DB-IP)')
  ..licenses.add(
    const PackageLicense(
      LicenseEntryWithLineBreaks(['IP to Country Lite (DB-IP)'], dbIpLicense),
      id: 'CC-BY-4.0',
    ),
  );

/// The attribution and licence of DB-IP's data.
const dbIpLicense = '''IP Geolocation by DB-IP (https://db-ip.com).

The free IP to Country Lite database by DB-IP is licensed under a Creative
Commons Attribution 4.0 International License
(https://creativecommons.org/licenses/by/4.0/).

Changed for HopLens: its address ranges are stored as a compact table of
range starts, IPv6 by /64 (each /64 takes the country of most of it).''';

/// Natural Earth's countries, for the map of a trace
/// (app/assets/geo/world.bin).
final _naturalEarth = LicensedPackage('Natural Earth')
  ..licenses.add(
    const PackageLicense(
      LicenseEntryWithLineBreaks(['Natural Earth'], naturalEarthTerms),
      id: 'Public domain',
    ),
  );

/// Natural Earth's terms of use, in short.
const naturalEarthTerms =
    '''Made with Natural Earth. Free vector and raster map data at
https://www.naturalearthdata.com.

All versions of Natural Earth raster and vector map data are in the public
domain (https://www.naturalearthdata.com/about/terms-of-use/). HopLens uses
the 1:110m country outlines and the 1:10m countries' label points and
names.''';

/// Chromium's licence (BSD-3-Clause), for its log list.
const chromiumLicense = '''Copyright 2015 The Chromium Authors

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

   * Redistributions of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.
   * Redistributions in binary form must reproduce the above
copyright notice, this list of conditions and the following disclaimer
in the documentation and/or other materials provided with the
distribution.
   * Neither the name of Google LLC nor the names of its
contributors may be used to endorse or promote products derived from
this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.''';

class _PackageTile extends StatelessWidget {
  const _PackageTile({required this.package});

  final LicensedPackage package;

  @override
  Widget build(BuildContext context) => AdaptiveTile(
    title: package.name,
    subtitle: package.subtitle,
    onTap: () => pushPage<void>(
      context,
      title: package.name,
      builder: (_) => LicenseDetailScreen(package: package),
    ),
  );
}

/// The licence texts of one package.
class LicenseDetailScreen extends StatelessWidget {
  const LicenseDetailScreen({super.key, required this.package});

  final LicensedPackage package;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final body = theme.textTheme.bodySmall;
    return AdaptivePage(
      title: package.name,
      subtitle: package.version,
      children: [
        for (final license in package.licenses)
          AdaptiveCard(
            child: Padding(
              padding: const EdgeInsets.fromLTRB(16, 8, 16, 16),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  if (license.id != null)
                    Padding(
                      padding: const EdgeInsets.only(top: 8),
                      child: Text(
                        license.id!,
                        style: theme.textTheme.titleSmall,
                      ),
                    ),
                  for (final p in license.entry.paragraphs)
                    p.indent == LicenseParagraph.centeredIndent
                        ? Padding(
                            padding: const EdgeInsets.only(top: 8),
                            child: Text(
                              p.text,
                              style: body?.copyWith(
                                fontWeight: FontWeight.w600,
                              ),
                              textAlign: TextAlign.center,
                            ),
                          )
                        : Padding(
                            padding: EdgeInsetsDirectional.only(
                              top: 8,
                              start: 16.0 * p.indent,
                            ),
                            child: Text(p.text, style: body),
                          ),
                ],
              ),
            ),
          ),
      ],
    );
  }
}
