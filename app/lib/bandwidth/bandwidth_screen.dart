import 'dart:async';
import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../net/net_engine.dart';

/// Throughput test against a self-hosted xfr server (TCP / UDP / QUIC).
class BandwidthScreen extends StatefulWidget {
  const BandwidthScreen({
    super.key,
    required this.engine,
    this.initialServer = '',
    this.initialSamples,
    this.initialResult,
  });

  final NetEngine engine;
  final String initialServer;

  /// Pre-filled state (used for screenshots).
  final List<BwProgress>? initialSamples;
  final BwSummary? initialResult;

  @override
  State<BandwidthScreen> createState() => _BandwidthScreenState();
}

class _BandwidthScreenState extends State<BandwidthScreen> {
  late final _server = TextEditingController(text: widget.initialServer);
  final _bitrate = TextEditingController(text: '100');
  final _psk = TextEditingController();

  BwProtocol _protocol = BwProtocol.tcp;
  BwDirection _direction = BwDirection.download;
  int _streams = 1;
  int _seconds = 10;

  BandwidthRun? _run;
  StreamSubscription<BwEvent>? _sub;
  late final List<BwProgress> _samples = [...?widget.initialSamples];
  late BwSummary? _result = widget.initialResult;
  String? _error;

  bool get _running => _run != null;

  @override
  void dispose() {
    _sub?.cancel();
    _run?.cancel();
    _run?.dispose();
    _server.dispose();
    _bitrate.dispose();
    _psk.dispose();
    super.dispose();
  }

  void _start() {
    FocusManager.instance.primaryFocus?.unfocus();
    final BandwidthRun run;
    try {
      run = widget.engine.startBandwidth(
        server: _server.text,
        protocol: _protocol,
        direction: _direction,
        streams: _streams,
        duration: Duration(seconds: _seconds),
        bitrateMbps: _protocol == BwProtocol.udp
            ? int.tryParse(_bitrate.text.trim())
            : null,
        psk: _psk.text.isEmpty ? null : _psk.text,
      );
    } catch (e) {
      setState(() => _error = _explain(errorText(e)));
      return;
    }
    setState(() {
      _run = run;
      _samples.clear();
      _result = null;
      _error = null;
    });
    _sub = run.events.listen(
      (e) => setState(() {
        if (e.progress != null) _samples.add(e.progress!);
        if (e.result != null) _result = e.result;
      }),
      onError: (Object e) => setState(() => _error = _explain(errorText(e))),
      onDone: _finish,
    );
  }

  void _finish() {
    if (!mounted) return;
    _run?.dispose();
    setState(() {
      _run = null;
      _sub = null;
    });
  }

