// One rule for figures on every screen (docs/ux/ux-review.md §7): under
// 10 one decimal, from 10 whole numbers, under 1 two decimals (so 0.35 ms
// on a LAN does not read "0.3"), "—" for a missing value and never "— ms".
// Shared reports keep their own, finer precision (lib/share/report.dart).

/// 0.35 · 7.5 · 27 · "—".
String formatFigure(double? v) {
  if (v == null || v.isNaN) return '—';
  if (v == 0) return '0';
  final a = v.abs();
  return v.toStringAsFixed(
    a < 1 && a > 0
        ? 2
        : a < 10
        ? 1
        : 0,
  );
}

/// Milliseconds with the unit: "7.5 ms", or "—".
String msText(double? v) => v == null ? '—' : '${formatFigure(v)} ms';

/// Loss: "0%", "<0.1%", "4.2%", "33%".
String lossText(double pct) {
  if (pct <= 0) return '0%';
  if (pct < 0.1) return '<0.1%';
  return '${pct.toStringAsFixed(pct < 10 ? 1 : 0)}%';
}

/// Throughput: "940 Mbit/s", "8.4 Mbit/s", "1.25 Gbit/s".
String mbpsText(double v) => v >= 1000
    ? '${(v / 1000).toStringAsFixed(2)} Gbit/s'
    : '${formatFigure(v)} Mbit/s';

/// Splits "7.5 ms" into the number and the unit for [Figure].
(String, String) splitUnit(String text) {
  final i = text.lastIndexOf(' ');
  if (i <= 0 || text.endsWith('%')) return (text, '');
  return (text.substring(0, i), text.substring(i + 1));
}
