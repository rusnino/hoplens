import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

/// The smallest round value at or above [v] (1, 1.5, 2, 3, 4, 5, 6 or 8
/// × 10ⁿ, so the half line is round too): axis tops read "50 ms", not
/// "43.7", without leaving half the chart empty.
double niceCeiling(double v) {
  if (!(v > 0)) return 1;
  final exp = math.pow(10, (math.log(v) / math.ln10).floor()).toDouble();
  for (final m in const [1, 1.5, 2, 3, 4, 5, 6, 8, 10]) {
    if (m * exp >= v - 1e-9) return m * exp;
  }
  return 10 * exp;
}

/// An axis value as short as it can be: 60, 7.5, 0.25, 0.
String axisNumber(double v) {
  for (var d = 0; d <= 2; d++) {
    final t = v.toStringAsFixed(d);
    if ((double.parse(t) - v).abs() < 1e-9) return t;
  }
  return v.toStringAsFixed(2);
}

/// Grid lines at 0, half and [top] with their values in a gutter on the
/// right ("50 ms", "25", "0"); returns where the data goes. [markStrip]
/// keeps room under the zero line for loss marks.
Rect paintYAxis(
  Canvas canvas,
  Size size, {
  required double top,
  required String unit,
  required TextStyle style,
  required Color grid,
  double markStrip = 0,
  TextScaler textScaler = TextScaler.noScaling,
}) {
  // Gbit/s from 1000 Mbit/s; the unit only on the top line.
  final giga = unit == 'Mbit/s' && top >= 1000;
  String value(double v) {
    final n = axisNumber(giga ? v / 1000 : v);
    return v == top ? '$n ${giga ? 'Gbit/s' : unit}' : n;
  }

  final labels = [
    for (final v in [top, top / 2, 0.0])
      TextPainter(
        text: TextSpan(text: value(v), style: style),
        textDirection: TextDirection.ltr,
        textScaler: textScaler,
      )..layout(),
  ];
  final gutter = labels.map((l) => l.width).reduce(math.max) + 6;
  final half = labels.first.height / 2;
  final plot = Rect.fromLTRB(
    0,
    half,
    math.max(0, size.width - gutter),
    math.max(half, size.height - math.max(half, markStrip)),
  );
  final line = Paint()
    ..color = grid
    ..strokeWidth = 1;
  for (var i = 0; i < 3; i++) {
    final y = plot.top + plot.height * i / 2;
    canvas.drawLine(Offset(plot.left, y), Offset(plot.right, y), line);
    final l = labels[i];
    l.paint(canvas, Offset(size.width - l.width, y - l.height / 2));
  }
  return plot;
}

/// Axis labels follow the text size up to 150 %, so they stay readable
/// without crowding a chart of fixed height.
TextScaler chartTextScaler(BuildContext context) =>
    MediaQuery.textScalerOf(context).clamp(maxScaleFactor: 1.5);

/// The style of axis labels: small, quiet, tabular figures.
TextStyle chartLabelStyle(BuildContext context) {
  final theme = Theme.of(context);
  return (theme.textTheme.labelSmall ?? const TextStyle(fontSize: 11)).copyWith(
    color: theme.colorScheme.onSurfaceVariant,
    fontFeatures: const [FontFeature.tabularFigures()],
  );
}

/// A lost sample: "×" under the zero line, so loss differs from a spike by
/// shape, not only by colour.
void paintLossMark(Canvas canvas, Offset centre, double size, Color color) {
  final p = Paint()
    ..color = color
    ..strokeWidth = math.max(1.2, size / 4)
    ..strokeCap = StrokeCap.round;
  final r = size / 2;
  canvas
    ..drawLine(centre + Offset(-r, -r), centre + Offset(r, r), p)
    ..drawLine(centre + Offset(-r, r), centre + Offset(r, -r), p);
}
