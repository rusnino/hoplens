import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:material_ui/material_ui.dart';

import '../ui/chart_axis.dart';
import '../trace/path_graph.dart';
import '../trace/path_graph_view.dart';
import 'report.dart';

/// The image version of a [Report]: a light card that reads well in any
/// chat, in the platform's typeface.
class ReportView extends StatelessWidget {
  const ReportView({super.key, required this.report});

  final Report report;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final text = theme.textTheme;
    final muted = scheme.onSurfaceVariant;
    const tabular = [FontFeature.tabularFigures()];
    final table = report.imageTable ?? report.table;
    final rows = table?.rows.take(report.imageRows).toList() ?? const [];
    final more = (table?.rows.length ?? 0) - rows.length;

    return ColoredBox(
      color: scheme.surface,
      child: Padding(
        padding: const EdgeInsets.fromLTRB(20, 18, 20, 16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          mainAxisSize: MainAxisSize.min,
          children: [
            Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  'HopLens',
                  style: text.titleSmall?.copyWith(
                    color: scheme.primary,
                    fontWeight: FontWeight.w700,
                  ),
                ),
                const SizedBox(width: 12),
                Expanded(
                  child: Text(
                    timeText(report.time),
                    textAlign: TextAlign.right,
                    style: text.bodySmall?.copyWith(color: muted),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 4),
            Text('${report.title} · ${report.target}', style: text.titleLarge),
            if (report.shownFacts.isNotEmpty) ...[
              const SizedBox(height: 10),
              Table(
                columnWidths: const {
                  0: IntrinsicColumnWidth(),
                  1: FlexColumnWidth(),
                },
                children: [
                  for (final (label, value) in report.shownFacts)
                    TableRow(
                      children: [
                        Padding(
                          padding: const EdgeInsets.only(right: 12, bottom: 2),
                          child: Text(
                            label,
                            style: text.bodyMedium?.copyWith(color: muted),
                          ),
                        ),
                        Text(
                          value,
                          style: text.bodyMedium?.copyWith(
                            fontFeatures: tabular,
                          ),
                        ),
                      ],
                    ),
                ],
              ),
            ],
            if (report.chart != null) ...[
              const SizedBox(height: 12),
              report.chartOwnHeight
                  ? report.chart!
                  : SizedBox(height: 120, child: report.chart),
            ],
            if (table != null && rows.isNotEmpty) ...[
              const SizedBox(height: 12),
              _FitOrScroll(
                builder: (narrow) => Table(
                  defaultVerticalAlignment: TableCellVerticalAlignment.top,
                  columnWidths: {
                    for (var c = 0; c < table.columns.length; c++)
                      c: table.columns[c].wide && !narrow
                          ? const FlexColumnWidth()
                          : const IntrinsicColumnWidth(),
                  },
                  border: TableBorder(
                    horizontalInside: BorderSide(color: scheme.outlineVariant),
                  ),
                  children: [
                    TableRow(
                      children: [
                        for (final c in table.columns)
                          _Cell(
                            c.label,
                            numeric: c.numeric,
                            style: text.labelMedium?.copyWith(color: muted),
                          ),
                      ],
                    ),
                    for (var i = 0; i < rows.length; i++)
                      if (table.headings.contains(i))
                        // A group heading: its name in the label style,
                        // the other cells left empty.
                        TableRow(
                          children: [
                            _Cell(
                              rows[i][0],
                              numeric: false,
                              style: text.labelLarge?.copyWith(
                                color: scheme.primary,
                              ),
                            ),
                            for (var c = 1; c < table.columns.length; c++)
                              const SizedBox.shrink(),
                          ],
                        )
                      else
                        TableRow(
                          children: [
                            for (var c = 0; c < rows[i].length; c++)
                              _Cell(
                                rows[i][c],
                                numeric: table.columns[c].numeric,
                                style: text.bodySmall?.copyWith(
                                  fontFeatures: tabular,
                                ),
                              ),
                          ],
                        ),
                  ],
                ),
              ),
              if (more > 0)
                Padding(
                  padding: const EdgeInsets.only(top: 6),
                  child: Text(
                    '$more more in the text and JSON versions',
                    style: text.bodySmall?.copyWith(color: muted),
                  ),
                ),
            ],
            for (final n in report.notes)
              Padding(
                padding: const EdgeInsets.only(top: 8),
                child: Text(
                  n,
                  style: text.bodySmall?.copyWith(
                    color: muted,
                    fontStyle: FontStyle.italic,
                  ),
                ),
              ),
            const SizedBox(height: 12),
            Text(
              'HopLens ${report.appVersion} · github.com/rusnino/hoplens',
              style: text.labelSmall?.copyWith(color: muted),
            ),
          ],
        ),
      ),
    );
  }
}

/// The image is 600 points wide; on a phone screen (the history) a wide
/// table scrolls sideways instead of wrapping addresses mid-way.
class _FitOrScroll extends StatelessWidget {
  const _FitOrScroll({required this.builder});

  final Widget Function(bool narrow) builder;

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, constraints) {
      if (constraints.maxWidth >= 520) return builder(false);
      return SingleChildScrollView(
        scrollDirection: Axis.horizontal,
        child: builder(true),
      );
    },
  );
}

class _Cell extends StatelessWidget {
  const _Cell(this.text, {required this.numeric, this.style});

  final String text;
  final bool numeric;
  final TextStyle? style;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.fromLTRB(0, 4, 10, 4),
    child: Text(
      text,
      textAlign: numeric ? TextAlign.right : TextAlign.left,
      style: style,
    ),
  );
}

