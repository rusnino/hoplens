import 'package:cupertino_ui/cupertino_ui.dart'
    show CupertinoColors, CupertinoIcons;
import 'package:material_ui/material_ui.dart';

import '../share/report.dart';
import '../share/share_report.dart';
import '../ui/adaptive.dart';
import 'compare.dart';
import 'history_store.dart';

/// Two runs of the same tool and target side by side: what changed, row by
/// row, the later run's value marked better, worse or different.
class CompareScreen extends StatelessWidget {
  const CompareScreen({
    super.key,
    required this.earlier,
    required this.later,
    this.earlierEntry,
    this.laterEntry,
    this.appVersion,
  });

  final Report earlier;
  final Report later;

  /// The app's version for the shared comparison; tests leave it out and
  /// get the later run's.
  final String? appVersion;
  final HistoryEntry? earlierEntry;
  final HistoryEntry? laterEntry;

  @override
  Widget build(BuildContext context) {
    final c = compareRuns(earlier, later);
    return AdaptivePage(
      title: 'Compare',
      actions: [
        shareAction(
          context,
          enabled: c != null,
          report: () => comparisonReport(
            earlier,
            later,
            c!,
            appVersion: appVersion ?? later.appVersion,
          ),
        ),
      ],
      children: [
        Text(
          '${earlier.title} · ${earlier.target}',
          style: Theme.of(context).textTheme.titleMedium,
        ),
        const SizedBox(height: 8),
        if (c == null)
          const Text('These results cannot be compared.')
        else ...[
          StatusLine(text: c.headline),
          _Heading(earlier: earlier, later: later),
          for (final s in c.sections) _Section(section: s),
        ],
      ],
    );
  }
}

// Labels are short ("Hop 3", "Avg"); values hold addresses, so they get
// the room: "198.51.100.41" and its mark stay on one line.
const _labelFlex = 4;
const _valueFlex = 9;

String _when(Report r) {
  String two(int v) => v.toString().padLeft(2, '0');
  final t = r.time;
  return '${t.year}-${two(t.month)}-${two(t.day)} ${two(t.hour)}:${two(t.minute)}';
}

/// Column titles: when each run was, and on which network.
class _Heading extends StatelessWidget {
  const _Heading({required this.earlier, required this.later});

  final Report earlier;
  final Report later;

  @override
  Widget build(BuildContext context) {
    final style = Theme.of(context).textTheme.labelMedium;
    Widget column(String which, Report r) => Expanded(
      flex: _valueFlex,
      child: Text(
        [which, _when(r), ?r.network?.short].join('\n'),
        style: style,
      ),
    );
    return Padding(
      padding: const EdgeInsets.fromLTRB(12, 4, 12, 8),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          const Spacer(flex: _labelFlex),
          column('Earlier', earlier),
          const SizedBox(width: 8),
          column('Later', later),
        ],
      ),
    );
  }
}

class _Section extends StatelessWidget {
  const _Section({required this.section});

  final CompareSection section;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Padding(
      padding: const EdgeInsets.only(bottom: 12),
      child: AdaptiveCard(
        child: Padding(
          padding: const EdgeInsets.fromLTRB(12, 10, 12, 10),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Text(section.title, style: theme.textTheme.titleSmall),
              const SizedBox(height: 6),
              for (final r in section.rows) _Row(row: r),
              if (section.note != null) ...[
                const SizedBox(height: 6),
                Text(
                  section.note!,
                  style: theme.textTheme.bodySmall?.copyWith(
                    color: theme.colorScheme.onSurfaceVariant,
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

/// The mark on the later value: a coloured icon with a word for screen
/// readers, the value itself in bold, so colour is never the only sign.
(IconData, String, Color)? _mark(BuildContext context, Change c) {
  final apple = isApple(context);
  final scheme = Theme.of(context).colorScheme;
  final green = apple
      ? CupertinoColors.systemGreen.resolveFrom(context)
      : Colors.green.shade700;
  final red = apple
      ? CupertinoColors.systemRed.resolveFrom(context)
      : scheme.error;
  final amber = apple
      ? CupertinoColors.systemOrange.resolveFrom(context)
      : Colors.amber.shade800;
  return switch (c) {
    Change.same => null,
    Change.better => (
      apple ? CupertinoIcons.arrow_down_circle_fill : Icons.trending_down,
      changeWord(c),
      green,
    ),
    Change.worse => (
      apple ? CupertinoIcons.arrow_up_circle_fill : Icons.trending_up,
      changeWord(c),
      red,
    ),
    Change.differs => (
      apple ? CupertinoIcons.arrow_right_arrow_left : Icons.swap_horiz,
      changeWord(c),
      amber,
    ),
    Change.added => (
      apple ? CupertinoIcons.plus_circle_fill : Icons.add_circle,
      changeWord(c),
      amber,
    ),
    Change.gone => (
      apple ? CupertinoIcons.minus_circle_fill : Icons.remove_circle,
      changeWord(c),
      amber,
    ),
  };
}

class _Row extends StatelessWidget {
  const _Row({required this.row});

  final CompareRow row;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final mark = _mark(context, row.change);
    final body = theme.textTheme.bodyMedium?.copyWith(
      fontFeatures: const [FontFeature.tabularFigures()],
    );
    final later = Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Flexible(
          // Changed: bold in the text colour (readable on any background),
          // the colour on the icon.
          child: Text(
            row.later,
            style: mark == null
                ? body
                : body?.copyWith(fontWeight: FontWeight.w600),
          ),
        ),
        if (mark != null) ...[
          const SizedBox(width: 3),
          Icon(mark.$1, size: 15, color: mark.$3, semanticLabel: mark.$2),
        ],
      ],
    );
    final label = Text(row.label, style: theme.textTheme.bodySmall);
    final earlier = Text(row.earlier, style: body);
    // One row read as one sentence: "Avg, 12 ms, 18 ms, worse".
    return MergeSemantics(
      child: Padding(
        padding: const EdgeInsets.symmetric(vertical: 4),
        child: largeText(context)
            ? Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  label,
                  Wrap(
                    spacing: 8,
                    crossAxisAlignment: WrapCrossAlignment.center,
                    children: [earlier, const Text('→'), later],
                  ),
                ],
              )
            : Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Expanded(flex: _labelFlex, child: label),
                  Expanded(flex: _valueFlex, child: earlier),
                  const SizedBox(width: 8),
                  Expanded(flex: _valueFlex, child: later),
                ],
              ),
      ),
    );
  }
}
