import 'package:material_ui/material_ui.dart';

import '../net/net_engine.dart';

/// Hop-by-hop ICMP traceroute. Each TTL is probed in parallel by the Rust
/// core; the loop lives here so the list grows live and Stop works between hops.
class TracerouteScreen extends StatefulWidget {
  const TracerouteScreen({
    super.key,
    required this.engine,
    this.initialHost = '1.1.1.1',
    this.initialHops,
    this.maxHops = 30,
    this.probesPerHop = 3,
  });

  final NetEngine engine;
  final String initialHost;

  /// Pre-filled hops (used for screenshots).
  final List<TraceHop>? initialHops;
  final int maxHops;
  final int probesPerHop;

  @override
  State<TracerouteScreen> createState() => _TracerouteScreenState();
}

enum _Phase { idle, running, done, stopped, failed }

class _TracerouteScreenState extends State<TracerouteScreen> {
  late final TextEditingController _host = TextEditingController(
    text: widget.initialHost,
  );
  late final List<TraceHop> _hops = [...?widget.initialHops];
  late _Phase _phase = _hops.any((h) => h.isFinal) ? _Phase.done : _Phase.idle;
  String? _target;
  String? _error;
  int _run = 0; // bumps on every start/stop so a stale loop exits

  /// Reverse DNS + ASN per responding address, filled in asynchronously.
  final Map<String, HopInfo> _info = {};
  final Set<String> _asked = {};

  @override
  void initState() {
    super.initState();
    _hops.forEach(_enrich);
  }

  void _enrich(TraceHop hop) {
    for (final ip in hop.responders) {
      if (!_asked.add(ip)) continue;
      widget.engine.hopInfo(ip).then((info) {
        if (mounted) setState(() => _info[ip] = info);
      });
    }
  }

  @override
  void dispose() {
    _run++;
    _host.dispose();
    super.dispose();
  }

  Future<void> _start() async {
    FocusScope.of(context).unfocus();
    final run = ++_run;
    setState(() {
      _hops.clear();
      _error = null;
      _target = null;
      _phase = _Phase.running;
    });
    try {
      final ip = await widget.engine.resolve(_host.text);
      if (!mounted || run != _run) return;
      setState(() => _target = ip);

      var seq = 1;
      for (var ttl = 1; ttl <= widget.maxHops; ttl++) {
        final hop = await widget.engine.traceHop(
          ip,
          ttl: ttl,
          firstSeq: seq,
          probes: widget.probesPerHop,
        );
        seq += widget.probesPerHop;
        if (!mounted || run != _run) return;
        setState(() => _hops.add(hop));
        _enrich(hop);
        if (hop.isFinal) break;
      }
      if (mounted && run == _run) setState(() => _phase = _Phase.done);
    } catch (e) {
      if (!mounted || run != _run) return;
      setState(() {
        _phase = _Phase.failed;
        _error = _message(e);
      });
    }
  }

  void _stop() {
    _run++;
    setState(() => _phase = _Phase.stopped);
  }

  String _message(Object e) {
    final s = e.toString();
    return s.startsWith('AnyhowException(') ? s.substring(16, s.length - 1) : s;
  }

