import 'dart:convert';

import 'package:clock/clock.dart';
import 'package:flutter/widgets.dart';

import '../net/run_network.dart';

/// One column of a [ReportTable].
class ReportColumn {
  const ReportColumn(this.label, {this.numeric = false, this.wide = false});

  final String label;

  /// Right-aligned (numbers).
  final bool numeric;

  /// Takes the room left in the image and wraps there (host names).
  final bool wide;
}

class ReportTable {
  const ReportTable({
    required this.columns,
    required this.rows,
    this.headings = const {},
  });

  final List<ReportColumn> columns;
  final List<List<String>> rows;

  /// Rows that head a group (a comparison's "Target", "Route"): only their
  /// first cell counts. The text indents the rows under them; the image
  /// sets them apart.
  final Set<int> headings;
}

/// A result to share: as plain text (aligned like mtr's report), a JSON
/// file or a PNG image. Each tool builds one from what it shows.
class Report {
  Report({
    required this.tool,
    required this.title,
    required this.target,
    required this.appVersion,
    this.facts = const [],
    this.table,
    this.imageTable,
    this.notes = const [],
    this.json = const {},
    this.chart,
    this.chartOwnHeight = false,
    this.imageRows = 40,
    this.summary,
    this.network,
    DateTime? time,
  }) : time = time ?? clock.now();

  /// A report kept in the history ([toStored]); [chart] rebuilt by the
  /// caller, as charts are not stored.
  factory Report.fromStored(
    Map<String, Object?> m, {
    Widget? chart,
    bool chartOwnHeight = false,
  }) {
    ReportTable? table(Object? t) {
      if (t is! Map) return null;
      return ReportTable(
        columns: [
          for (final c in t['columns'] as List)
            ReportColumn(
              (c as Map)['label'] as String,
              numeric: c['numeric'] == true,
              wide: c['wide'] == true,
            ),
        ],
        rows: [
          for (final r in t['rows'] as List) [for (final c in r as List) '$c'],
        ],
        headings: {
          for (final i in t['headings'] as List? ?? const []) i as int,
        },
      );
    }

    return Report(
      tool: m['tool'] as String,
      title: m['title'] as String,
      target: m['target'] as String,
      appVersion: m['version'] as String,
      time: DateTime.parse(m['time'] as String).toLocal(),
      facts: [
        for (final f in m['facts'] as List? ?? const [])
          ('${(f as List)[0]}', '${f[1]}'),
      ],
      table: table(m['table']),
      imageTable: table(m['image_table']),
      notes: [for (final n in m['notes'] as List? ?? const []) '$n'],
      json: (m['json'] as Map?)?.cast<String, Object?>() ?? const {},
      imageRows: m['image_rows'] as int? ?? 40,
      summary: m['summary'] as String?,
      network: RunNetwork.fromJson(m['network']),
      chart: chart,
      chartOwnHeight: chartOwnHeight,
    );
  }

  /// The same report with [n] as its network.
  Report withNetwork(RunNetwork? n) => Report(
    tool: tool,
    title: title,
    target: target,
    appVersion: appVersion,
    facts: facts,
    table: table,
    imageTable: imageTable,
    notes: notes,
    json: json,
    chart: chart,
    chartOwnHeight: chartOwnHeight,
    imageRows: imageRows,
    summary: summary,
    network: n,
    time: time,
  );

  /// "ping", "traceroute"…: file names and the JSON `tool` field.
  final String tool;

  /// "Ping", "Traceroute"…
  final String title;

  /// The host as entered.
  final String target;
  final String appVersion;
  final DateTime time;

  /// Label and value lines above the table.
  final List<(String, String)> facts;
  final ReportTable? table;

  /// The table for the image, when it differs: fewer columns, a host and its
  /// names stacked in one cell. Defaults to [table].
  final ReportTable? imageTable;

  /// Lines below the table, such as time spent in the background.
  final List<String> notes;

  /// Tool-specific JSON fields, after the common ones.
  final Map<String, Object?> json;

  /// Drawn in the image only, between the facts and the table.
  final Widget? chart;

  /// [chart] sets its own height (a graph that grows with the path), rather
  /// than the image's fixed 120-point chart band.
  final bool chartOwnHeight;

  /// The image shows at most this many rows; text and JSON have all.
  final int imageRows;

  /// One line for the history list: "0.0% loss · 14.8 ms".
  final String? summary;

  /// The network the run was on, when known: the first fact, and
  /// `network` in JSON — a provider asks which line it was.
  final RunNetwork? network;

  /// [facts], led by the network.
  List<(String, String)> get shownFacts => [
    if (network != null) ('Network', network!.long),
    ...facts,
  ];

  String get heading => 'HopLens $appVersion · $title · $target';

