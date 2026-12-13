import 'dart:async';
import 'dart:math' as math;

import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoIcons;
import 'package:material_ui/material_ui.dart';

import '../history/history_store.dart';
import '../net/local_network.dart';
import '../net/net_engine.dart';
import '../share/report.dart';
import '../share/share_report.dart';
import '../ui/chart_semantics.dart';
import '../ui/adaptive.dart';
import '../ui/keep_awake.dart';

/// Continuous ping: one probe per second, live stats and a latency chart.
class PingScreen extends StatefulWidget {
  const PingScreen({
    super.key,
    required this.engine,
    this.initialHost = '1.1.1.1',
    this.initialResults,
    this.autoStart = false,
  });

  final NetEngine engine;
  final String initialHost;

  /// Pre-filled results (used for screenshots).
  final List<ProbeResult>? initialResults;

  /// Start pinging as soon as the screen opens (target screen).
  final bool autoStart;

  @override
  State<PingScreen> createState() => _PingScreenState();
}

class _PingScreenState extends State<PingScreen> with KeepsScreenOn {
  static const _interval = Duration(seconds: 1);
  static const _maxKept = 300;

  late final TextEditingController _host = TextEditingController(
    text: widget.initialHost,
  );
  late final List<ProbeResult> _results = [...?widget.initialResults];

  /// Probes received since Start (more than [_results] keeps).
  late int _received = _results.length;
  final List<AwayStretch> _away = [];
  int _receivedAtLeave = 0;
  late final BackgroundWatch _background = BackgroundWatch(
    onLeave: () => _receivedAtLeave = _received,
    onReturn: _returned,
  );
  String? _resolved;
  String? _error;
  Timer? _timer;
  int _seq = 0;
  bool _inFlight = false;

  bool get _running => _timer != null;

