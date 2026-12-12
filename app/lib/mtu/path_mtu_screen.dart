import 'dart:async';

import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoIcons;
import 'package:material_ui/material_ui.dart';

import '../net/local_network.dart';
import '../net/net_engine.dart';
import '../target/target_screen.dart';
import '../ui/adaptive.dart';

/// Path MTU discovery: the largest packet that reaches the host without
/// fragmentation. The Rust core sends Echo Requests with Don't Fragment set
/// and reports every size it tried, so the log grows live.
class PathMtuScreen extends StatefulWidget {
  const PathMtuScreen({
    super.key,
    required this.engine,
    this.initialHost = '1.1.1.1',
    this.autoStart = false,
    this.max = 1500,
  });

  final NetEngine engine;
  final String initialHost;

  /// Start as soon as the screen opens (target screen).
  final bool autoStart;

  /// Largest packet size tried, in bytes.
  final int max;

  @override
  State<PathMtuScreen> createState() => _PathMtuScreenState();
}

enum _Phase { idle, running, done, stopped, failed }

class _PathMtuScreenState extends State<PathMtuScreen> {
  late final TextEditingController _host = TextEditingController(
    text: widget.initialHost,
  );
  _Phase _phase = _Phase.idle;
  String? _target;
  String? _error;
  final List<MtuProbe> _probes = [];
  PathMtu? _result;
  StreamSubscription<MtuEvent>? _sub;
  int _run = 0; // bumps on every start/stop so a stale run is ignored

  @override
  void initState() {
    super.initState();
    if (widget.autoStart) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _start();
      });
    }
  }

  @override
  void dispose() {
    _run++;
    _sub?.cancel();
    _host.dispose();
    super.dispose();
  }

  Future<void> _start() async {
    FocusScope.of(context).unfocus();
    final run = ++_run;
    await _sub?.cancel();
    setState(() {
      _probes.clear();
      _result = null;
      _error = null;
      _target = null;
      _phase = _Phase.running;
    });
    try {
      final ip = await widget.engine.resolve(_host.text);
      if (!mounted || run != _run) return;
      await explainLocalNetworkOnce(context, ip);
      if (!mounted || run != _run) return;
      setState(() => _target = ip);
      _sub = widget.engine
          .pathMtu(ip, max: widget.max)
          .listen(
            (e) {
              if (!mounted || run != _run) return;
              setState(() {
                if (e.probe case final p?) _probes.add(p);
                if (e.result case final r?) _result = r;
              });
            },
            onError: (Object e) => _fail(run, e),
            onDone: () {
              if (!mounted || run != _run) return;
              setState(
                () => _phase = _result != null ? _Phase.done : _Phase.stopped,
              );
            },
          );
    } catch (e) {
      _fail(run, e);
    }
  }

  void _fail(int run, Object e) {
    if (!mounted || run != _run) return;
    setState(() {
      _phase = _Phase.failed;
      _error = errorText(e);
    });
  }

  void _stop() {
    _run++;
    _sub?.cancel();
    _sub = null;
    setState(() => _phase = _Phase.stopped);
  }

  String get _status {
    final target = _target ?? widget.initialHost;
    final n = _probes.length;
    final sizes = '$n ${n == 1 ? 'size' : 'sizes'}';
    return switch (_phase) {
      _Phase.idle => 'Largest packet that reaches the host unfragmented',
      _Phase.running => 'Testing packet sizes to $target · $sizes',
      _Phase.done when _result?.mtu == null =>
        '$target does not answer pings, so its path MTU is unknown',
      _Phase.done => 'Path MTU to $target · $sizes tested',
      _Phase.stopped => 'Stopped after $sizes',
      _Phase.failed => 'Path MTU test failed',
    };
  }

  @override
  Widget build(BuildContext context) {
    final running = _phase == _Phase.running;
    final embedded = EmbeddedPage.of(context);
    final result = _result;
    final v6 = (_target ?? '').contains(':');

    return AdaptivePage(
      title: 'Path MTU',
      primary: running
          ? PrimaryAction(
              label: 'Stop',
              icon: Icons.stop,
              cupertinoIcon: CupertinoIcons.stop_fill,
              onPressed: _stop,
              stop: true,
            )
          : PrimaryAction(
              label: _phase == _Phase.idle ? 'Start' : 'Test again',
              icon: _phase == _Phase.idle ? Icons.play_arrow : Icons.refresh,
              cupertinoIcon: _phase == _Phase.idle
                  ? CupertinoIcons.play_fill
                  : CupertinoIcons.arrow_clockwise,
              onPressed: _start,
            ),
      children: [
        if (!embedded) ...[
          AdaptiveTextField(
            controller: _host,
            enabled: !running,
            label: 'Host or IP address',
            onSubmitted: (_) => running ? null : _start(),
          ),
          const SizedBox(height: 12),
        ],
        StatusLine(text: _status, busy: running),
        if (_error != null) ErrorNotice(_error!),
        if (result?.mtu case final mtu?) ...[
          _ResultCard(
            result: result!,
            mtu: mtu,
            v6: v6,
            max: widget.max,
            onRouter: (ip) =>
                showHopActions(context, engine: widget.engine, ip: ip),
          ),
          if (result.blackHole) _BlackHoleNotice(mtu: mtu),
        ],
        if (_probes.isNotEmpty)
          AdaptiveSection(
            header: 'Packet sizes tried',
            footer:
                'Sizes include the IP header. Each size gets two tries '
                'before it counts as lost.',
            children: [for (final p in _probes) _ProbeRow(probe: p)],
          ),
      ],
    );
  }
}

