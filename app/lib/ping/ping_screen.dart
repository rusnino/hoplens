import 'dart:async';
import 'dart:math' as math;

import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoIcons;
import 'package:material_ui/material_ui.dart';

import '../history/history_store.dart';
import '../net/local_network.dart';
import '../net/run_network.dart';
import '../net/net_engine.dart';
import '../share/report.dart';
import '../share/share_report.dart';
import '../target/ip_version.dart';
import '../ui/live.dart';
import '../ui/chart_axis.dart';
import '../ui/numbers.dart';
import '../ui/chart_semantics.dart';
import '../ui/adaptive.dart';
import '../ui/keep_awake.dart';

/// Continuous ping: one probe per second, live stats and a latency chart.
class PingScreen extends StatefulWidget {
  const PingScreen({
    super.key,
    required this.engine,
    this.initialHost = '1.1.1.1',
    this.family = IpFamily.auto,
    this.initialResults,
    this.autoStart = false,
  });

  final NetEngine engine;
  final String initialHost;

  /// IP version to probe [initialHost] over (chosen on the target screen).
  final IpFamily family;

  /// Pre-filled results (used for screenshots).
  final List<ProbeResult>? initialResults;

  /// Start pinging as soon as the screen opens (target screen).
  final bool autoStart;

  @override
  State<PingScreen> createState() => _PingScreenState();
}

