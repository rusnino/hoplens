# Figures and charts

One rule for numbers on every screen, from the UX review (§7 "Цифры"),
implemented in `app/lib/net/figures.dart` and `app/lib/ui/numbers.dart`.

## Precision

| Value | Shown as |
|---|---|
| under 1 | two decimals: `0.35 ms` (a LAN reply does not read `0.3`) |
| 1 to under 10 | one decimal: `7.5 ms` |
| 10 and above | whole number: `27 ms` |
| zero | `0` |
| missing | `—`, never `— ms` |
| loss | `0%`, `<0.1%`, `4.2%`, `33%` |
| throughput | `8.4 Mbit/s`, `940 Mbit/s`, `1.25 Gbit/s` |

Shared reports (text, image, JSON, History) keep their finer, mtr-style
precision (`reportMs` in `lib/share/report.dart`): they are evidence for a
provider, not a glance.

## Units and digits

- Every figure carries its unit (`Figure` widget): the number in tabular
  figures, the unit smaller and quieter, joined by a no-break space, so
  columns line up and "27 ms" never wraps. Screen readers hear "27 ms".
- Traceroute probes read `11  12  13 ms`, no reply `*`.
- Loss is amber above 1 % and red above 5 % (the path verdict's
  thresholds), and the figure itself is always there — colour is never the
  only signal.
- Ping puts Avg, Loss, Jitter and p95 on the top row, larger; Min, Max,
  StdDev and Sent under them. Two columns at large text.
- Ping's probe log is folded under the chart as **Show log (48)**, so the
  summary and the chart fit one screen. Folded, it still shows the last
  answer that was not a reply ("Last: unreachable from 192.168.1.1 (code
  13)" — why every probe fails) and background stretches. Unfolded, the
  newest 30 probes; Share carries them all.

## Charts

- A Y axis on the right: zero, half and a round top (1, 1.5, 2, 3, 4, 5, 6
  or 8 × 10ⁿ: `60 ms`, `1 Gbit/s`), unit on the top line only
  (`lib/ui/chart_axis.dart`). Labels follow the text size up to 150 %.
- A lost probe is a `×` under the zero line, not a full-height red bar, so
  loss differs from a spike by shape.
- Ping's chart fills from the left and scrolls once 60 probes are on it.
- The same axis is on the latency and throughput charts in shared images
  and History.

## Start and Stop

The main action of every tool is in thumb reach: a full-width button in a
bottom toolbar on iOS, an extended floating action button on Android
(`PrimaryAction` in `lib/ui/adaptive.dart`), also on the target screen's
tabs and in History (Run again).
