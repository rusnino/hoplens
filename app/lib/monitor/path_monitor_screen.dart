import 'dart:async';
import 'dart:convert';
import 'dart:math' as math;

import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoIcons;
import 'package:material_ui/material_ui.dart';

import '../history/history_store.dart';
import '../net/local_network.dart';
import '../net/net_engine.dart';
import '../net/path_verdict.dart';
import '../share/hops.dart';
import '../share/report.dart';
import '../share/share_report.dart';
import '../target/target_screen.dart';
import '../ui/chart_semantics.dart';
import '../ui/adaptive.dart';
import '../ui/keep_awake.dart';
import '../ui/verdict_card.dart';

/// Continuous per-hop latency and loss, PingPlotter-style. Each round probes
/// every hop once (in parallel, in Rust); this screen only paces the rounds.
class PathMonitorScreen extends StatefulWidget {
  const PathMonitorScreen({
    super.key,
    required this.engine,
    this.initialHost = '1.1.1.1',
    this.initialSnapshot,
    this.autoStart = false,
  });

  final NetEngine engine;
  final String initialHost;

  /// Pre-filled state (used for screenshots).
  final MonitorSnapshot? initialSnapshot;

  /// Start monitoring as soon as the screen opens (target screen).
  final bool autoStart;

  @override
  State<PathMonitorScreen> createState() => _PathMonitorScreenState();
}