  @override
  void initState() {
    super.initState();
    _background; // starts watching
    if (widget.autoStart && _results.isEmpty) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _start();
      });
    }
  }

  @override
  void dispose() {
    // Leaving the screen ends the run: keep what it measured.
    if (_running && _results.isNotEmpty) saveToHistory(_report());
    _timer?.cancel();
    _background.dispose();
    _host.dispose();
    super.dispose();
  }

  void _returned(DateTime left, Duration away) {
    if (!_running || !mounted) return;
    setState(() {
      _away.add((
        left: left,
        away: away,
        after: _receivedAtLeave,
        during: _received - _receivedAtLeave,
      ));
      if (_away.length > 20) _away.removeAt(0);
    });
  }

  Future<void> _start() async {
    FocusScope.of(context).unfocus();
    setState(() {
      _error = null;
      _results.clear();
      _received = 0;
      _away.clear();
      _seq = 0;
    });
    try {
      final ip = await widget.engine.resolve(_host.text);
      if (!mounted) return;
      await explainLocalNetworkOnce(context, ip);
      if (!mounted) return;
      setState(() => _resolved = ip);
      _timer = Timer.periodic(_interval, (_) => _probe(ip));
      keepScreenOn(true);
      unawaited(_probe(ip));
    } catch (e) {
      if (mounted) setState(() => _error = _message(e));
    }
  }

  void _stop() {
    _timer?.cancel();
    keepScreenOn(false);
    if (_results.isNotEmpty) saveToHistory(_report());
    setState(() => _timer = null);
  }

  Future<void> _probe(String ip) async {
    if (_inFlight) return; // previous probe still waiting for its timeout
    _inFlight = true;
    final seq = _seq = (_seq + 1) & 0xffff;
    try {
      final r = await widget.engine.ping(ip, seq: seq);
      if (!mounted || !_running) return;
      setState(() {
        _results.add(r);
        _received++;
        if (_results.length > _maxKept) _results.removeAt(0);
      });
    } catch (e) {
      if (!mounted) return;
      _stop();
      setState(() => _error = _message(e));
    } finally {
      _inFlight = false;
    }
  }

  /// The newest probes, newest first, with the stretches in the background
  /// between them.
  List<Widget> _list() {
    final first = _received - _results.length + 1; // number of _results[0]
    return [
      for (
        var i = _results.length - 1;
        i >= 0 && i >= _results.length - 30;
        i--
      ) ...[
        for (final a in _away.where((a) => awayMark(a) == first + i))
          _AwayTile(a),
        _ProbeTile(result: _results[i]),
      ],
    ];
  }

  Report _report() {
    final s = widget.engine.summarize([
      for (final r in _results) r.kind == ProbeKind.echoReply ? r.rttMs : null,
    ]);
    final first = _received - _results.length + 1;
    final results = List.of(_results);
    final gaps = [for (final a in _away) _received - awayMark(a)];
    String result(ProbeResult r) => switch (r.kind) {
      ProbeKind.echoReply => 'reply from ${r.from}',
      ProbeKind.timeExceeded => 'TTL exceeded at ${r.from}',
      ProbeKind.unreachable =>
        'unreachable from ${r.from} (code ${r.icmpCode})',
      ProbeKind.timeout => 'timeout',
    };
    return Report(
      tool: 'ping',
      title: 'Ping',
      target: _host.text.trim(),
      appVersion: widget.engine.appVersion,
      summary:
          '${s.lossPct.toStringAsFixed(1)}% loss · avg ${reportMs(s.avgMs)} ms'
          ' · ${s.sent} probes',
      facts: [
        if (_resolved != null) ('Address', _resolved!),
        (
          'Probes',
          '${s.sent} sent, ${s.received} received'
              '${_received > results.length ? ' (the last ${results.length} of $_received)' : ''}',
        ),
        ('Loss', '${s.lossPct.toStringAsFixed(1)}%'),
        (
          'Min / avg / max',
          '${reportMs(s.minMs)} / ${reportMs(s.avgMs)} / ${reportMs(s.maxMs)} ms',
        ),
        (
          'StdDev / jitter / p95',
          '${reportMs(s.stddevMs)} / ${reportMs(s.jitterMs)} / ${reportMs(s.p95Ms)} ms',
        ),
      ],
      table: ReportTable(
        columns: const [
          ReportColumn('#', numeric: true),
          ReportColumn('Result', wide: true),
          ReportColumn('RTT, ms', numeric: true),
        ],
        rows: [
          for (final r in results)
            [
              '${r.seq}',
              result(r),
              r.kind == ProbeKind.echoReply ? reportMs(r.rttMs) : '—',
            ],
        ],
      ),
      // The image has the chart instead of a long list.
      imageRows: 0,
      chart: Builder(
        builder: (context) {
          final c = Theme.of(context).colorScheme;
          return CustomPaint(
            size: Size.infinite,
            painter: _LatencyChart(
              results: results,
              gaps: gaps,
              bar: c.primary,
              lost: c.error,
              grid: c.outlineVariant,
              gap: c.onSurfaceVariant,
            ),
          );
        },
      ),
      notes: [for (final a in _away) awayLine(a, unit: 'probe')],
      json: {
        'address': _resolved,
        'summary': {
          'sent': s.sent.toInt(),
          'received': s.received.toInt(),
          'loss_pct': jsonMs(s.lossPct),
          'min_ms': jsonMs(s.minMs),
          'avg_ms': jsonMs(s.avgMs),
          'max_ms': jsonMs(s.maxMs),
          'stddev_ms': jsonMs(s.stddevMs),
          'jitter_ms': jsonMs(s.jitterMs),
          'p95_ms': jsonMs(s.p95Ms),
        },
        'probes': [
          for (var i = 0; i < results.length; i++)
            {
              'n': first + i,
              'seq': results[i].seq,
              'result': switch (results[i].kind) {
                ProbeKind.echoReply => 'reply',
                ProbeKind.timeExceeded => 'ttl_exceeded',
                ProbeKind.unreachable => 'unreachable',
                ProbeKind.timeout => 'timeout',
              },
              'from': results[i].from,
              'rtt_ms': jsonMs(results[i].rttMs),
              if (results[i].icmpCode != null) 'icmp_code': results[i].icmpCode,
            },
        ],
        'background': [
          for (final a in _away)
            {
              'left': isoTime(a.left),
              'seconds': a.away.inSeconds,
              'probes': a.during,
            },
        ],
      },
    );
  }

  String _message(Object e) {
    final s = e.toString();
    return s.startsWith('AnyhowException(') ? s.substring(16, s.length - 1) : s;
  }

  @override
  Widget build(BuildContext context) {
    final summary = widget.engine.summarize([
      for (final r in _results) r.kind == ProbeKind.echoReply ? r.rttMs : null,
    ]);
    final theme = Theme.of(context);

    final embedded = EmbeddedPage.of(context);
    return AdaptivePage(
      title: 'Ping',
      actions: [
        shareAction(context, enabled: _results.isNotEmpty, report: _report),
      ],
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
        if (_resolved != null && _resolved != _host.text.trim())
          StatusLine(text: 'Pinging $_resolved', busy: _running),
        if (_error != null) ErrorNotice(_error!),
        _SummaryCard(summary: summary),
        const SizedBox(height: 12),
        AdaptiveCard(
          child: Padding(
            padding: const EdgeInsets.fromLTRB(12, 12, 12, 8),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text('Latency, ms', style: theme.textTheme.labelLarge),
                const SizedBox(height: 8),
                SizedBox(
                  height: 120,
                  child: ChartSemantics(
                    label: describeSeries(
                      'Latency chart',
                      [
                        for (final r in _results)
                          r.kind == ProbeKind.echoReply ? r.rttMs : null,
                      ],
                      unit: 'ms',
                      noun: 'probe',
                    ),
                    child: CustomPaint(
                      size: Size.infinite,
                      painter: _LatencyChart(
                        results: _results,
                        gaps: [for (final a in _away) _received - awayMark(a)],
                        bar: theme.colorScheme.primary,
                        lost: theme.colorScheme.error,
                        grid: theme.colorScheme.outlineVariant,
                        gap: theme.colorScheme.onSurfaceVariant,
                      ),
                    ),
                  ),
                ),
              ],
            ),
          ),
        ),
        const SizedBox(height: 12),
        ..._list(),
      ],
    );
  }
}

