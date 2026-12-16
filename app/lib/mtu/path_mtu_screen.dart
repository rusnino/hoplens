import 'dart:async';

import 'package:cupertino_ui/cupertino_ui.dart'
    show CupertinoColors, CupertinoIcons;
import 'package:material_ui/material_ui.dart';

import '../net/local_network.dart';
import '../net/net_engine.dart';
import '../target/hop_inspector.dart';
import '../target/target_screen.dart';
import '../target/ip_version.dart';
import '../ui/live.dart';
import '../ui/numbers.dart';
import '../ui/adaptive.dart';

/// Path MTU discovery: the largest packet that reaches the host without
/// fragmentation. The Rust core sends Echo Requests with Don't Fragment set
/// and reports every size it tried, so the log grows live.
class PathMtuScreen extends StatefulWidget {
  const PathMtuScreen({
    super.key,
    required this.engine,
    this.initialHost = '1.1.1.1',
    this.family = IpFamily.auto,
    this.autoStart = false,
    this.max = 1500,
  });

  final NetEngine engine;
  final String initialHost;

  /// IP version to probe [initialHost] over (chosen on the target screen).
  final IpFamily family;

  /// Start as soon as the screen opens (target screen).
  final bool autoStart;

  /// Largest packet size tried, in bytes.
  final int max;

  @override
  State<PathMtuScreen> createState() => _PathMtuScreenState();
}

enum _Phase { idle, running, done, stopped, failed }

class _PathMtuScreenState extends State<PathMtuScreen>
    with LiveTool, HopInspecting {
  @override
  NetEngine get inspectEngine => widget.engine;

  /// IP version for the host typed here (the target screen passes its own).
  late IpFamily _family = widget.family;

  late final TextEditingController _host = TextEditingController(
    text: widget.initialHost,
  );
  _Phase _phase = _Phase.idle;

  @override
  bool get liveRunning => _phase == _Phase.running;

  @override
  String get liveLabel => 'Path MTU · ${_host.text.trim()}';

  @override
  String get liveStatus => _status;

  @override
  void liveStop() => _stop();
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
      final ip = await widget.engine.resolve(_host.text, family: _family);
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
      side: hopSide(),
      actions: [
        if (!embedded)
          ipVersionAction(
            context,
            family: _family,
            onChanged: running ? null : (f) => setState(() => _family = f),
          ),
      ],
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
            helper: ipVersionHelper(_family),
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
            engine: widget.engine,
            result: result!,
            mtu: mtu,
            v6: v6,
            onRouter: (ip) => inspectHop(ip: ip),
          ),
          if (result.blackHole)
            _BlackHoleNotice(
              engine: widget.engine,
              mtu: mtu,
              linkMtu: result.linkMtu,
              trace: result.blackHoleTrace,
              onRouter: (ip) => inspectHop(ip: ip),
            ),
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
  9216 => 'Jumbo frames, the largest size many switches take',
  9000 => 'Jumbo frames: the usual size for a storage or server network',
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
    required this.engine,
    required this.result,
    required this.mtu,
    required this.v6,
    required this.onRouter,
  });

  final NetEngine engine;
  final PathMtu result;
  final int mtu;
  final bool v6;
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
      if (r.linkMtu case final link?)
        ('This device\'s link', '$link bytes (jumbo)', null),
      ('Largest size tried', '${r.largestTried} bytes', null),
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
              HopMenu(
                engine: engine,
                ip: onTap == null ? null : value,
                child: InkWell(
                  onTap: onTap,
                  child: Padding(
                    padding: const EdgeInsets.symmetric(vertical: 4),
                    // Label left, value right; the value goes under the label
                    // when both do not fit (a small phone, large text). The
                    // full width, for the value to reach the right edge.
                    child: SizedBox(
                      width: double.infinity,
                      child: Wrap(
                        alignment: WrapAlignment.spaceBetween,
                        crossAxisAlignment: WrapCrossAlignment.center,
                        spacing: 12,
                        children: [
                          Text(label, style: theme.textTheme.bodyMedium),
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
                ),
              ),
          ],
        ),
      ),
    );
  }
}

/// Where large packets vanish, in one sentence, from the hop-by-hop probes.
String blackHoleWhere(BlackHoleHops t) {
  final lost = t.lostAt;
  if (lost == null) {
    return 'Where they vanish could not be told: the routers on the way '
        'do not answer.';
  }
  final at = t.hops.where((h) => h.ttl == lost).firstOrNull;
  final next = at == null
      ? 'hop $lost'
      : at.isTarget
      ? 'the target (hop $lost)'
      : 'hop $lost${at.router == null ? '' : ' (${at.router})'}';
  final size = 'Packets of ${t.large} bytes';
  final reached = t.reachedTtl;
  if (reached == null && (at?.isTarget ?? false)) {
    // The target is on this device's own network: no router in between.
    return '$size do not reach the target on your own network: a switch '
        'on the way or the target\'s own link drops them.';
  }
  if (reached == null) {
    return '$size do not reach even hop 1, ${at?.router ?? 'your router'}: '
        'your own router or its link drops them.';
  }
  final between = lost - reached > 1
      ? ' The hops between do not answer, so the drop is somewhere from '
            'hop $reached to hop $lost.'
      : '';
  return '$size reach ${t.reachedBy} (hop $reached) and vanish before '
      '$next.$between';
}