/// Renders [report] off screen into a PNG, [width] logical pixels wide, in
/// the light theme of the current platform.
Future<Uint8List> renderReportPng(
  BuildContext context,
  Report report, {
  double width = 600,
  double pixelRatio = 2,
}) async {
  final platform = Theme.of(context).platform;
  final theme = ThemeData(
    colorSchemeSeed: Colors.teal,
    brightness: Brightness.light,
    platform: platform,
  );
  final boundary = RenderRepaintBoundary();
  const maxHeight = 20000.0;
  final renderView = RenderView(
    view: View.of(context),
    configuration: ViewConfiguration(
      logicalConstraints: BoxConstraints(
        minWidth: width,
        maxWidth: width,
        maxHeight: maxHeight,
      ),
      physicalConstraints: BoxConstraints(
        minWidth: width * pixelRatio,
        maxWidth: width * pixelRatio,
        maxHeight: maxHeight * pixelRatio,
      ),
      devicePixelRatio: pixelRatio,
    ),
    child: RenderPositionedBox(
      alignment: Alignment.topLeft,
      heightFactor: 1,
      child: boundary,
    ),
  );
  final pipeline = PipelineOwner()..rootNode = renderView;
  renderView.prepareInitialFrame();
  final build = BuildOwner(focusManager: FocusManager());
  final root = RenderObjectToWidgetAdapter<RenderBox>(
    container: boundary,
    child: MediaQuery(
      data: MediaQueryData(
        size: Size(width, maxHeight),
        devicePixelRatio: pixelRatio,
      ),
      child: Directionality(
        textDirection: TextDirection.ltr,
        child: Theme(
          data: theme,
          child: DefaultTextStyle(
            style: theme.textTheme.bodyMedium!,
            child: ReportView(report: report),
          ),
        ),
      ),
    ),
  ).attachToRenderTree(build);
  build
    ..buildScope(root)
    ..finalizeTree();
  pipeline
    ..flushLayout()
    ..flushCompositingBits()
    ..flushPaint();
  final image = await boundary.toImage(pixelRatio: pixelRatio);
  try {
    final data = await image.toByteData(format: ui.ImageByteFormat.png);
    return data!.buffer.asUint8List();
  } finally {
    image.dispose();
  }
}

/// The chart of a report read back from the history, rebuilt from its JSON:
/// ping's round-trip times as bars, a bandwidth test's throughput as a line.
/// The chart of a stored report, rebuilt from its JSON (charts are not
/// stored); `ownHeight` as [Report.chartOwnHeight].
({Widget chart, bool ownHeight})? storedChart(
  String tool,
  Map<String, Object?> json,
) {
  if (tool == 'traceroute') {
    final graph = storedPathGraph(json);
    return graph == null
        ? null
        : (chart: PathGraphView(graph: graph), ownHeight: true);
  }
  final bars = _storedBars(tool, json);
  return bars == null ? null : (chart: bars, ownHeight: false);
}

Widget? _storedBars(String tool, Map<String, Object?> json) {
  final List<double?> values;
  final String unit;
  switch (tool) {
    case 'ping':
      values = [
        for (final p in json['probes'] as List? ?? const [])
          ((p as Map)['rtt_ms'] as num?)?.toDouble(),
      ];
      unit = 'ms';
    case 'bandwidth':
      values = [
        for (final i in json['intervals'] as List? ?? const [])
          ((i as Map)['mbps'] as num?)?.toDouble() ?? 0,
      ];
      unit = 'Mbit/s';
    default:
      return null;
  }
  if (values.isEmpty) return null;
  return Builder(
    builder: (context) {
      final c = Theme.of(context).colorScheme;
      return CustomPaint(
        size: Size.infinite,
        painter: _Bars(
          values: values.length > 120
              ? values.sublist(values.length - 120)
              : values,
          bar: c.primary,
          missing: c.error,
          grid: c.outlineVariant,
          unit: unit,
          label: chartLabelStyle(context),
        ),
      );
    },
  );
}

/// Bars with a Y axis; a missing value is a "×" under the zero line.
class _Bars extends CustomPainter {
  _Bars({
    required this.values,
    required this.bar,
    required this.missing,
    required this.grid,
    required this.unit,
    required this.label,
  });

  final List<double?> values;
  final Color bar;
  final Color missing;
  final Color grid;
  final String unit;
  final TextStyle label;

  @override
  void paint(Canvas canvas, Size size) {
    final top = niceCeiling(
      values.whereType<double>().fold(0.0, (a, b) => b > a ? b : a) * 1.05,
    );
    final lost = values.any((v) => v == null);
    final plot = paintYAxis(
      canvas,
      size,
      top: top,
      unit: unit,
      style: label,
      grid: grid,
      markStrip: lost ? 12 : 0,
    );
    final slot = plot.width / values.length;
    for (var i = 0; i < values.length; i++) {
      final v = values[i];
      final x = plot.left + i * slot;
      if (v == null) {
        paintLossMark(
          canvas,
          Offset(x + slot / 2, plot.bottom + 6),
          slot * 0.7 < 7 ? slot * 0.7 : 7,
          missing,
        );
        continue;
      }
      final h = plot.height * (v / top);
      canvas.drawRect(
        Rect.fromLTWH(x + slot * 0.15, plot.bottom - h, slot * 0.7, h),
        Paint()..color = bar,
      );
    }
  }

  @override
  bool shouldRepaint(_Bars old) => old.values != values;
}
