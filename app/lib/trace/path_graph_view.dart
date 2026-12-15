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
  const PathGraphView({
    super.key,
    required this.graph,
    this.onRouter,
    this.routerMenu,
  });

  final PathGraph graph;

  /// Wraps a router's cell for touch and hold (the hop context menu with
  /// its AS preview): `HopMenu` in the traceroute screen.
  final Widget Function(GraphNode node, Widget cell)? routerMenu;

  /// A router was tapped: its cell, the part of its hop's row it shares
  /// with no other router, is the touch target. Screen readers reach the
  /// same actions from the hop list; the graph is read as one description.
  final void Function(GraphNode node)? onRouter;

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
        child: LayoutBuilder(
          builder: (context, box) {
            final layout = GraphLayout(
              graph,
              Size(box.maxWidth, rowHeight * graph.levels.length),
              rowHeight,
            );
            final paint = CustomPaint(
              size: Size.infinite,
              painter: _PathGraphPainter(
                layout: layout,
                colors: colors,
                label: label,
                scaler: scaler,
              ),
            );
            final menu = routerMenu;
            if (menu != null) {
              // One touch target per router, so touch and hold has a frame
              // to lift; screen readers use the hop list.
              return Stack(
                children: [
                  Positioned.fill(child: paint),
                  for (final level in graph.levels)
                    for (final n in level)
                      if (n.address != null)
                        Positioned.fromRect(
                          rect: layout.cell(n),
                          child: ExcludeSemantics(
                            child: menu(
                              n,
                              GestureDetector(
                                behavior: HitTestBehavior.opaque,
                                excludeFromSemantics: true,
                                onTap: onRouter == null
                                    ? null
                                    : () => onRouter!(n),
                                child: const SizedBox.expand(),
                              ),
                            ),
                          ),
                        ),
                ],
              );
            }
            if (onRouter == null) return paint;
            return GestureDetector(
              behavior: HitTestBehavior.opaque,
              onTapUp: (d) {
                final n = layout.nodeAt(d.localPosition);
                if (n != null && n.address != null) onRouter!(n);
              },
              child: paint,
            );
          },
        ),
      ),
    );
  }
}

/// Where the graph's nodes are: one row per hop ([rowHeight]), a gutter
/// for the TTL on the left, and each hop's width shared evenly by its
/// routers. The painter and taps use the same layout.
class GraphLayout {
  const GraphLayout(this.graph, this.size, this.rowHeight);

  static const gutter = 28.0;

  final PathGraph graph;
  final Size size;
  final double rowHeight;

  double cellWidth(int level) =>
      (size.width - gutter) / graph.levels[level].length;

  Offset center(GraphNode n) => Offset(
    gutter + cellWidth(n.level) * (n.index + 0.5),
    n.level * rowHeight + 12,
  );

  /// The part of its hop's row a node shares with no other: its touch
  /// target.
  Rect cell(GraphNode n) => Rect.fromLTWH(
    gutter + cellWidth(n.level) * n.index,
    n.level * rowHeight,
    cellWidth(n.level),
    rowHeight,
  );

  /// The node whose cell holds [p], or null (the TTL gutter, outside).
  GraphNode? nodeAt(Offset p) {
    if (p.dx < gutter || p.dy < 0) return null;
    final level = p.dy ~/ rowHeight;
    if (level >= graph.levels.length) return null;
    final nodes = graph.levels[level];
    final index = (p.dx - gutter) ~/ cellWidth(level);
    return index < nodes.length ? nodes[index] : null;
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
    required this.layout,
    required this.colors,
    required this.label,
    required this.scaler,
  });

  final GraphLayout layout;
  final _GraphColors colors;
  final TextStyle label;
  final TextScaler scaler;

  static const _gutter = GraphLayout.gutter;
  static const _radius = 5.0;

  PathGraph get graph => layout.graph;
  double get rowHeight => layout.rowHeight;

  Offset _at(GraphNode n, Size size) => layout.center(n);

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
      final cell = layout.cellWidth(level.first.level);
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
      old.layout.size != layout.size ||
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