  /// Plain-language hints for the errors people actually hit.
  String _explain(String e) {
    final l = e.toLowerCase();
    if (l.contains('refused') ||
        l.contains('timed out') ||
        l.contains('timeout')) {
      return '$e\n\nIs an xfr server running there? Start one with '
          '`xfr serve` or the docker-xfr image, and allow TCP and UDP 5201 '
          'through the firewall.';
    }
    if (l.contains('auth') || l.contains('psk')) {
      return '$e\n\nThe server requires a matching pre-shared key (PSK).';
    }
    return e;
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final last = _samples.lastOrNull;
    final progress = (last?.elapsedMs ?? 0) / (_seconds * 1000);

    return Scaffold(
      appBar: AppBar(title: const Text('Bandwidth')),
      body: ListView(
        padding: const EdgeInsets.fromLTRB(16, 8, 16, 16),
        children: [
          TextField(
            controller: _server,
            enabled: !_running,
            keyboardType: TextInputType.url,
            autocorrect: false,
            decoration: const InputDecoration(
              labelText: 'xfr server',
              hintText: 'nas.lan or 192.168.1.10:5201',
              border: OutlineInputBorder(),
            ),
          ),
          const SizedBox(height: 12),
          _Choice<BwProtocol>(
            label: 'Protocol',
            value: _protocol,
            enabled: !_running,
            options: const {
              BwProtocol.tcp: 'TCP',
              BwProtocol.udp: 'UDP',
              BwProtocol.quic: 'QUIC',
            },
            onChanged: (v) => setState(() => _protocol = v),
          ),
          _Choice<BwDirection>(
            label: 'Direction',
            value: _direction,
            enabled: !_running,
            options: const {
              BwDirection.download: 'Download',
              BwDirection.upload: 'Upload',
              BwDirection.bidir: 'Both',
            },
            onChanged: (v) => setState(() => _direction = v),
          ),
          _Choice<int>(
            label: 'Streams',
            value: _streams,
            enabled: !_running,
            options: const {1: '1', 4: '4', 8: '8'},
            onChanged: (v) => setState(() => _streams = v),
          ),
          _Choice<int>(
            label: 'Duration',
            value: _seconds,
            enabled: !_running,
            options: const {5: '5 s', 10: '10 s', 30: '30 s'},
            onChanged: (v) => setState(() => _seconds = v),
          ),
          if (_protocol == BwProtocol.udp)
            Padding(
              padding: const EdgeInsets.only(top: 8),
              child: TextField(
                controller: _bitrate,
                enabled: !_running,
                keyboardType: TextInputType.number,
                decoration: const InputDecoration(
                  labelText: 'UDP rate',
                  suffixText: 'Mbit/s',
                  border: OutlineInputBorder(),
                ),
              ),
            ),
          Padding(
            padding: const EdgeInsets.only(top: 8),
            child: TextField(
              controller: _psk,
              enabled: !_running,
              obscureText: true,
              autocorrect: false,
              decoration: const InputDecoration(
                labelText: 'Pre-shared key (optional)',
                border: OutlineInputBorder(),
              ),
            ),
          ),
          const SizedBox(height: 16),
          if (_error != null)
            Padding(
              padding: const EdgeInsets.only(bottom: 12),
              child: Text(
                _error!,
                style: TextStyle(color: theme.colorScheme.error),
              ),
            ),
          if (_running || _samples.isNotEmpty || _result != null)
            _LiveCard(
              samples: _samples,
              result: _result,
              running: _running,
              progress: progress.clamp(0, 1).toDouble(),
            ),
          if (_result != null) _ResultCard(result: _result!),
        ],
      ),
      bottomNavigationBar: SafeArea(
        minimum: const EdgeInsets.fromLTRB(16, 8, 16, 16),
        child: SizedBox(
          height: 52,
          child: _running
              ? FilledButton.tonalIcon(
                  onPressed: () => _run?.cancel(),
                  icon: const Icon(Icons.stop),
                  label: const Text('Stop'),
                )
              : FilledButton.icon(
                  onPressed: _start,
                  icon: const Icon(Icons.speed),
                  label: const Text('Start test'),
                ),
        ),
      ),
    );
  }
}

class _Choice<T> extends StatelessWidget {
  const _Choice({
    required this.label,
    required this.value,
    required this.options,
    required this.onChanged,
    required this.enabled,
  });

  final String label;
  final T value;
  final Map<T, String> options;
  final ValueChanged<T> onChanged;
  final bool enabled;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 4),
      child: Row(
        children: [
          SizedBox(
            width: 84,
            child: Text(label, style: Theme.of(context).textTheme.bodyMedium),
          ),
          Expanded(
            child: SegmentedButton<T>(
              segments: [
                for (final e in options.entries)
                  ButtonSegment(value: e.key, label: Text(e.value)),
              ],
              selected: {value},
              showSelectedIcon: false,
              style: const ButtonStyle(visualDensity: VisualDensity.compact),
              onSelectionChanged: enabled ? (v) => onChanged(v.first) : null,
            ),
          ),
        ],
      ),
    );
  }
}

String _mbps(double v) => v >= 1000
    ? '${(v / 1000).toStringAsFixed(2)} Gbit/s'
    : '${v.toStringAsFixed(v < 10 ? 1 : 0)} Mbit/s';

String _bytes(int b) {
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  var v = b.toDouble();
  var i = 0;
  while (v >= 1000 && i < units.length - 1) {
    v /= 1000;
    i++;
  }
  return '${v.toStringAsFixed(i == 0 ? 0 : 1)} ${units[i]}';
}

class _LiveCard extends StatelessWidget {
  const _LiveCard({
    required this.samples,
    required this.result,
    required this.running,
    required this.progress,
  });

