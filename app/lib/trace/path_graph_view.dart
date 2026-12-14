import 'dart:math' as math;

import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoColors;
import 'package:material_ui/material_ui.dart';

import '../ui/adaptive.dart';
import '../ui/chart_axis.dart';
import '../ui/chart_semantics.dart';
import 'path_graph.dart';

/// The graph of an all-paths trace, hop 1 at the top: each hop's routers
/// side by side, lines between routers that flows went through one after
/// the other — thicker for more flows. A load-balanced hop shows as a
/// "diamond": the path splits, then meets again.
class PathGraphView extends StatelessWidget {
  const PathGraphView({super.key, required this.graph});

  final PathGraph graph;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scaler = chartTextScaler(context);
    final label = chartLabelStyle(context);
    final apple = isApple(context);
    final colors = _GraphColors(
      line: theme.colorScheme.primary,
      node: theme.colorScheme.primary,
      target: apple
          ? CupertinoColors.systemGreen.resolveFrom(context)
          : Colors.green.shade700,
      silent: theme.colorScheme.onSurfaceVariant,
      text: theme.colorScheme.onSurface,
      halo: apple
          ? CupertinoColors.secondarySystemGroupedBackground.resolveFrom(
              context,
            )
          : theme.colorScheme.surfaceContainerLow,
    );
    final rowHeight = 30 + scaler.scale(label.fontSize ?? 11) * 1.4;
    return ChartSemantics(
      label: describePathGraph(graph),
      child: SizedBox(
        height: rowHeight * graph.levels.length,
        child: CustomPaint(
          size: Size.infinite,
          painter: _PathGraphPainter(
            graph: graph,
            rowHeight: rowHeight,
            colors: colors,
            label: label,
            scaler: scaler,
          ),
        ),
      ),
    );
  }
}

class _GraphColors {
  const _GraphColors({
    required this.line,
    required this.node,
    required this.target,
    required this.silent,
    required this.text,
    required this.halo,
  });

  final Color line;
  final Color node;
  final Color target;
  final Color silent;
  final Color text;
  final Color halo;
}

class _PathGraphPainter extends CustomPainter {
  _PathGraphPainter({
    required this.graph,
    required this.rowHeight,
    required this.colors,
    required this.label,
    required this.scaler,
  });

  final PathGraph graph;
  final double rowHeight;
  final _GraphColors colors;
  final TextStyle label;
  final TextScaler scaler;

  static const _gutter = 28.0;
  static const _radius = 5.0;

  /// Node centres: each hop's routers share the width evenly.
  Offset _at(GraphNode n, Size size) {
    final count = graph.levels[n.level].length;
    final cell = (size.width - _gutter) / count;
    return Offset(_gutter + cell * (n.index + 0.5), n.level * rowHeight + 12);
  }

  @override
  void paint(Canvas canvas, Size size) {
    // Links first, under the nodes; width by share of the hop's flows.
    final most = graph.links.fold(1, (m, l) => math.max(m, l.flows));
    for (final l in graph.links) {
      final a = _at(l.from, size);
      final b = _at(l.to, size);
      final paint = Paint()
        ..color = colors.line.withValues(alpha: 0.55)
        ..strokeWidth = 1.5 + 3.5 * l.flows / most
        ..style = PaintingStyle.stroke
        ..strokeCap = StrokeCap.round;
      if (l.to.level - l.from.level > 1) {
        // Skips a hop where these flows' probes were lost: a curve, so it
        // does not run through that hop's routers.
        final mid = Offset((a.dx + b.dx) / 2 + 18, (a.dy + b.dy) / 2);
        final path = Path()
          ..moveTo(a.dx, a.dy)
          ..quadraticBezierTo(mid.dx, mid.dy, b.dx, b.dy);
        paint.color = colors.line.withValues(alpha: 0.35);
        canvas.drawPath(path, paint);
      } else {
        canvas.drawLine(a, b, paint);
      }
    }

    for (final level in graph.levels) {
      final ttl = level.first.ttl;
      _text(
        canvas,
        '$ttl',
        Offset(0, level.first.level * rowHeight + 12),
        maxWidth: _gutter - 6,
        centerY: true,
        style: label,
      );
      final cell = (size.width - _gutter) / level.length;
      for (final n in level) {
        final c = _at(n, size);
        if (n.address == null) {
          // No reply at this hop: a "*" on a disc of the background, so
          // the lines through it do not hide it.
          canvas.drawCircle(c, _radius + 4, Paint()..color = colors.halo);
          canvas.drawCircle(
            c,
            _radius + 4,
            Paint()
              ..color = colors.silent
              ..style = PaintingStyle.stroke
              ..strokeWidth = 1,
          );
          _text(
            canvas,
            '*',
            c.translate(0, 1.5),
            maxWidth: cell,
            centerX: true,
            centerY: true,
            style: label.copyWith(
              color: colors.silent,
              fontWeight: FontWeight.w700,
              fontSize: (label.fontSize ?? 11) + 3,
            ),
          );
          continue;
        }
        final fill = n.isTarget ? colors.target : colors.node;
        canvas.drawCircle(c, _radius + 1.5, Paint()..color = colors.halo);
        canvas.drawCircle(c, _radius, Paint()..color = fill);
        _text(
          canvas,
          _short(n.address!),
          Offset(c.dx, c.dy + _radius + 3),
          maxWidth: cell - 4,
          centerX: true,
          style: label.copyWith(color: colors.text),
          halo: true,
        );
      }
    }
  }

  void _text(
    Canvas canvas,
    String text,
    Offset at, {
    required double maxWidth,
    required TextStyle style,
    bool centerX = false,
    bool centerY = false,
    bool halo = false,
  }) {
    final tp = TextPainter(
      text: TextSpan(text: text, style: style),
      textDirection: TextDirection.ltr,
      textScaler: scaler,
      maxLines: 1,
      ellipsis: '…',
    )..layout(maxWidth: math.max(0, maxWidth));
    final o = Offset(
      centerX ? at.dx - tp.width / 2 : at.dx,
      centerY ? at.dy - tp.height / 2 : at.dy,
    );
    if (halo) {
      canvas.drawRRect(
        RRect.fromRectAndRadius(
          (o & tp.size).inflate(2),
          const Radius.circular(3),
        ),
        Paint()..color = colors.halo.withValues(alpha: 0.9),
      );
    }
    tp.paint(canvas, o);
  }

  @override
  bool shouldRepaint(_PathGraphPainter old) =>
      old.graph != graph ||
      old.rowHeight != rowHeight ||
      old.label != label ||
      old.scaler != scaler;
}

/// IPv6 addresses are long for a node label: the last two groups, as
/// "…:1:2"; the full address is in the hop list and the description.
String _short(String address) {
  if (!address.contains(':')) return address;
  final groups = address.split(':');
  return groups.length <= 3
      ? address
      : '…:${groups.skip(groups.length - 2).join(':')}';
}