class _BlackHoleNotice extends StatelessWidget {
  const _BlackHoleNotice({
    required this.engine,
    required this.mtu,
    this.linkMtu,
    required this.trace,
    required this.onRouter,
  });

  final NetEngine engine;
  final int mtu;

  /// Jumbo frames were tried on the LAN: this device's link MTU.
  final int? linkMtu;

  /// Hop by hop: how far large packets get (null on iOS over IPv6, where
  /// apps cannot set Don't Fragment).
  final BlackHoleHops? trace;
  final ValueChanged<String> onRouter;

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
                    linkMtu == null
                        ? 'Black hole: larger packets vanish silently'
                        : 'Jumbo frames do not get through',
                    style: theme.textTheme.titleSmall,
                  ),
                  const SizedBox(height: 4),
                  Text(switch (linkMtu) {
                    null =>
                      'A router drops packets over $mtu bytes without '
                          'reporting it (its ICMP messages are filtered). '
                          'Connections that send large packets can hang '
                          'after connecting. Lowering the MTU or clamping '
                          'the TCP MSS on your router works around it.',
                    final link =>
                      'This device\'s link takes $link bytes, but packets '
                          'over $mtu bytes vanish on the way without a '
                          'report: a switch, or the target\'s own link, '
                          'does not take jumbo frames. Large transfers '
                          'between hosts set to jumbo frames can hang. Turn '
                          'on jumbo frames on the switch and the target, '
                          'or set the hosts back to $mtu.',
                  }, style: theme.textTheme.bodyMedium),
                  if (trace case final t?) ...[
                    const SizedBox(height: 8),
                    Text(blackHoleWhere(t), style: theme.textTheme.bodyMedium),
                    const SizedBox(height: 4),
                    for (final h in t.hops)
                      _BlackHoleHop(
                        engine: engine,
                        hop: h,
                        large: t.large,
                        onRouter: onRouter,
                      ),
                  ],
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// One hop: its router, and whether the large packet got there.
class _BlackHoleHop extends StatelessWidget {
  const _BlackHoleHop({
    required this.engine,
    required this.hop,
    required this.large,
    required this.onRouter,
  });

  final NetEngine engine;
  final MtuHop hop;
  final int large;
  final ValueChanged<String> onRouter;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final apple = isApple(context);
    final h = hop;
    final who = h.isTarget ? 'target' : h.router ?? 'no reply';
    final (icon, word, color) = !h.smallAnswered
        ? (
            apple ? CupertinoIcons.minus : Icons.remove,
            'not answering',
            scheme.onSurfaceVariant,
          )
        : h.largeReached
        ? (
            apple ? CupertinoIcons.checkmark_alt : Icons.check,
            '$large bytes pass',
            apple
                ? CupertinoColors.systemGreen.resolveFrom(context)
                : Colors.green.shade700,
          )
        : (
            apple ? CupertinoIcons.xmark : Icons.close,
            '$large bytes lost',
            scheme.error,
          );
    final router = h.router;
    return HopMenu(
      engine: engine,
      ttl: h.ttl,
      ip: router,
      child: MergeSemantics(
        child: InkWell(
          onTap: router == null ? null : () => onRouter(router),
          child: Padding(
            padding: const EdgeInsets.symmetric(vertical: 3),
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                SizedBox(
                  width: 28,
                  child: Text(
                    '${h.ttl}',
                    style: theme.textTheme.bodySmall?.copyWith(
                      color: scheme.onSurfaceVariant,
                      fontFeatures: const [FontFeature.tabularFigures()],
                    ),
                  ),
                ),
                Expanded(
                  child: Wrap(
                    // At large text the status goes under the router.
                    alignment: WrapAlignment.spaceBetween,
                    spacing: 8,
                    children: [
                      Text(
                        who,
                        style: theme.textTheme.bodySmall?.copyWith(
                          color: router == null
                              ? scheme.onSurfaceVariant
                              : null,
                          fontStyle: router == null && !h.isTarget
                              ? FontStyle.italic
                              : null,
                        ),
                      ),
                      Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Icon(icon, size: 16, color: color),
                          const SizedBox(width: 4),
                          Flexible(
                            child: Text(word, style: theme.textTheme.bodySmall),
                          ),
                        ],
                      ),
                    ],
                  ),
                ),
              ],
            ),
          ),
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
      trailing: p.rttMs == null ? null : Figure(msText(p.rttMs)),
    );
  }
}