  String get _status {
    final target = _target ?? widget.initialHost;
    final reached = _hops.isNotEmpty && _hops.last.isFinal;
    return switch (_phase) {
      _Phase.idle => ' ',
      _Phase.running => 'Tracing $target · hop ${_hops.length + 1}',
      _Phase.done when reached =>
        '$target reached in ${_hops.length} '
            '${_hops.length == 1 ? 'hop' : 'hops'}',
      _Phase.done => 'No answer from $target within ${widget.maxHops} hops',
      _Phase.stopped => 'Stopped after ${_hops.length} hops',
      _Phase.failed => ' ',
    };
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final running = _phase == _Phase.running;

    return Scaffold(
      appBar: AppBar(title: const Text('Traceroute')),
      body: ListView(
        padding: const EdgeInsets.all(16),
        children: [
          Row(
            children: [
              Expanded(
                child: TextField(
                  controller: _host,
                  enabled: !running,
                  keyboardType: TextInputType.url,
                  autocorrect: false,
                  decoration: InputDecoration(
                    labelText: 'Host or IPv4 address',
                    helperText: _status,
                    border: const OutlineInputBorder(),
                  ),
                  onSubmitted: (_) => running ? null : _start(),
                ),
              ),
              const SizedBox(width: 12),
              Padding(
                padding: const EdgeInsets.only(bottom: 20),
                child: running
                    ? FilledButton.tonalIcon(
                        onPressed: _stop,
                        icon: const Icon(Icons.stop),
                        label: const Text('Stop'),
                      )
                    : FilledButton.icon(
                        onPressed: _start,
                        icon: const Icon(Icons.play_arrow),
                        label: const Text('Start'),
                      ),
              ),
            ],
          ),
          if (_error != null)
            Padding(
              padding: const EdgeInsets.only(bottom: 12),
              child: Text(
                _error!,
                style: TextStyle(color: theme.colorScheme.error),
              ),
            ),
          if (running && _hops.isEmpty)
            const Padding(
              padding: EdgeInsets.all(24),
              child: Center(child: CircularProgressIndicator()),
            ),
          for (final hop in _hops) _HopTile(hop: hop, info: _info),
          if (running && _hops.isNotEmpty) const LinearProgressIndicator(),
        ],
      ),
    );
  }
}

String _ms(double? v) => v == null ? '*' : v.toStringAsFixed(v < 10 ? 2 : 1);

class _HopTile extends StatelessWidget {
  const _HopTile({required this.hop, required this.info});

  final TraceHop hop;
  final Map<String, HopInfo> info;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final silent = hop.responders.isEmpty;
    final lossy = hop.lossPct > 0 && !silent;
    final probes = [for (final p in hop.probes) _ms(p.rttMs)].join('  ');

    return Card.outlined(
      margin: const EdgeInsets.only(bottom: 8),
      color: hop.isFinal ? scheme.primaryContainer : null,
      child: Padding(
        padding: const EdgeInsets.fromLTRB(12, 10, 12, 10),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            CircleAvatar(
              radius: 14,
              backgroundColor: hop.isFinal
                  ? scheme.primary
                  : scheme.surfaceContainerHighest,
              child: Text(
                '${hop.ttl}',
                style: theme.textTheme.labelMedium?.copyWith(
                  color: hop.isFinal
                      ? scheme.onPrimary
                      : scheme.onSurfaceVariant,
                ),
              ),
            ),
            const SizedBox(width: 12),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  if (silent)
                    Text(
                      'no reply',
                      style: theme.textTheme.bodyLarge?.copyWith(
                        color: scheme.onSurfaceVariant,
                        fontStyle: FontStyle.italic,
                      ),
                    )
                  else
                    for (final r in hop.responders) ...[
                      Text(r, style: theme.textTheme.bodyLarge),
                      if (info[r]?.hostname case final host?)
                        Text(
                          host,
                          style: theme.textTheme.bodySmall,
                          overflow: TextOverflow.ellipsis,
                        ),
                      if (info[r]?.asn case final asn?)
                        Text(
                          [
                            'AS${asn.asn}',
                            if (asn.asName != null) asn.asName!,
                          ].join(' · '),
                          style: theme.textTheme.bodySmall?.copyWith(
                            color: scheme.secondary,
                          ),
                          overflow: TextOverflow.ellipsis,
                        ),
                    ],
                  if (hop.responders.length > 1)
                    Text(
                      'load-balanced: ${hop.responders.length} paths',
                      style: theme.textTheme.bodySmall?.copyWith(
                        color: scheme.tertiary,
                      ),
                    ),
                  Text(
                    probes,
                    style: theme.textTheme.bodySmall?.copyWith(
                      color: scheme.onSurfaceVariant,
                      fontFeatures: const [FontFeature.tabularFigures()],
                    ),
                  ),
                ],
              ),
            ),
            Column(
              crossAxisAlignment: CrossAxisAlignment.end,
              children: [
                Text(
                  silent ? '—' : '${_ms(hop.avgMs)} ms',
                  style: theme.textTheme.titleSmall,
                ),
                if (lossy)
                  Text(
                    '${hop.lossPct.toStringAsFixed(0)}% loss',
                    style: theme.textTheme.bodySmall?.copyWith(
                      color: scheme.error,
                    ),
                  ),
              ],
            ),
          ],
        ),
      ),
    );
  }
}
