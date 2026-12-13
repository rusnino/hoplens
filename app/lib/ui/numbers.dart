import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoColors;
import 'package:material_ui/material_ui.dart';

import '../net/figures.dart';
import 'adaptive.dart';

export '../net/figures.dart';

/// Ascending, so the important judgement reads at a glance: amber from 1 %
/// (more than ICMP noise), red above 5 % (felt in calls and games) — the
/// same thresholds as the path verdict (lib/net/path_verdict.dart).
Color? lossColor(BuildContext context, double pct) {
  if (pct <= 1) return null;
  final apple = isApple(context);
  if (pct > 5) {
    return apple
        ? CupertinoColors.systemRed.resolveFrom(context)
        : Theme.of(context).colorScheme.error;
  }
  return apple
      ? CupertinoColors.systemOrange.resolveFrom(context)
      : Colors.amber.shade800;
}

/// A figure with its unit: the number in tabular figures, the unit smaller
/// and quieter, as in "27.5 ms" (text "27.5 ms" for screen readers).
class Figure extends StatelessWidget {
  const Figure(this.text, {super.key, this.style, this.color, this.textAlign});

  /// "27.5 ms", "4.2%", "940 Mbit/s" or "—".
  final String text;
  final TextStyle? style;

  /// The number's colour (loss), the unit stays quiet.
  final Color? color;
  final TextAlign? textAlign;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final base = (style ?? DefaultTextStyle.of(context).style).copyWith(
      fontFeatures: const [FontFeature.tabularFigures()],
      color: color,
    );
    final (number, unit) = splitUnit(text);
    final quiet = isApple(context)
        ? CupertinoColors.secondaryLabel.resolveFrom(context)
        : theme.colorScheme.onSurfaceVariant;
    return Text.rich(
      TextSpan(
        text: number,
        style: base,
        children: [
          if (unit.isNotEmpty)
            TextSpan(
              // A no-break space keeps "27.5 ms" on one line.
              text: '\u00a0$unit',
              style: base.copyWith(
                fontSize: (base.fontSize ?? 14) * 0.75,
                color: quiet,
              ),
            ),
        ],
      ),
      textAlign: textAlign,
      semanticsLabel: text,
    );
  }
}