  final List<BwProgress> samples;
  final BwSummary? result;
  final bool running;
  final double progress;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final headline = result?.mbps ?? samples.lastOrNull?.mbps;
    return Card.filled(
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(
              result != null ? 'Average' : 'Now',
              style: theme.textTheme.labelLarge,
            ),
            Text(
              headline == null ? '…' : _mbps(headline),
              style: theme.textTheme.displaySmall?.copyWith(
                fontFeatures: const [FontFeature.tabularFigures()],
              ),
            ),
            const SizedBox(height: 12),
            SizedBox(
              height: 110,
              width: double.infinity,
              child: CustomPaint(
                painter: _ThroughputChart(
                  values: [for (final s in samples) s.mbps],
                  line: scheme.primary,
                  grid: scheme.outlineVariant,
                  label: theme.textTheme.bodySmall!,
                ),
              ),
            ),
            if (running) ...[
              const SizedBox(height: 12),
              LinearProgressIndicator(value: progress),
            ],
          ],
        ),
      ),
    );
  }
}

class _ResultCard extends StatelessWidget {
  const _ResultCard({required this.result});

  final BwSummary result;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final r = result;
    final rows = <(String, String)>[
      if (r.sendMbps != null) ('Upload', _mbps(r.sendMbps!)),
      if (r.recvMbps != null) ('Download', _mbps(r.recvMbps!)),
      ('Transferred', _bytes(r.bytes.toInt())),
      ('Duration', '${(r.durationMs / 1000).toStringAsFixed(1)} s'),
      if (r.rttMs != null) ('RTT', '${r.rttMs!.toStringAsFixed(1)} ms'),
      if (r.retransmits != null) ('Retransmits', '${r.retransmits}'),
      if (r.udpLossPct != null)
        ('UDP loss', '${r.udpLossPct!.toStringAsFixed(2)}%'),
      if (r.udpJitterMs != null)
        ('UDP jitter', '${r.udpJitterMs!.toStringAsFixed(2)} ms'),
    ];
    return Card.outlined(
      margin: const EdgeInsets.only(top: 12),
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          children: [
            for (final (label, value) in rows)
              Padding(
                padding: const EdgeInsets.symmetric(vertical: 4),
                child: Row(
                  children: [
                    Expanded(
                      child: Text(label, style: theme.textTheme.bodyMedium),
                    ),
                    Text(
                      value,
                      style: theme.textTheme.titleSmall?.copyWith(
                        fontFeatures: const [FontFeature.tabularFigures()],
                      ),
                    ),
                  ],
                ),
              ),
          ],
        ),
      ),
    );
  }
}

/// Throughput per interval as a line with a labelled max.
class _ThroughputChart extends CustomPainter {
  _ThroughputChart({
    required this.values,
    required this.line,
    required this.grid,
    required this.label,
  });

  final List<double> values;
  final Color line;
  final Color grid;
  final TextStyle label;

  @override
  void paint(Canvas canvas, Size size) {
    final g = Paint()
      ..color = grid
      ..strokeWidth = 1;
    for (var i = 0; i <= 2; i++) {
      final y = size.height * i / 2;
      canvas.drawLine(Offset(0, y), Offset(size.width, y), g);
    }
    if (values.isEmpty) return;
    final top = math.max(1.0, values.reduce(math.max) * 1.15);
    final tp = TextPainter(
      text: TextSpan(text: _mbps(top), style: label),
      textDirection: TextDirection.ltr,
    )..layout();
    tp.paint(canvas, const Offset(2, 2));

    final n = math.max(values.length, 2);
    final path = Path();
    for (var i = 0; i < values.length; i++) {
      final x = size.width * i / (n - 1);
      final y = size.height * (1 - values[i] / top);
      i == 0 ? path.moveTo(x, y) : path.lineTo(x, y);
    }
    canvas.drawPath(
      path,
      Paint()
        ..color = line
        ..style = PaintingStyle.stroke
        ..strokeWidth = 2.5
        ..strokeJoin = StrokeJoin.round,
    );
  }

  @override
  bool shouldRepaint(_ThroughputChart old) => true;
}