class _PathMonitorScreenState extends State<PathMonitorScreen>
    with KeepsScreenOn {
  static const _intervals = [1, 2, 5];

  late final TextEditingController _host = TextEditingController(
    text: widget.initialHost,
  );
  int _intervalSec = 1;
  MonitorSession? _session;
  late MonitorSnapshot? _snap = widget.initialSnapshot;
  String? _target;
  String? _error;
  bool _running = false;
  int _run = 0;

  final Map<String, HopInfo> _info = {};
  final Set<String> _asked = {};

  final List<AwayStretch> _away = [];
  int _roundsAtLeave = 0;
  late final BackgroundWatch _background = BackgroundWatch(
    onLeave: () => _roundsAtLeave = _snap?.rounds ?? 0,
    onReturn: _returned,
  );

  @override
  void initState() {
    super.initState();
    _background; // starts watching
    _snap?.hops.forEach(_enrich);
    if (widget.autoStart && _snap == null) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _start();
      });
    }
  }

  @override
  void dispose() {
    // Leaving the screen ends the session: keep what it measured.
    if (_running && (_snap?.rounds ?? 0) > 0) saveToHistory(_report());
    _run++;
    _session?.dispose();
    _background.dispose();
    _host.dispose();
    super.dispose();
  }

  void _returned(DateTime left, Duration away) {
    if (!_running || !mounted) return;
    final rounds = _snap?.rounds ?? 0;
    setState(() {
      _away.add((
        left: left,
        away: away,
        after: _roundsAtLeave,
        during: rounds - _roundsAtLeave,
      ));
      if (_away.length > 20) _away.removeAt(0);
    });
  }

  void _enrich(MonitorHop hop) {
    final ip = hop.address;
    if (ip == null || !_asked.add(ip)) return;
    widget.engine.hopInfo(ip).then((info) {
      if (mounted) setState(() => _info[ip] = info);
    });
  }

  Future<void> _start() async {
    FocusManager.instance.primaryFocus?.unfocus();
    final run = ++_run;
    _session?.dispose();
    _session = null;
    setState(() {
      _running = true;
      _error = null;
      _snap = null;
      _away.clear();
    });
    try {
      final ip = await widget.engine.resolve(_host.text);
      if (!mounted || run != _run) return;
      await explainLocalNetworkOnce(context, ip);
      if (!mounted || run != _run) return;
      final session = widget.engine.openMonitor(ip);
      setState(() {
        _target = ip;
        _session = session;
      });
      keepScreenOn(true);
      while (mounted && run == _run) {
        final started = DateTime.now();
        final snap = await session.round();
        if (!mounted || run != _run) return;
        setState(() => _snap = snap);
        snap.hops.forEach(_enrich);
        final wait =
            Duration(seconds: _intervalSec) -
            DateTime.now().difference(started);
        if (wait > Duration.zero) await Future<void>.delayed(wait);
      }
    } catch (e) {
      if (!mounted || run != _run) return;
      keepScreenOn(false);
      setState(() {
        _running = false;
        _error = errorText(e);
      });
    }
  }

  void _stop() {
    _run++;
    keepScreenOn(false);
    if ((_snap?.rounds ?? 0) > 0) saveToHistory(_report());
    setState(() => _running = false);
  }

  Report _report() => monitorReport(
    host: _host.text.trim(),
    address: _target,
    snap: _snap!,
    info: _info,
    intervalSec: _intervalSec,
    away: _away,
    sessionJson: _session?.exportJson(),
    appVersion: widget.engine.appVersion,
  );

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final snap = _snap;
    final verdict = snap == null ? null : monitorVerdict(snap, _info);
    final hops = snap?.hops ?? const <MonitorHop>[];
    // One latency scale for all sparklines, so hops compare at a glance.
    final scaleMs = math.max(
      5.0,
      hops
          .expand((h) => h.historyMs.whereType<double>())
          .fold<double>(0, math.max),
    );

    final embedded = EmbeddedPage.of(context);
    return AdaptivePage(
      title: 'Path monitor',
      actions: [shareAction(context, enabled: snap != null, report: _report)],
      primary: _running
          ? PrimaryAction(
              label: 'Stop',
              icon: Icons.stop,
              cupertinoIcon: CupertinoIcons.stop_fill,
              onPressed: _stop,
              stop: true,
            )
          : PrimaryAction(
              label: 'Start',
              icon: Icons.play_arrow,
              cupertinoIcon: CupertinoIcons.play_fill,
              onPressed: _start,
            ),
      children: [
        if (!embedded) ...[
          AdaptiveTextField(
            controller: _host,
            enabled: !_running,
            label: 'Host or IP address',
            onSubmitted: (_) => _running ? null : _start(),
          ),
          const SizedBox(height: 12),
        ],
        AdaptiveSegmented<int>(
          segments: {for (final s in _intervals) s: 'Every ${s}s'},
          selected: _intervalSec,
          onChanged: (v) => setState(() => _intervalSec = v),
        ),
        const SizedBox(height: 12),
        if (_error != null) ErrorNotice(_error!),
        if (snap != null) _StatusLine(snap: snap, target: _target),
        if (verdict != null) VerdictCard(verdict),
        for (final a in _away.reversed.take(3))
          Padding(
            padding: const EdgeInsets.only(bottom: 6),
            child: Text(
              awayLine(a, unit: 'round'),
              style: theme.textTheme.bodySmall?.copyWith(
                color: theme.colorScheme.onSurfaceVariant,
                fontStyle: FontStyle.italic,
              ),
            ),
          ),
        if (_running && snap == null)
          const Padding(
            padding: EdgeInsets.all(24),
            child: Center(child: AdaptiveSpinner(size: 28)),
          ),
        for (final h in hops)
          _HopRow(
            hop: h,
            info: h.address == null ? null : _info[h.address!],
            isTarget: h.ttl == snap?.targetTtl,
            scaleMs: scaleMs,
            limited: verdict?.of(h.ttl) == HopLoss.limited,
            gaps: [for (final a in _away) (snap?.rounds ?? 0) - awayMark(a)],
            onTap: h.address == null
                ? null
                : () => showHopActions(
                    context,
                    engine: widget.engine,
                    ttl: h.ttl,
                    ip: h.address!,
                    info: _info[h.address!],
                  ),
          ),
        if (snap != null && snap.events.isNotEmpty) ...[
          const SizedBox(height: 8),
          Text('Route events', style: theme.textTheme.titleSmall),
          for (final e in snap.events.reversed.take(10))
            Padding(
              padding: const EdgeInsets.only(top: 4),
              child: Text(
                'Round ${e.round} · ${e.text}',
                style: theme.textTheme.bodySmall,
              ),
            ),
        ],
        if (snap != null) ...[
          const SizedBox(height: 16),
          Text(
            'Bars: last ${hops.isEmpty ? 0 : hops.first.historyMs.length} '
            'rounds, shared scale up to ${scaleMs.toStringAsFixed(0)} ms; '
            'red = lost. Runs while this screen is open.',
            style: theme.textTheme.bodySmall?.copyWith(
              color: theme.colorScheme.onSurfaceVariant,
            ),
          ),
        ],
      ],
    );
  }
}

