import 'dart:async';
import 'dart:math' as math;

import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoIcons;
import 'package:material_ui/material_ui.dart';

import '../net/net_engine.dart';
import '../ui/adaptive.dart';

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

class _PingScreenState extends State<PingScreen> {
  static const _interval = Duration(seconds: 1);
  static const _maxKept = 300;

  late final TextEditingController _host = TextEditingController(
    text: widget.initialHost,
  );
  late final List<ProbeResult> _results = [...?widget.initialResults];
  String? _resolved;
  String? _error;
  Timer? _timer;
  int _seq = 0;
  bool _inFlight = false;

  bool get _running => _timer != null;

  @override
  void initState() {
    super.initState();
    if (widget.autoStart && _results.isEmpty) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _start();
      });
    }
  }

  @override
  void dispose() {
    _timer?.cancel();
    _host.dispose();
    super.dispose();
  }

  Future<void> _start() async {
    FocusScope.of(context).unfocus();
    setState(() {
      _error = null;
      _results.clear();
      _seq = 0;
    });
    try {
      final ip = await widget.engine.resolve(_host.text);
      if (!mounted) return;
      setState(() => _resolved = ip);
      _timer = Timer.periodic(_interval, (_) => _probe(ip));
      unawaited(_probe(ip));
    } catch (e) {
      if (mounted) setState(() => _error = _message(e));
    }
  }

  void _stop() {
    _timer?.cancel();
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
            label: 'Host or IPv4 address',
            onSubmitted: (_) => _running ? null : _start(),
          ),
          const SizedBox(height: 12),
        ],
        if (_resolved != null && _resolved != _host.text.trim())
          StatusLine(text: 'Pinging $_resolved', busy: _running),
        if (_error != null)
          Padding(
            padding: const EdgeInsets.only(bottom: 12),
            child: Text(
              _error!,
              style: TextStyle(color: theme.colorScheme.error),
            ),
          ),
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
                  child: CustomPaint(
                    size: Size.infinite,
                    painter: _LatencyChart(
                      results: _results,
                      bar: theme.colorScheme.primary,
                      lost: theme.colorScheme.error,
                      grid: theme.colorScheme.outlineVariant,
                    ),
                  ),
                ),
              ],
            ),
          ),
        ),
        const SizedBox(height: 12),
        for (final r in _results.reversed.take(30)) _ProbeTile(result: r),
      ],
    );
  }
}

String _ms(double? v) => v == null ? '—' : v.toStringAsFixed(v < 10 ? 2 : 1);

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
    required this.bar,
    required this.lost,
    required this.grid,
  });

  final List<ProbeResult> results;
  final Color bar;
  final Color lost;
  final Color grid;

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
  }

  @override
  bool shouldRepaint(_LatencyChart old) => true;
}