class _PingScreenState extends State<PingScreen>
    with KeepsScreenOn, RecordsNetwork, LiveTool {
  /// IP version for the host typed here (the target screen passes its own).
  late IpFamily _family = widget.family;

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
  bool get liveRunning => _running;

  @override
  String get liveLabel => 'Ping · ${_host.text.trim()}';

  @override
  String get liveStatus {
    final s = widget.engine.summarize([
      for (final r in _results) r.kind == ProbeKind.echoReply ? r.rttMs : null,
    ]);
    if (s.sent == BigInt.zero) return 'Starting';
    return '$_received probes · avg ${msText(s.avgMs)} · '
        '${lossText(s.lossPct)} loss';
  }

  @override
  List<double?> get liveSeries => [
    for (final r in _results.skip(
      _results.length > 60 ? _results.length - 60 : 0,
    ))
      r.kind == ProbeKind.echoReply ? r.rttMs : null,
  ];

  @override
  void liveStop() => _stop();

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
    if (_running && _results.isNotEmpty) {
      saveToHistoryLater(_report(), engine: widget.engine);
    }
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
    noteNetwork(widget.engine);
    FocusScope.of(context).unfocus();
    setState(() {
      _error = null;
      _results.clear();
      _received = 0;
      _away.clear();
      _seq = 0;
    });
    try {
      final ip = await widget.engine.resolve(_host.text, family: _family);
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
    if (_results.isNotEmpty) saveToHistory(_report(), engine: widget.engine);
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
  /// The probe log is folded by default: the summary and the chart say the
  /// same, and the list would push them off screen.
  bool _showLog = false;

  static const _logRows = 30;

  /// Under the chart: "Show log (48)", background stretches and, while
  /// folded, the last answer that was not a reply (it says why probes fail).
  List<Widget> _log(BuildContext context) {
    if (_results.isEmpty) return const [];
    final first = _received - _results.length + 1; // number of _results[0]
    final odd = _results
        .where(
          (r) =>
              r.kind == ProbeKind.unreachable ||
              r.kind == ProbeKind.timeExceeded,
        )
        .lastOrNull;
    final toggle = Align(
      alignment: Alignment.centerLeft,
      child: AdaptiveTextButton(
        label: _showLog ? 'Hide log' : 'Show log ($_received)',
        onPressed: () => setState(() => _showLog = !_showLog),
      ),
    );
    if (!_showLog) {
      return [
        toggle,
        if (odd != null) _ProbeTile(result: odd, last: true),
        for (final a in _away.reversed.take(3)) _AwayTile(a),
      ];
    }
    return [
      toggle,
      for (
        var i = _results.length - 1;
        i >= 0 && i >= _results.length - _logRows;
        i--
      ) ...[
        for (final a in _away.where((a) => awayMark(a) == first + i))
          _AwayTile(a),
        _ProbeTile(result: _results[i]),
      ],
      if (_received > _logRows)
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 8, 16, 0),
          child: Text(
            'The last $_logRows of $_received probes; Share has them all.',
            style: Theme.of(context).textTheme.bodySmall?.copyWith(
              color: Theme.of(context).colorScheme.onSurfaceVariant,
            ),
          ),
        ),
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
      network: runNetwork,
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
              label: chartLabelStyle(context),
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
        if (!embedded)
          ipVersionAction(
            context,
            family: _family,
            onChanged: _running ? null : (f) => setState(() => _family = f),
          ),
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
            helper: ipVersionHelper(_family),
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
                Text('Latency', style: theme.textTheme.labelLarge),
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
                        label: chartLabelStyle(context),
                        textScaler: chartTextScaler(context),
                      ),
                    ),
                  ),
                ),
              ],
            ),
          ),
        ),
        const SizedBox(height: 4),
        ..._log(context),
      ],
    );
  }
}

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
    // What matters first: delay, loss and jitter on the top row, the rest
    // under it; every figure with its unit.
    final sent = summary.sent > BigInt.zero;
    final cells = <(String, String, Color?)>[
      ('Avg', msText(summary.avgMs), null),
      (
        'Loss',
        sent ? lossText(summary.lossPct) : '—',
        lossColor(context, summary.lossPct),
      ),
      ('Jitter', msText(summary.jitterMs), null),
      ('p95', msText(summary.p95Ms), null),
      ('Min', msText(summary.minMs), null),
      ('Max', msText(summary.maxMs), null),
      ('StdDev', msText(summary.stddevMs), null),
      ('Sent', '${summary.sent}', null),
    ];
    final theme = Theme.of(context);
    return AdaptiveCard(
      child: Padding(
        padding: const EdgeInsets.symmetric(vertical: 12, horizontal: 8),
        child: LayoutBuilder(
          builder: (context, box) => Wrap(
            children: [
              for (final (i, (label, value, color)) in cells.indexed)
                SizedBox(
                  // Two columns at large text, so "27 ms" never breaks.
                  width: box.maxWidth / (largeText(context) ? 2 : 4),
                  child: Padding(
                    padding: const EdgeInsets.symmetric(vertical: 6),
                    child: MergeSemantics(
                      child: Column(
                        children: [
                          Figure(
                            value,
                            color: color,
                            textAlign: TextAlign.center,
                            style: i < 4
                                ? theme.textTheme.titleLarge
                                : theme.textTheme.titleSmall,
                          ),
                          Text(label, style: theme.textTheme.bodySmall),
                        ],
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

class _ProbeTile extends StatelessWidget {
  const _ProbeTile({required this.result, this.last = false});

  final ProbeResult result;

  /// Shown alone under the folded log: "Last: unreachable from …".
  final bool last;

  @override
  Widget build(BuildContext context) {
    final r = result;
    final error = Theme.of(context).colorScheme.error;
    final (icon, text, color) = switch (r.kind) {
      ProbeKind.echoReply => (
        Icons.check_circle_outline,
        'reply from ${r.from}  ${msText(r.rttMs)}',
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
      title: Text(last ? 'Last: $text' : text, style: TextStyle(color: color)),
      trailing: Text('#${r.seq}'),
    );
  }
}

/// Bar per probe, filling from the left and then scrolling, newest on the
/// right; a lost probe is a "×" under the zero line. Y axis in ms.
class _LatencyChart extends CustomPainter {
  _LatencyChart({
    required this.results,
    this.gaps = const [],
    required this.bar,
    required this.lost,
    required this.grid,
    required this.gap,
    required this.label,
    this.textScaler = TextScaler.noScaling,
  });

  final List<ProbeResult> results;

  /// Stretches in the background: how many probes came after each.
  final List<int> gaps;
  final Color bar;
  final Color lost;
  final Color grid;
  final Color gap;
  final TextStyle label;
  final TextScaler textScaler;

  static const _slots = 60;

  @override
  void paint(Canvas canvas, Size size) {
    final recent = results.length > _slots
        ? results.sublist(results.length - _slots)
        : results;
    final rtts = [
      for (final r in recent)
        if (r.kind == ProbeKind.echoReply) r.rttMs ?? 0,
    ];
    final top = niceCeiling(rtts.fold<double>(0, math.max) * 1.05);
    final plot = paintYAxis(
      canvas,
      size,
      top: top,
      unit: 'ms',
      style: label,
      grid: grid,
      markStrip: 12,
      textScaler: textScaler,
    );
    final slot = plot.width / _slots;

    for (var i = 0; i < recent.length; i++) {
      final r = recent[i];
      final x = plot.left + i * slot;
      final ok = r.kind == ProbeKind.echoReply && r.rttMs != null;
      if (!ok) {
        paintLossMark(
          canvas,
          Offset(x + slot / 2, plot.bottom + 6),
          math.min(slot * 0.7, 7),
          lost,
        );
        continue;
      }
      // At least a sliver, so a 0.1 ms reply still shows.
      final h = math.max(1.5, plot.height * (r.rttMs! / top));
      canvas.drawRect(
        Rect.fromLTWH(x + slot * 0.15, plot.bottom - h, slot * 0.7, h),
        Paint()..color = bar,
      );
    }

    // A dashed line where the app was in the background.
    final dash = Paint()
      ..color = gap
      ..strokeWidth = 1.5;
    for (final after in gaps) {
      if (after > recent.length) continue;
      final x = plot.left + (recent.length - after) * slot;
      for (var y = plot.top; y < plot.bottom; y += 6) {
        canvas.drawLine(
          Offset(x, y),
          Offset(x, math.min(plot.bottom, y + 3)),
          dash,
        );
      }
    }
  }

  @override
  bool shouldRepaint(_LatencyChart old) => true;
}