  /// "hoplens-ping-1.1.1.1-20261213-151005.png"
  String fileName(String extension) {
    final safe = target
        .trim()
        .replaceAll(RegExp(r'[^A-Za-z0-9.-]+'), '-')
        .replaceAll(RegExp(r'^-+|-+$'), '');
    String two(int v) => v.toString().padLeft(2, '0');
    final t = time;
    final stamp =
        '${t.year}${two(t.month)}${two(t.day)}-'
        '${two(t.hour)}${two(t.minute)}${two(t.second)}';
    final name = [
      'hoplens',
      tool,
      if (safe.isNotEmpty) safe,
      stamp,
    ].join('-').toLowerCase();
    return '$name.$extension';
  }

  String text() {
    final out = StringBuffer()
      ..writeln(heading)
      ..writeln(timeText(time));
    final facts = shownFacts;
    if (facts.isNotEmpty) {
      out.writeln();
      final width = facts.map((f) => f.$1.length).fold(0, _max);
      for (final (label, value) in facts) {
        out.writeln('${label.padRight(width)}  $value'.trimRight());
      }
    }
    final t = table;
    if (t != null && t.rows.isNotEmpty) {
      out.writeln();
      // Rows under a heading are indented by two spaces.
      final indent = t.headings.isEmpty ? '' : '  ';
      final body = [
        for (var i = 0; i < t.rows.length; i++)
          if (!t.headings.contains(i))
            [indent + t.rows[i][0], ...t.rows[i].skip(1)],
      ];
      final widths = [
        for (var c = 0; c < t.columns.length; c++)
          [
            t.columns[c].label.length,
            for (final r in body) r[c].length,
          ].fold(0, _max),
      ];
      String line(List<String> cells) => [
        for (var c = 0; c < cells.length; c++)
          t.columns[c].numeric
              ? cells[c].padLeft(widths[c])
              : cells[c].padRight(widths[c]),
      ].join('  ').trimRight();
      out.writeln(line([for (final c in t.columns) c.label]));
      for (var i = 0; i < t.rows.length; i++) {
        final r = t.rows[i];
        out.writeln(
          t.headings.contains(i) ? r[0] : line([indent + r[0], ...r.skip(1)]),
        );
      }
    }
    if (notes.isNotEmpty) {
      out.writeln();
      notes.forEach(out.writeln);
    }
    return out.toString();
  }

  /// Everything but the chart, for the history ([Report.fromStored]).
  Map<String, Object?> toStored() {
    Map<String, Object?>? table(ReportTable? t) => t == null
        ? null
        : {
            'columns': [
              for (final c in t.columns)
                {'label': c.label, 'numeric': c.numeric, 'wide': c.wide},
            ],
            'rows': t.rows,
            if (t.headings.isNotEmpty)
              'headings': (t.headings.toList()..sort()),
          };
    return {
      'tool': tool,
      'title': title,
      'target': target,
      'version': appVersion,
      'time': isoTime(time),
      'summary': summary,
      'facts': [
        for (final (label, value) in facts) [label, value],
      ],
      'table': table(this.table),
      'image_table': table(imageTable),
      'notes': notes,
      'image_rows': imageRows,
      'json': json,
      'network': ?network?.toJson(),
    };
  }

  String jsonText() => const JsonEncoder.withIndent('  ').convert({
    'app': 'HopLens',
    'version': appVersion,
    'tool': tool,
    'target': target,
    'time': isoTime(time),
    'network': ?network?.toJson(),
    ...json,
  });
}

int _max(int a, int b) => a > b ? a : b;

String _two(int v) => v.toString().padLeft(2, '0');

String _offset(DateTime t) {
  final o = t.timeZoneOffset;
  final sign = o.isNegative ? '-' : '+';
  final m = o.inMinutes.abs();
  return '$sign${_two(m ~/ 60)}:${_two(m % 60)}';
}

/// "2026-12-13 15:10:05 UTC+05:00"
String timeText(DateTime t) =>
    '${t.year}-${_two(t.month)}-${_two(t.day)} '
    '${_two(t.hour)}:${_two(t.minute)}:${_two(t.second)} UTC${_offset(t)}';

/// "2026-12-13T15:10:05+05:00"
String isoTime(DateTime t) =>
    '${t.year}-${_two(t.month)}-${_two(t.day)}T'
    '${_two(t.hour)}:${_two(t.minute)}:${_two(t.second)}${_offset(t)}';

/// Milliseconds for a table cell: "1.23", "12.3", "—".
String reportMs(double? v) =>
    v == null ? '—' : v.toStringAsFixed(v < 10 ? 2 : 1);

/// Milliseconds for JSON: rounded to microseconds.
double? jsonMs(double? v) =>
    v == null ? null : (v * 1000).roundToDouble() / 1000;
