import 'package:material_ui/material_ui.dart';

/// What a chart shows, for VoiceOver and TalkBack: charts are drawn, so
/// without this a screen reader skips them.
String describeSeries(
  String what,
  List<double?> values, {
  required String unit,
  String noun = 'sample',
  int digits = 1,
}) {
  if (values.isEmpty) return '$what: no data yet';
  final got = values.whereType<double>().toList();
  final lost = values.length - got.length;
  final parts = <String>[
    '${values.length} ${values.length == 1 ? noun : '${noun}s'}',
  ];
  if (got.isNotEmpty) {
    String f(double v) => v.toStringAsFixed(v < 10 ? digits : 0);
    final lo = got.reduce((a, b) => a < b ? a : b);
    final hi = got.reduce((a, b) => a > b ? a : b);
    parts.add(
      lo == hi
          ? '${f(lo)} $unit'
          : 'from ${f(lo)} to ${f(hi)} $unit, latest ${f(got.last)}',
    );
  }
  if (lost > 0) parts.add('$lost lost');
  return '$what: ${parts.join(', ')}';
}

/// A drawn chart as one image node with [label].
class ChartSemantics extends StatelessWidget {
  const ChartSemantics({super.key, required this.label, required this.child});

  final String label;
  final Widget child;

  @override
  Widget build(BuildContext context) => Semantics(
    container: true,
    image: true,
    label: label,
    child: ExcludeSemantics(child: child),
  );
}
