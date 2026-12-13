/// Reads a path like an engineer reads mtr: loss counts only if it reaches
/// the target, and a hop that drops some replies while later hops don't is
/// rate-limiting the ICMP it sends to us, not dropping our traffic.
/// See docs/monitor.md, "Verdict".
library;

import 'dart:math' as math;

/// One hop as the verdict needs it.
typedef VerdictHop = ({int ttl, int sent, int lost, double? avgMs});

/// How a hop's own loss reads.
enum HopLoss {
  /// No loss, or the hop never answers at all.
  none,

  /// Loss that stops here: the router limits its ICMP replies.
  limited,

  /// Loss that carries on to the target.
  real,
}

enum Severity {
  measuring,
  good,
  warning,
  problem,

  /// Worth knowing, neither good nor bad (no IPv6, an IPv6-only network).
  info,
}

class PathVerdict {
  const PathVerdict({
    required this.severity,
    required this.headline,
    this.detail,
    this.hops = const {},
  });

  final Severity severity;
  final String headline;
  final String? detail;

  /// By TTL; hops not listed read as [HopLoss.none].
  final Map<int, HopLoss> hops;

  HopLoss of(int ttl) => hops[ttl] ?? HopLoss.none;

  Map<String, Object?> toJson() => {
    'severity': severity.name,
    'headline': headline,
    if (detail != null) 'detail': detail,
    'rate_limited_hops': [
      for (final e in hops.entries)
        if (e.value == HopLoss.limited) e.key,
    ],
  };
}

/// Loss below this at the target is noise.
const _noisePct = 1.0;

/// Above this it is a problem rather than a warning.
const _problemPct = 5.0;

/// A rise in the latency floor of at least this much, and this share of the
/// target's latency, is worth naming.
const _riseMs = 30.0;
const _riseShare = 0.4;

/// Judges [hops] (any order) given the target's TTL, null if it never
/// answered. Below [reliable] probes at the target, loss figures are only
/// hints (a traceroute sends 3 per hop). [name] describes a hop in text.
PathVerdict judgePath(
  List<VerdictHop> hops, {
  required int? targetTtl,
  int reliable = 10,
  String Function(int ttl)? name,
}) {
  final sorted = [...hops]..sort((a, b) => a.ttl.compareTo(b.ttl));
  String hop(int ttl) => name == null ? 'hop $ttl' : 'hop $ttl (${name(ttl)})';
  double pct(VerdictHop h) => h.sent == 0 ? 0 : h.lost * 100 / h.sent;
  bool answers(VerdictHop h) => h.lost < h.sent;

  if (sorted.isEmpty) {
    return const PathVerdict(
      severity: Severity.measuring,
      headline: 'Measuring…',
    );
  }
  final target = sorted.where((h) => h.ttl == targetTtl).firstOrNull;
  if (target == null) {
    final last = sorted.where(answers).lastOrNull;
    return PathVerdict(
      severity: Severity.problem,
      headline: 'The target does not answer.',
      detail: last == null
          ? 'No hop answered either: this network may block ICMP.'
          : 'The last hop that answers is ${hop(last.ttl)}. The target, or '
                'a firewall in front of it, may drop ICMP; a port scan can '
                'still reach its services.',
    );
  }
  if (target.sent == 0) {
    return const PathVerdict(
      severity: Severity.measuring,
      headline: 'Measuring…',
    );
  }

  final before = [
    for (final h in sorted)
      if (h.ttl < target.ttl && answers(h)) h,
  ];
  final targetLoss = pct(target);
  final enough = target.sent >= reliable;
  final realLoss = enough ? targetLoss >= _noisePct : target.lost > 0;

  // Where real loss starts: the first hop from which every answering hop
  // up to the target loses at least half as much as the target.
  var start = target.ttl;
  if (realLoss) {
    for (final h in before.reversed) {
      if (pct(h) >= targetLoss / 2) {
        start = h.ttl;
      } else {
        break;
      }
    }
  }
  final classes = <int, HopLoss>{
    for (final h in before)
      if (h.lost > 0)
        h.ttl: realLoss && h.ttl >= start ? HopLoss.real : HopLoss.limited,
    if (realLoss) target.ttl: HopLoss.real,
  };
  final limited = [
    for (final e in classes.entries)
      if (e.value == HopLoss.limited) e.key,
  ];
  String hopList(List<int> ttls) => ttls.length == 1
      ? 'Hop ${ttls.single}'
      : 'Hops ${ttls.take(ttls.length - 1).join(', ')} and ${ttls.last}';

  final rise = _latencyRise([...before, target], targetMs: target.avgMs);
  final riseText = rise == null
      ? null
      : 'Most of the delay is added at ${hop(rise.ttl)}: '
            '+${rise.ms.toStringAsFixed(0)} ms, often a long link.';
  final avg = target.avgMs == null
      ? ''
      : ', ${target.avgMs!.toStringAsFixed(target.avgMs! < 10 ? 1 : 0)} ms';

  if (!realLoss) {
    return PathVerdict(
      severity: Severity.good,
      headline: 'No loss to the target$avg.',
      detail: [
        if (limited.length == 1)
          '${hopList(limited)} drops some replies, but nothing is lost on '
              'the way to the target: it only limits the ICMP it sends.'
        else if (limited.isNotEmpty)
          '${hopList(limited)} drop some replies, but nothing is lost on the '
              'way to the target: they only limit the ICMP they send.',
        ?riseText,
      ].join(' ').emptyToNull,
      hops: classes,
    );
  }
  if (!enough) {
    return PathVerdict(
      severity: Severity.warning,
      headline: 'Some probes to the target went unanswered.',
      detail: [
        'A few probes per hop cannot tell loss from ICMP rate limiting; the '
            'path monitor measures it.',
        ?riseText,
      ].join(' '),
      hops: classes,
    );
  }
  final startText = start == target.ttl
      ? 'Earlier hops lose nothing: it is at the target or on the last link.'
      : 'It starts at ${hop(start)}.';
  return PathVerdict(
    severity: targetLoss > _problemPct ? Severity.problem : Severity.warning,
    headline: '${targetLoss.toStringAsFixed(1)}% loss reaches the target.',
    detail: [
      startText,
      if (limited.isNotEmpty)
        'Loss at ${hopList(limited).toLowerCase()} before it is only ICMP '
            'rate limiting.',
      ?riseText,
    ].join(' '),
    hops: classes,
  );
}

/// Where the latency floor (the lowest average from a hop onwards; slow
/// ICMP from a busy router cannot lower it) steps up the most.
({int ttl, double ms})? _latencyRise(
  List<VerdictHop> hops, {
  required double? targetMs,
}) {
  final timed = [
    for (final h in hops)
      if (h.avgMs != null) h,
  ];
  if (targetMs == null || timed.length < 2) return null;
  final floors = List<double>.filled(timed.length, 0);
  var low = double.infinity;
  for (var i = timed.length - 1; i >= 0; i--) {
    low = math.min(low, timed[i].avgMs!);
    floors[i] = low;
  }
  ({int ttl, double ms})? best;
  for (var i = 1; i < timed.length; i++) {
    final step = floors[i] - floors[i - 1];
    if (best == null || step > best.ms) best = (ttl: timed[i].ttl, ms: step);
  }
  if (best == null || best.ms < _riseMs || best.ms < targetMs * _riseShare) {
    return null;
  }
  return best;
}

extension on String {
  String? get emptyToNull => isEmpty ? null : this;
}