class _StatusLine extends StatelessWidget {
  const _StatusLine({required this.snap, required this.target});

  final MonitorSnapshot snap;
  final String? target;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final reached = snap.targetTtl != null;
    final targetHop = reached
        ? snap.hops.where((h) => h.ttl == snap.targetTtl).firstOrNull
        : null;
    final parts = [
      'Round ${snap.rounds}',
      '${snap.hops.length} hops',
      if (targetHop != null)
        'target loss ${targetHop.lossPct.toStringAsFixed(1)}%'
      else
        'target not answering',
    ];
    return Padding(
      padding: const EdgeInsets.only(bottom: 8),
      child: Text(
        parts.join(' · '),
        style: theme.textTheme.labelLarge?.copyWith(
          color: reached ? null : theme.colorScheme.error,
        ),
      ),
    );
  }
}

String _ms(double? v) => v == null ? '—' : v.toStringAsFixed(v < 10 ? 1 : 0);

class _HopRow extends StatelessWidget {
  const _HopRow({
    required this.hop,
    required this.info,
    required this.isTarget,
    required this.scaleMs,
    this.limited = false,
    this.gaps = const [],
    this.onTap,
  });

  /// The hop's loss is only ICMP rate limiting (see [judgePath]).
  final bool limited;

  final MonitorHop hop;
  final HopInfo? info;
  final bool isTarget;
  final double scaleMs;

  /// Stretches in the background: how many rounds came after each.
  final List<int> gaps;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final loss = hop.lossPct;
    // A hop that never answers is not losing anything we send through it.
    final silent = hop.received == 0;
    final muted = limited || silent;
    final lossColor = loss == 0 || muted
        ? scheme.onSurfaceVariant
        : loss < 10
        ? Colors.amber.shade800
        : scheme.error;
    final asn = info?.asn;
    final subtitle = [
      if (info?.hostname != null) info!.hostname!,
      if (asn != null)
        'AS${asn.asn}${asn.asName == null ? '' : ' ${asn.asName}'}',
    ].join(' · ');