String _ms(double? v) => v == null ? '—' : v.toStringAsFixed(v < 10 ? 2 : 1);

class _AwayTile extends StatelessWidget {
  const _AwayTile(this.away);

  final AwayStretch away;

  @override
  Widget build(BuildContext context) {
    final color = Theme.of(context).colorScheme.onSurfaceVariant;
    return ListTile(
      dense: true,
      visualDensity: VisualDensity.compact,
      leading: AdaptiveIcon(
        Icons.pause_circle_outline,
        CupertinoIcons.pause_circle,
        size: 18,
        color: color,
      ),
      title: Text(
        awayLine(away, unit: 'probe'),
        style: TextStyle(color: color, fontStyle: FontStyle.italic),
      ),
    );
  }
}

class _SummaryCard extends StatelessWidget {
  const _SummaryCard({required this.summary});

  final PingSummary summary;

  @override
  Widget build(BuildContext context) {
    final cells = <(String, String)>[
      ('Sent', '${summary.sent}'),
      ('Loss', '${summary.lossPct.toStringAsFixed(1)}%'),
      ('Min', _ms(summary.minMs)),
      ('Avg', _ms(summary.avgMs)),
      ('Max', _ms(summary.maxMs)),
      ('StdDev', _ms(summary.stddevMs)),
      ('Jitter', _ms(summary.jitterMs)),
      ('p95', _ms(summary.p95Ms)),
    ];
    final theme = Theme.of(context);
    return AdaptiveCard(
      child: Padding(
        padding: const EdgeInsets.symmetric(vertical: 12, horizontal: 8),
        child: LayoutBuilder(
          builder: (context, box) => Wrap(
            children: [
              for (final (label, value) in cells)
                SizedBox(
                  width: box.maxWidth / 4,
                  child: Padding(
                    padding: const EdgeInsets.symmetric(vertical: 6),
                    child: Column(
                      children: [
                        Text(
                          value,
                          style: theme.textTheme.titleMedium?.copyWith(
                            fontFeatures: const [FontFeature.tabularFigures()],
                          ),
                        ),
                        Text(label, style: theme.textTheme.bodySmall),
                      ],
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

class _ProbeTile extends StatelessWidget {
  const _ProbeTile({required this.result});

  final ProbeResult result;

  @override
  Widget build(BuildContext context) {
    final r = result;
    final error = Theme.of(context).colorScheme.error;
    final (icon, text, color) = switch (r.kind) {
      ProbeKind.echoReply => (
        Icons.check_circle_outline,
        'reply from ${r.from}  ${_ms(r.rttMs)} ms',
        null,
      ),
      ProbeKind.timeExceeded => (
        Icons.alt_route,
        'TTL exceeded at ${r.from}',
        null,
      ),
      ProbeKind.unreachable => (
        Icons.block,
        'unreachable from ${r.from} (code ${r.icmpCode})',
        error,
      ),
      ProbeKind.timeout => (Icons.timer_off_outlined, 'timeout', error),
    };
    return ListTile(
      dense: true,
      visualDensity: VisualDensity.compact,
      leading: Icon(icon, size: 18, color: color),
      title: Text(text, style: TextStyle(color: color)),
      trailing: Text('#${r.seq}'),
    );
  }
}

/// Bar per probe, newest on the right; lost probes as full-height red ticks.
class _LatencyChart extends CustomPainter {
  _LatencyChart({
    required this.results,
    this.gaps = const [],
    required this.bar,
    required this.lost,
    required this.grid,
    required this.gap,
  });

  final List<ProbeResult> results;

  /// Stretches in the background: how many probes came after each.
  final List<int> gaps;
  final Color bar;
  final Color lost;
  final Color grid;
  final Color gap;

  static const _slots = 60;

  @override
  void paint(Canvas canvas, Size size) {
    final gridPaint = Paint()
      ..color = grid
      ..strokeWidth = 1;
    for (var i = 0; i <= 2; i++) {
      final y = size.height * i / 2;
      canvas.drawLine(Offset(0, y), Offset(size.width, y), gridPaint);
    }

    final recent = results.length > _slots
        ? results.sublist(results.length - _slots)
        : results;
    final rtts = [for (final r in recent) r.rttMs ?? 0];
    final top = math.max(1.0, rtts.fold<double>(0, math.max) * 1.15);
    final slot = size.width / _slots;
    final offset = (_slots - recent.length) * slot;

    for (var i = 0; i < recent.length; i++) {
      final r = recent[i];
      final x = offset + i * slot;
      final ok = r.kind == ProbeKind.echoReply && r.rttMs != null;
      final h = ok ? size.height * (r.rttMs! / top) : size.height;
      canvas.drawRect(
        Rect.fromLTWH(x + slot * 0.15, size.height - h, slot * 0.7, h),
        Paint()..color = ok ? bar : lost.withValues(alpha: 0.6),
      );
    }

    // A dashed line where the app was in the background.
    final dash = Paint()
      ..color = gap
      ..strokeWidth = 1.5;
    for (final after in gaps) {
      if (after > recent.length) continue;
      final x = offset + (recent.length - after) * slot;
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
  bool shouldRepaint(_LatencyChart old) => true;
}
