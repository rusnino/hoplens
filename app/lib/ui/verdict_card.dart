import 'package:cupertino_ui/cupertino_ui.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../net/path_verdict.dart';
import 'adaptive.dart';

/// iOS: a notification haptic as a finished run's verdict appears — success
/// when all is well, warning or error for the worst of [severities]. Notes
/// and unfinished runs stay silent, and so does Android (Material keeps
/// haptics to direct touch).
void verdictHaptic(BuildContext context, Iterable<Severity> severities) {
  if (!isApple(context)) return;
  final all = severities.toSet();
  if (all.contains(Severity.problem)) {
    HapticFeedback.errorNotification();
  } else if (all.contains(Severity.warning)) {
    HapticFeedback.warningNotification();
  } else if (all.contains(Severity.good)) {
    HapticFeedback.successNotification();
  }
}

/// A verdict in a sentence: the path above the hops, the connection in
/// Network info.
class VerdictCard extends StatelessWidget {
  const VerdictCard(this.verdict, {super.key});

  final PathVerdict verdict;

  @override
  Widget build(BuildContext context) {
    if (verdict.severity == Severity.measuring) return const SizedBox.shrink();
    final theme = Theme.of(context);
    final apple = isApple(context);
    final kind = switch (verdict.severity) {
      Severity.good => 'Good',
      Severity.warning => 'Warning',
      Severity.info => 'Note',
      _ => 'Problem',
    };
    final (IconData icon, Color color) = switch (verdict.severity) {
      Severity.good => (
        apple ? CupertinoIcons.check_mark_circled_solid : Icons.check_circle,
        apple
            ? CupertinoColors.systemGreen.resolveFrom(context)
            : Colors.green.shade700,
      ),
      Severity.warning => (
        apple ? CupertinoIcons.exclamationmark_triangle_fill : Icons.warning,
        apple
            ? CupertinoColors.systemOrange.resolveFrom(context)
            : Colors.amber.shade800,
      ),
      Severity.info => (
        apple ? CupertinoIcons.info_circle_fill : Icons.info,
        theme.colorScheme.primary,
      ),
      _ => (
        apple ? CupertinoIcons.exclamationmark_circle_fill : Icons.error,
        apple
            ? CupertinoColors.systemRed.resolveFrom(context)
            : theme.colorScheme.error,
      ),
    };
    // Read as one: "Warning. Loss at the target …", not three fragments.
    return MergeSemantics(
      child: AdaptiveCard(
        margin: const EdgeInsets.only(bottom: 10),
        child: Padding(
          padding: const EdgeInsets.all(12),
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Icon(icon, color: color, size: 22, semanticLabel: kind),
              const SizedBox(width: 10),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(verdict.headline, style: theme.textTheme.titleSmall),
                    if (verdict.detail != null)
                      Padding(
                        padding: const EdgeInsets.only(top: 2),
                        child: Text(
                          verdict.detail!,
                          style: theme.textTheme.bodySmall?.copyWith(
                            color: theme.colorScheme.onSurfaceVariant,
                          ),
                        ),
                      ),
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
