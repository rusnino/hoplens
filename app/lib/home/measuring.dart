// What is measuring, kept in sight on a tablet (docs/ux/tablet-review.md
// §4): a "Measuring" section in the iPad sidebar and in Android's expanded
// rail, and live cards on Overview when it is a dashboard. On a phone, the
// strip at the top of Overview (LiveStrip) lists the same.

import 'dart:math' as math;

import 'package:cupertino_ui/cupertino_ui.dart';
import 'package:material_ui/material_ui.dart';

import '../ui/adaptive.dart';
import '../ui/chart_semantics.dart';
import '../ui/live.dart';

final _live = LiveMeasurements.instance;

/// "Starting", "Done · 120 probes · …".
String _status(LiveTool t) =>
    t.liveRunning ? t.liveStatus : 'Done · ${t.liveStatus}';

/// The iPad sidebar's Measuring section: a row for each measurement, the
/// one on screen marked; a tap goes to it, a finished one left with Back
/// can be cleared.
class SidebarMeasuring extends StatelessWidget {
  const SidebarMeasuring({super.key});

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: _live,
    builder: (context, _) {
      final tools = _live.listed;
      if (tools.isEmpty) return const SizedBox.shrink();
      final text = CupertinoTheme.of(context).textTheme.textStyle;
      final secondary = CupertinoColors.secondaryLabel.resolveFrom(context);
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(10, 20, 10, 6),
            child: Semantics(
              header: true,
              child: Text(
                'Measuring',
                style: text.copyWith(
                  fontSize: 15,
                  fontWeight: FontWeight.w600,
                  color: secondary,
                ),
              ),
            ),
          ),
          for (final t in tools) _SidebarRow(tool: t),
        ],
      );
    },
  );
}

class _SidebarRow extends StatelessWidget {
  const _SidebarRow({required this.tool});

  final LiveTool tool;

