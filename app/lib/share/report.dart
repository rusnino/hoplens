import 'dart:convert';

import 'package:clock/clock.dart';
import 'package:flutter/widgets.dart';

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
  const ReportTable({required this.columns, required this.rows});

  final List<ReportColumn> columns;
  final List<List<String>> rows;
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
    this.imageRows = 40,
    DateTime? time,
  }) : time = time ?? clock.now();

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

  /// The image shows at most this many rows; text and JSON have all.
  final int imageRows;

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
      final widths = [
        for (var c = 0; c < t.columns.length; c++)
          [
            t.columns[c].label.length,
            for (final r in t.rows) r[c].length,
          ].fold(0, _max),
      ];
      String line(List<String> cells) => [
        for (var c = 0; c < cells.length; c++)
          t.columns[c].numeric
              ? cells[c].padLeft(widths[c])
              : cells[c].padRight(widths[c]),
      ].join('  ').trimRight();
      out.writeln(line([for (final c in t.columns) c.label]));
      for (final r in t.rows) {
        out.writeln(line(r));
      }
    }
    if (notes.isNotEmpty) {
      out.writeln();
      notes.forEach(out.writeln);
    }
    return out.toString();
  }

  String jsonText() => const JsonEncoder.withIndent('  ').convert({
    'app': 'HopLens',
    'version': appVersion,
    'tool': tool,
    'target': target,
    'time': isoTime(time),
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