/// What a path MTU usually means; only for values that point at one cause.
String? typicalCause(int mtu, {required bool v6}) => switch (mtu) {
  1500 => 'Standard Ethernet size: no tunnel or PPPoE on the way',
  1492 => 'Typical of PPPoE (DSL, fibre)',
  1480 => 'Typical of an IPv6-in-IPv4 tunnel (6in4)',
  1476 => 'Typical of a GRE tunnel',
  1450 => 'Typical of a VXLAN overlay',
  1440 => 'Typical of WireGuard over IPv4',
  1420 => 'Typical of WireGuard',
  1400 => 'Typical of a VPN or IPsec tunnel',
  1280 when v6 => 'The IPv6 minimum: a tunnel or a cautious network',
  _ => null,
};

class _ResultCard extends StatelessWidget {
  const _ResultCard({
    required this.result,
    required this.mtu,
    required this.v6,
    required this.max,
    required this.onRouter,
  });

  final PathMtu result;
  final int mtu;
  final bool v6;
  final int max;
  final ValueChanged<String> onRouter;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final r = result;
    final cause = r.exact ? typicalCause(mtu, v6: v6) : null;
    final figures = TextStyle(
      fontFeatures: const [FontFeature.tabularFigures()],
    );
    final rows = <(String, String, VoidCallback?)>[
      if (r.tcpMss case final mss?) ('TCP MSS', '$mss bytes', null),
      if (r.reportedBy case final router?)
        ('Reported by', router, () => onRouter(router)),
      if (r.localLimit) ('Limit', 'This device\'s own link', null),
      ('Largest size tried', '$max bytes', null),
    ];
    return AdaptiveCard(
      highlight: true,
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(
              r.exact ? 'Path MTU' : 'Path MTU, at least',
              style: theme.textTheme.labelLarge,
            ),
            Text(
              '$mtu bytes',
              style: theme.textTheme.displaySmall?.merge(figures),
            ),
            if (cause != null)
              Text(
                cause,
                style: theme.textTheme.bodyMedium?.copyWith(
                  color: scheme.onSurfaceVariant,
                ),
              ),
            const SizedBox(height: 8),
            for (final (label, value, onTap) in rows)
              InkWell(
                onTap: onTap,
                child: Padding(
                  padding: const EdgeInsets.symmetric(vertical: 4),
                  child: Row(
                    children: [
                      Expanded(
                        child: Text(label, style: theme.textTheme.bodyMedium),
                      ),
                      Text(
                        value,
                        style: theme.textTheme.titleSmall
                            ?.merge(figures)
                            .copyWith(
                              color: onTap == null ? null : scheme.primary,
                            ),
                      ),
                    ],
                  ),
                ),
              ),
          ],
        ),
      ),
    );
  }
}

class _BlackHoleNotice extends StatelessWidget {
  const _BlackHoleNotice({required this.mtu});

  final int mtu;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    return AdaptiveCard(
      margin: const EdgeInsets.only(top: 4, bottom: 12),
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            AdaptiveIcon(
              Icons.warning_amber_rounded,
              CupertinoIcons.exclamationmark_triangle,
              color: scheme.error,
            ),
            const SizedBox(width: 12),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    'Black hole: larger packets vanish silently',
                    style: theme.textTheme.titleSmall,
                  ),
                  const SizedBox(height: 4),
                  Text(
                    'A router drops packets over $mtu bytes without '
                    'reporting it (its ICMP messages are filtered). '
                    'Connections that send large packets can hang after '
                    'connecting. Lowering the MTU or clamping the TCP MSS '
                    'on your router works around it.',
                    style: theme.textTheme.bodyMedium,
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

class _ProbeRow extends StatelessWidget {
  const _ProbeRow({required this.probe});

  final MtuProbe probe;

  @override
  Widget build(BuildContext context) {
    final p = probe;
    final detail = switch (p.kind) {
      MtuProbeKind.reply => 'Passes',
      MtuProbeKind.tooBig => [
        'Too big',
        if (p.from != null)
          p.reportedMtu == null
              ? 'reported by ${p.from}'
              : '${p.from} reports MTU ${p.reportedMtu}',
      ].join(' · '),
      MtuProbeKind.localTooBig => 'Too big for this device\'s link',
      MtuProbeKind.timeout => 'No answer',
      MtuProbeKind.unreachable => 'Unreachable from ${p.from}',
      MtuProbeKind.known =>
        'Not sent: the system already knows the path MTU is '
            '${p.reportedMtu}',
    };
    return AdaptiveTile(
      icon: switch (p.kind) {
        MtuProbeKind.reply => const AdaptiveIcon(
          Icons.check_circle_outline,
          CupertinoIcons.check_mark_circled,
        ),
        MtuProbeKind.timeout => const AdaptiveIcon(
          Icons.timer_off_outlined,
          CupertinoIcons.timer,
        ),
        MtuProbeKind.known => const AdaptiveIcon(
          Icons.info_outline,
          CupertinoIcons.info,
        ),
        _ => const AdaptiveIcon(Icons.block, CupertinoIcons.nosign),
      },
      title: '${p.size} bytes',
      subtitle: detail,
      trailing: p.rttMs == null
          ? null
          : Text('${p.rttMs!.toStringAsFixed(1)} ms'),
    );
  }
}