  @override
  Widget build(BuildContext context) {
    final t = tool;
    final shown = _live.isShown(t);
    final text = CupertinoTheme.of(context).textTheme.textStyle;
    final label = CupertinoColors.label.resolveFrom(context);
    final secondary = CupertinoColors.secondaryLabel.resolveFrom(context);
    final tint = CupertinoTheme.of(context).primaryColor;
    final done = !t.liveRunning;
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 1),
      child: Semantics(
        container: true,
        button: true,
        selected: shown,
        label: '${t.liveLabel}, ${_status(t)}',
        excludeSemantics: true,
        onTap: () => _live.open(t),
        child: CupertinoButton(
          padding: EdgeInsets.zero,
          minimumSize: const Size(44, 44),
          onPressed: () => _live.open(t),
          child: DecoratedBox(
            decoration: BoxDecoration(
              color: shown
                  ? CupertinoColors.systemFill.resolveFrom(context)
                  : null,
              borderRadius: BorderRadius.circular(10),
            ),
            child: Padding(
              padding: const EdgeInsets.fromLTRB(10, 8, 6, 8),
              child: Row(
                children: [
                  Icon(
                    done
                        ? CupertinoIcons.checkmark_circle
                        : CupertinoIcons.waveform,
                    size: 20,
                    color: done ? secondary : tint,
                  ),
                  const SizedBox(width: 12),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          t.liveLabel,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: text.copyWith(fontSize: 15, color: label),
                        ),
                        Text(
                          _status(t),
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: text.copyWith(fontSize: 13, color: secondary),
                        ),
                      ],
                    ),
                  ),
                  if (done && _live.isLeft(t))
                    Semantics(
                      button: true,
                      label: 'Clear ${t.liveLabel}',
                      child: CupertinoButton(
                        padding: const EdgeInsets.all(6),
                        minimumSize: const Size(44, 44),
                        onPressed: () => _live.dismiss(t),
                        child: Icon(
                          CupertinoIcons.xmark_circle_fill,
                          size: 18,
                          color: CupertinoColors.tertiaryLabel.resolveFrom(
                            context,
                          ),
                        ),
                      ),
                    ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// Android's expanded rail (a window 1200 wide and up), under the
/// sections: the measurements as navigation-drawer items.
class RailMeasuring extends StatelessWidget {
  const RailMeasuring({super.key, required this.width});

  final double width;

  /// The most rows the rail lists; the rest are on Overview.
  static const shownMax = 6;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: _live,
    builder: (context, _) {
      final tools = _live.listed;
      if (tools.isEmpty) return const SizedBox.shrink();
      final theme = Theme.of(context);
      final scheme = theme.colorScheme;
      return SizedBox(
        width: width,
        child: Padding(
          padding: const EdgeInsets.fromLTRB(12, 16, 12, 8),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Padding(
                padding: const EdgeInsets.fromLTRB(16, 0, 16, 8),
                child: Semantics(
                  header: true,
                  child: Text(
                    'Measuring',
                    style: theme.textTheme.titleSmall?.copyWith(
                      color: scheme.onSurfaceVariant,
                    ),
                  ),
                ),
              ),
              for (final t in tools.take(shownMax))
                ListTile(
                  dense: true,
                  shape: const StadiumBorder(),
                  selected: _live.isShown(t),
                  selectedTileColor: scheme.secondaryContainer,
                  leading: Icon(
                    t.liveRunning ? Icons.sensors : Icons.check_circle_outline,
                  ),
                  title: Text(
                    t.liveLabel,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                  ),
                  subtitle: Text(
                    _status(t),
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                  ),
                  trailing: !t.liveRunning && _live.isLeft(t)
                      ? IconButton(
                          tooltip: 'Clear ${t.liveLabel}',
                          icon: const Icon(Icons.close, size: 18),
                          onPressed: () => _live.dismiss(t),
                        )
                      : null,
                  onTap: () => _live.open(t),
                ),
              if (tools.length > shownMax)
                Padding(
                  padding: const EdgeInsets.fromLTRB(16, 4, 16, 0),
                  child: Text(
                    '${tools.length - shownMax} more on Overview',
                    style: theme.textTheme.bodySmall?.copyWith(
                      color: scheme.onSurfaceVariant,
                    ),
                  ),
                ),
            ],
          ),
        ),
      );
    },
  );
}

/// Overview as a dashboard: a card for each measurement with its status
/// and its latest round trips, Open and Stop (or Clear); and, while none
/// runs, what this place is for.
class MeasuringBoard extends StatelessWidget {
  const MeasuringBoard({super.key});

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: _live,
    builder: (context, _) {
      final tools = _live.listed;
      const footer =
          'What you start keeps measuring when you go elsewhere, and '
          'stays listed here: open it again, stop it, or clear it once '
          'it is done.';
      if (tools.isEmpty) {
        return const AdaptiveSection(
          header: 'Measuring',
          footer: footer,
          children: [
            AdaptiveTile(
              icon: AdaptiveIcon(Icons.sensors, CupertinoIcons.waveform),
              title: 'Nothing is measuring',
              subtitle: 'Start a ping, a trace or a monitor',
            ),
          ],
        );
      }
      return AdaptiveSection(
        header: 'Measuring',
        footer: footer,
        children: [for (final t in tools) _BoardCard(tool: t)],
      );
    },
  );
}

class _BoardCard extends StatelessWidget {
  const _BoardCard({required this.tool});

  final LiveTool tool;

