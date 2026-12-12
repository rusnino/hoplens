import 'dart:async';
import 'dart:math' as math;

import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoIcons;
import 'package:material_ui/material_ui.dart';

import '../net/local_network.dart';
import '../net/net_engine.dart';
import '../target/target_screen.dart';
import '../ui/adaptive.dart';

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

class _PathMonitorScreenState extends State<PathMonitorScreen> {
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

  @override
  void initState() {
    super.initState();
    _snap?.hops.forEach(_enrich);
    if (widget.autoStart && _snap == null) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _start();
      });
    }
  }

  @override
  void dispose() {
    _run++;
    _session?.dispose();
    _host.dispose();
    super.dispose();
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
      setState(() {
        _running = false;
        _error = errorText(e);
      });
    }
  }

  void _stop() {
    _run++;
    setState(() => _running = false);
  }

  Future<void> _copyJson() async {
    final json = _session?.exportJson();
    if (json == null) return;
    copyWithNotice(context, json, notice: 'Session JSON copied');
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final snap = _snap;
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
      actions: [
        AdaptiveAction(
          label: 'Copy session as JSON',
          icon: Icons.data_object,
          cupertinoIcon: CupertinoIcons.doc_on_clipboard,
          onPressed: _session == null ? null : _copyJson,
        ),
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
        AdaptiveSegmented<int>(
          segments: {for (final s in _intervals) s: 'Every ${s}s'},
          selected: _intervalSec,
          onChanged: (v) => setState(() => _intervalSec = v),
        ),
        const SizedBox(height: 12),
        if (_error != null) ErrorNotice(_error!),
        if (snap != null) _StatusLine(snap: snap, target: _target),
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
    this.onTap,
  });

  final MonitorHop hop;
  final HopInfo? info;
  final bool isTarget;
  final double scaleMs;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final loss = hop.lossPct;
    final lossColor = loss == 0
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
                        '${loss.toStringAsFixed(loss == 0 || loss >= 10 ? 0 : 1)}% loss',
                        style: theme.textTheme.bodySmall?.copyWith(
                          color: lossColor,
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
                  child: CustomPaint(
                    painter: _Sparkline(
                      samples: hop.historyMs,
                      scaleMs: scaleMs,
                      bar: scheme.primary,
                      lost: scheme.error,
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
    required this.bar,
    required this.lost,
  });

  final List<double?> samples;
  final double scaleMs;
  final Color bar;
  final Color lost;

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
  }

  @override
  bool shouldRepaint(_Sparkline old) => true;
}
