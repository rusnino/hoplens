import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:material_ui/material_ui.dart';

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
            if (report.facts.isNotEmpty) ...[
              const SizedBox(height: 10),
              Table(
                columnWidths: const {
                  0: IntrinsicColumnWidth(),
                  1: FlexColumnWidth(),
                },
                children: [
                  for (final (label, value) in report.facts)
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
              SizedBox(height: 120, child: report.chart),
            ],
            if (table != null && rows.isNotEmpty) ...[
              const SizedBox(height: 12),
              Table(
                defaultVerticalAlignment: TableCellVerticalAlignment.top,
                columnWidths: {
                  for (var c = 0; c < table.columns.length; c++)
                    c: table.columns[c].wide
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
                  for (final r in rows)
                    TableRow(
                      children: [
                        for (var c = 0; c < r.length; c++)
                          _Cell(
                            r[c],
                            numeric: table.columns[c].numeric,
                            style: text.bodySmall?.copyWith(
                              fontFeatures: tabular,
                            ),
                          ),
                      ],
                    ),
                ],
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