  @override
  Widget build(BuildContext context) {
    final t = tool;
    final apple = isApple(context);
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final secondary = apple
        ? CupertinoColors.secondaryLabel.resolveFrom(context)
        : scheme.onSurfaceVariant;
    final accent = apple
        ? CupertinoTheme.of(context).primaryColor
        : scheme.primary;
    final series = t.liveSeries;
    final titleStyle = apple
        ? CupertinoTheme.of(context).textTheme.textStyle
              .copyWith(fontWeight: FontWeight.w600)
        : theme.textTheme.titleSmall;
    final statusStyle = apple
        ? CupertinoTheme.of(context).textTheme.textStyle
              .copyWith(fontSize: 13, color: secondary)
        : theme.textTheme.bodySmall?.copyWith(color: secondary);
    return Material(
      type: MaterialType.transparency,
      child: InkWell(
        onTap: () => _live.open(t),
        child: Padding(
          padding: const EdgeInsets.fromLTRB(16, 12, 8, 12),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Padding(
                    padding: const EdgeInsets.only(top: 2, right: 12),
                    child: AdaptiveIcon(
                      t.liveRunning
                          ? Icons.sensors
                          : Icons.check_circle_outline,
                      t.liveRunning
                          ? CupertinoIcons.waveform
                          : CupertinoIcons.checkmark_circle,
                      color: t.liveRunning ? accent : secondary,
                    ),
                  ),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(t.liveLabel, style: titleStyle),
                        Text(_status(t), style: statusStyle),
                      ],
                    ),
                  ),
                  if (t.liveRunning)
                    // Read with what it stops: there may be several.
                    Semantics(
                      button: true,
                      label: 'Stop ${t.liveLabel}',
                      onTap: () => _live.stop(t),
                      excludeSemantics: true,
                      child: AdaptiveTextButton(
                        label: 'Stop',
                        onPressed: () => _live.stop(t),
                      ),
                    )
                  else if (_live.isLeft(t))
                    AdaptiveAction(
                      label: 'Clear ${t.liveLabel}',
                      icon: Icons.close,
                      cupertinoIcon: CupertinoIcons.clear,
                      onPressed: () => _live.dismiss(t),
                    ).build(context),
                ],
              ),
              if (series.isNotEmpty) ...[
                const SizedBox(height: 8),
                Padding(
                  padding: const EdgeInsets.only(right: 8),
                  child: LiveSparkline(
                    values: series,
                    unit: t.liveUnit,
                    color: accent,
                    lost: apple
                        ? CupertinoColors.systemRed.resolveFrom(context)
                        : scheme.error,
                    label: t.liveLabel,
                  ),
                ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}

/// The latest values of a measurement as small bars, a lost one as a short
/// red mark at the bottom; read out as a summary.
class LiveSparkline extends StatelessWidget {
  const LiveSparkline({
    super.key,
    required this.values,
    required this.unit,
    required this.color,
    required this.lost,
    required this.label,
    this.height = 36,
    this.slots = 60,
  });

  final List<double?> values;
  final String unit;
  final Color color;
  final Color lost;
  final String label;
  final double height;

  /// Values the width holds; a short run fills from the left.
  final int slots;

  @override
  Widget build(BuildContext context) => ChartSemantics(
    label: describeSeries(
      label,
      values,
      unit: unit,
      noun: unit == 'ms' ? 'round trip' : 'second',
    ),
    child: SizedBox(
      height: height,
      width: double.infinity,
      child: CustomPaint(
        painter: _SparkPainter(
          values: values,
          color: color,
          lost: lost,
          slots: slots,
        ),
      ),
    ),
  );
}

class _SparkPainter extends CustomPainter {
  _SparkPainter({
    required this.values,
    required this.color,
    required this.lost,
    required this.slots,
  });

  final List<double?> values;
  final Color color;
  final Color lost;

  /// Slots on the width: a short run fills from the left.
  final int slots;

  @override
  void paint(Canvas canvas, Size size) {
    final got = values.whereType<double>();
    final top = got.isEmpty ? 1.0 : math.max(1.0, got.reduce(math.max));
    final slot = size.width / slots;
    final bar = math.max(1.0, slot * 0.7);
    final paint = Paint()..color = color;
    final miss = Paint()..color = lost;
    for (var i = 0; i < values.length && i < slots; i++) {
      final v = values[i];
      final x = i * slot;
      if (v == null) {
        canvas.drawRect(Rect.fromLTWH(x, size.height - 3, bar, 3), miss);
        continue;
      }
      final h = math.max(2.0, size.height * v / top);
      canvas.drawRRect(
        RRect.fromRectAndRadius(
          Rect.fromLTWH(x, size.height - h, bar, h),
          const Radius.circular(1),
        ),
        paint,
      );
    }
  }

  @override
  bool shouldRepaint(_SparkPainter old) =>
      old.values.length != values.length ||
      old.slots != slots ||
      old.color != color ||
      !_same(old.values, values);

  static bool _same(List<double?> a, List<double?> b) {
    for (var i = 0; i < a.length; i++) {
      if (a[i] != b[i]) return false;
    }
    return true;
  }
}