    return AdaptiveCard(
      margin: const EdgeInsets.only(bottom: 6),
      highlight: isTarget,
      child: InkWell(
        onTap: onTap,
        borderRadius: BorderRadius.circular(12),
        child: Padding(
          padding: const EdgeInsets.fromLTRB(10, 8, 12, 8),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  SizedBox(
                    width: 26,
                    child: Text(
                      '${hop.ttl}',
                      style: theme.textTheme.labelLarge?.copyWith(
                        color: scheme.onSurfaceVariant,
                      ),
                    ),
                  ),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text.rich(
                          TextSpan(
                            text: hop.address ?? 'no reply',
                            children: [
                              // Other responders seen at this TTL: load
                              // balancing or a route change.
                              if (hop.addressCount > 1)
                                TextSpan(
                                  text: '  +${hop.addressCount - 1}',
                                  style: theme.textTheme.labelMedium?.copyWith(
                                    color: scheme.tertiary,
                                  ),
                                ),
                            ],
                          ),
                          style: theme.textTheme.bodyLarge?.copyWith(
                            fontStyle: hop.address == null
                                ? FontStyle.italic
                                : null,
                          ),
                        ),
                        if (subtitle.isNotEmpty)
                          Text(
                            subtitle,
                            style: theme.textTheme.bodySmall?.copyWith(
                              color: scheme.secondary,
                            ),
                            overflow: TextOverflow.ellipsis,
                          ),
                      ],
                    ),
                  ),
                  const SizedBox(width: 8),
                  Column(
                    crossAxisAlignment: CrossAxisAlignment.end,
                    children: [
                      Text(
                        '${_ms(hop.avgMs)} ms',
                        style: theme.textTheme.titleSmall,
                      ),
                      Text(
                        silent
                            ? 'silent'
                            : '${loss.toStringAsFixed(loss == 0 || loss >= 10 ? 0 : 1)}% loss',
                        style: theme.textTheme.bodySmall?.copyWith(
                          color: lossColor,
                        ),
                      ),
                      if (limited)
                        Text(
                          'ICMP limit',
                          style: theme.textTheme.labelSmall?.copyWith(
                            color: scheme.onSurfaceVariant,
                          ),
                        ),
                    ],
                  ),
                ],
              ),
              const SizedBox(height: 6),
              Padding(
                padding: const EdgeInsets.only(left: 26),
                child: SizedBox(
                  height: 28,
                  width: double.infinity,
                  child: ChartSemantics(
                    label: describeSeries(
                      'Hop ${hop.ttl} history',
                      hop.historyMs,
                      unit: 'ms',
                      noun: 'round',
                    ),
                    child: CustomPaint(
                      painter: _Sparkline(
                        samples: hop.historyMs,
                        scaleMs: scaleMs,
                        gaps: gaps,
                        bar: scheme.primary,
                        lost: muted
                            ? scheme.onSurfaceVariant.withValues(alpha: 0.5)
                            : scheme.error,
                        gap: scheme.onSurfaceVariant,
                      ),
                    ),
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// Fixed 60-slot bar chart, newest on the right; lost samples in red.
class _Sparkline extends CustomPainter {
  _Sparkline({
    required this.samples,
    required this.scaleMs,
    this.gaps = const [],
    required this.bar,
    required this.lost,
    required this.gap,
  });

  final List<double?> samples;
  final double scaleMs;
  final List<int> gaps;
  final Color bar;
  final Color lost;
  final Color gap;

  static const _slots = 60;

  @override
  void paint(Canvas canvas, Size size) {
    final slot = size.width / _slots;
    final start = _slots - samples.length;
    final ok = Paint()..color = bar;
    final miss = Paint()..color = lost.withValues(alpha: 0.7);
    for (var i = 0; i < samples.length; i++) {
      final v = samples[i];
      final x = (start + i) * slot;
      final h = v == null
          ? size.height
          : math.max(1.5, size.height * math.min(1, v / scaleMs));
      canvas.drawRect(
        Rect.fromLTWH(x + slot * 0.12, size.height - h, slot * 0.76, h),
        v == null ? miss : ok,
      );
    }
    // A dashed line where the app was in the background.
    final dash = Paint()
      ..color = gap
      ..strokeWidth = 1.5;
    for (final after in gaps) {
      if (after > samples.length) continue;
      final x = (start + samples.length - after) * slot;
      for (var y = 0.0; y < size.height; y += 6) {
        canvas.drawLine(
          Offset(x, y),
          Offset(x, math.min(size.height, y + 3)),
          dash,
        );
      }
    }
  }

  @override
  bool shouldRepaint(_Sparkline old) => true;
}

/// An mtr-style report of a monitor session; the JSON file also holds the
/// whole session ([sessionJson], from the Rust core's export).
Report monitorReport({
  required String host,
  required String? address,
  required MonitorSnapshot snap,
  required Map<String, HopInfo> info,
  required int intervalSec,
  List<AwayStretch> away = const [],
  String? sessionJson,
  required String appVersion,
  DateTime? time,
}) {
  final hops = snap.hops;
  final targetHop = hops.where((h) => h.ttl == snap.targetTtl).firstOrNull;
  final verdict = monitorVerdict(snap, info);
  final judged = verdict.severity != Severity.measuring;
  return Report(
    tool: 'monitor',
    title: 'Path monitor',
    target: host,
    appVersion: appVersion,
    time: time,
    summary: judged
        ? '${verdict.headline} · ${snap.rounds} rounds'
        : '${snap.rounds} rounds',
    facts: [
      if (address != null) ('Address', address),
      ('Rounds', '${snap.rounds}, every $intervalSec s'),
      if (judged) ('Verdict', verdict.headline),
      (
        'Target',
        targetHop == null
            ? 'not answering'
            : '${targetHop.lossPct.toStringAsFixed(1)}% loss, '
                  'avg ${reportMs(targetHop.avgMs)} ms',
      ),
    ],
    table: ReportTable(
      columns: const [
        ReportColumn('#', numeric: true),
        ReportColumn('Host', wide: true),
        ReportColumn('AS'),
        ReportColumn('Loss', numeric: true),
        ReportColumn('Snt', numeric: true),
        ReportColumn('Last', numeric: true),
        ReportColumn('Avg', numeric: true),
        ReportColumn('Best', numeric: true),
        ReportColumn('Wrst', numeric: true),
        ReportColumn('Jttr', numeric: true),
      ],
      rows: [
        for (final h in hops)
          [
            '${h.ttl}',
            hostCell(h.address, h.address == null ? null : info[h.address]),
            asCell(h.address == null ? null : info[h.address]),
            '${h.lossPct.toStringAsFixed(1)}%',
            '${h.sent}',
            reportMs(h.lastMs),
            reportMs(h.avgMs),
            reportMs(h.minMs),
            reportMs(h.maxMs),
            reportMs(h.jitterMs),
          ],
      ],
    ),
    imageTable: ReportTable(
      columns: const [
        ReportColumn('#', numeric: true),
        ReportColumn('Host', wide: true),
        ReportColumn('Loss', numeric: true),
        ReportColumn('Snt', numeric: true),
        ReportColumn('Last', numeric: true),
        ReportColumn('Avg', numeric: true),
        ReportColumn('Best', numeric: true),
        ReportColumn('Wrst', numeric: true),
      ],
      rows: [
        for (final h in hops)
          [
            '${h.ttl}',
            hostLines(h.address, h.address == null ? null : info[h.address]),
            '${h.lossPct.toStringAsFixed(1)}%',
            '${h.sent}',
            reportMs(h.lastMs),
            reportMs(h.avgMs),
            reportMs(h.minMs),
            reportMs(h.maxMs),
          ],
      ],
    ),
    notes: [
      if (judged && verdict.detail != null) verdict.detail!,
      for (final e in snap.events.reversed.take(10))
        'Round ${e.round}: ${e.text}',
      for (final a in away) awayLine(a, unit: 'round'),
    ],
    json: {
      'address': address,
      'interval_s': intervalSec,
      'rounds': snap.rounds,
      if (judged) 'verdict': verdict.toJson(),
      'hops': [
        for (final h in hops)
          {
            'ttl': h.ttl,
            'address': h.address,
            ...hopInfoJson(h.address == null ? null : info[h.address]),
            'addresses_seen': h.addressCount,
            'sent': h.sent,
            'received': h.received,
            'loss_pct': jsonMs(h.lossPct),
            'last_ms': jsonMs(h.lastMs),
            'avg_ms': jsonMs(h.avgMs),
            'min_ms': jsonMs(h.minMs),
            'max_ms': jsonMs(h.maxMs),
            'jitter_ms': jsonMs(h.jitterMs),
            'p95_ms': jsonMs(h.p95Ms),
          },
      ],
      'background': [
        for (final a in away)
          {
            'left': isoTime(a.left),
            'seconds': a.away.inSeconds,
            'rounds': a.during,
          },
      ],
      if (sessionJson != null) 'session': jsonDecode(sessionJson),
    },
  );
}

/// The verdict on a monitor session ([judgePath]).
PathVerdict monitorVerdict(MonitorSnapshot snap, Map<String, HopInfo> info) =>
    judgePath(
      [
        for (final h in snap.hops)
          (ttl: h.ttl, sent: h.sent, lost: h.sent - h.received, avgMs: h.avgMs),
      ],
      targetTtl: snap.targetTtl,
      name: (ttl) {
        final ip = snap.hops.where((h) => h.ttl == ttl).firstOrNull?.address;
        if (ip == null) return 'no reply';
        final as = asCell(info[ip]).split(' ').first;
        return as.isEmpty ? ip : '$ip, $as';
      },
    );
