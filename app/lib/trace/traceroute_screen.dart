import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoIcons;
import 'package:material_ui/material_ui.dart';

import '../history/history_store.dart';
import '../net/local_network.dart';
import '../net/run_network.dart';
import '../net/net_engine.dart';
import '../net/path_verdict.dart';
import '../share/hops.dart';
import '../share/report.dart';
import '../share/share_report.dart';
import '../target/hop_inspector.dart';
import '../target/target_screen.dart';
import '../target/ip_version.dart';
import '../ui/live.dart';
import '../ui/numbers.dart';
import '../ui/adaptive.dart';
import 'geo.dart';
import 'path_graph.dart';
import 'path_graph_view.dart';
import 'trace_map.dart';
import '../ui/verdict_card.dart';

/// Destination port of UDP traces (closed on nearly every host, so the
/// target answers Port Unreachable).
const udpTracePort = 33434;

/// What a trace follows through load balancers.
enum TraceMode {
  /// Paris traceroute: one flow for the whole trace, so one consistent path.
  single('Single path'),

  /// Multipath discovery: enough flows per hop to find every router of
  /// every load-balanced path.
  all('All paths');

  const TraceMode(this.label);

  final String label;
}

/// Hop-by-hop traceroute over ICMP (or UDP on Android). Each TTL is probed
/// in parallel by the Rust core; the loop lives here so the list grows live and Stop works between hops.
class TracerouteScreen extends StatefulWidget {
  const TracerouteScreen({
    super.key,
    required this.engine,
    this.initialHost = '1.1.1.1',
    this.family = IpFamily.auto,
    this.initialHops,
    this.initialMode = TraceMode.single,
    this.maxHops = 30,
    this.probesPerHop = 3,
    this.autoStart = false,
  });

  final NetEngine engine;
  final String initialHost;

  /// IP version to probe [initialHost] over (chosen on the target screen).
  final IpFamily family;

  /// Pre-filled hops (used for screenshots).
  final List<TraceHop>? initialHops;
  final TraceMode initialMode;
  final int maxHops;
  final int probesPerHop;

  /// Start tracing as soon as the screen opens (target screen).
  final bool autoStart;

  @override
  State<TracerouteScreen> createState() => _TracerouteScreenState();
}

enum _Phase { idle, running, done, stopped, failed }

class _TracerouteScreenState extends State<TracerouteScreen>
    with RecordsNetwork, LiveTool, HopInspecting {
  @override
  NetEngine get inspectEngine => widget.engine;

  /// IP version for the host typed here (the target screen passes its own).
  late IpFamily _family = widget.family;

  late final TextEditingController _host = TextEditingController(
    text: widget.initialHost,
  );
  late TraceMode _mode = widget.initialMode;

  /// ICMP, or UDP where the platform reports ICMP errors to UDP sockets.
  TraceProtocol _protocol = TraceProtocol.icmp;
  late final List<TraceHop> _hops = [...?widget.initialHops];

  /// Hops of an "all paths" trace.
  final List<MultipathHop> _paths = [];
  late _Phase _phase = _hops.any((h) => h.isFinal) ? _Phase.done : _Phase.idle;
  String? _target;
  String? _error;
  int _run = 0; // bumps on every start/stop so a stale loop exits

  /// Reverse DNS + ASN per responding address, filled in asynchronously.
  final Map<String, HopInfo> _info = {};

  /// The map data (countries of addresses), once loaded.
  Geo? _geo = Geo.ready;
  final Set<String> _asked = {};

  @override
  bool get liveRunning => _phase == _Phase.running;

  @override
  String get liveLabel => 'Traceroute · ${_host.text.trim()}';

  @override
  String get liveStatus => _status;

  @override
  void liveStop() => _stop();

  @override
  void initState() {
    super.initState();
    if (_geo == null) {
      Geo.load().then((geo) {
        if (mounted && geo != null) setState(() => _geo = geo);
      });
    }
    for (final hop in _hops) {
      _enrich(hop.responders);
    }
    if (widget.autoStart && _hops.isEmpty) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _start();
      });
    }
  }

  void _enrich(Iterable<String> addresses) {
    for (final ip in addresses) {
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

  int get _length => _mode == TraceMode.all ? _paths.length : _hops.length;

  bool get _reached => _mode == TraceMode.all
      ? _paths.isNotEmpty && _paths.last.isFinal
      : _hops.isNotEmpty && _hops.last.isFinal;

  Future<void> _start() async {
    noteNetwork(widget.engine);
    FocusScope.of(context).unfocus();
    final run = ++_run;
    final mode = _mode;
    final protocol = _protocol;
    setState(() {
      _hops.clear();
      _paths.clear();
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

      // One flow (single path) or a block of flows (all paths), the same at
      // every TTL, so each flow keeps to one path through load balancers.
      final flow = widget.engine.flowBase(
        count: mode == TraceMode.all ? 32 : 1,
      );
      var seq = 1;
      for (var ttl = 1; ttl <= widget.maxHops; ttl++) {
        final bool last;
        if (mode == TraceMode.all) {
          final hop = await widget.engine.traceHopMultipath(
            ip,
            ttl: ttl,
            firstSeq: seq,
            flowBase: flow,
            protocol: protocol,
          );
          seq += hop.sent;
          if (!mounted || run != _run) return;
          setState(() => _paths.add(hop));
          _enrich(hop.routers.map((r) => r.address));
          last = hop.isFinal;
        } else {
          final hop = await widget.engine.traceHop(
            ip,
            ttl: ttl,
            firstSeq: seq,
            probes: widget.probesPerHop,
            flow: flow,
            protocol: protocol,
          );
          seq += widget.probesPerHop;
          if (!mounted || run != _run) return;
          setState(() => _hops.add(hop));
          _enrich(hop.responders);
          last = hop.isFinal;
        }
        if (last) break;
      }
      if (mounted && run == _run) {
        setState(() => _phase = _Phase.done);
        saveToHistory(_report(), engine: widget.engine);
        final verdict = _verdict();
        if (verdict != null) verdictHaptic(context, [verdict.severity]);
      }
    } catch (e) {
      if (!mounted || run != _run) return;
      setState(() {
        _phase = _Phase.failed;
        _error = errorText(e);
      });
    }
  }

  void _stop() {
    _run++;
    setState(() => _phase = _Phase.stopped);
    if (_length > 0) saveToHistory(_report(), engine: widget.engine);
  }

  /// Switching mode or protocol traces again, unless nothing ran yet.
  void _setMode(TraceMode mode) => _restart(() => _mode = mode);

  void _setProtocol(TraceProtocol p) => _restart(() => _protocol = p);

  void _restart(VoidCallback change) {
    final mode = _mode;
    final protocol = _protocol;
    change();
    if (_mode == mode && _protocol == protocol) return;
    final again = _phase != _Phase.idle;
    _run++;
    setState(() {
      _hops.clear();
      _paths.clear();
      _error = null;
      _phase = _Phase.idle;
    });
    if (again) _start();
  }

  /// "up to 2 paths" when some hop has several routers.
  String get _widthNote {
    var width = 1;
    for (final h in _paths) {
      if (h.routers.length > width) width = h.routers.length;
    }
    return width > 1 ? ' · up to $width paths' : ' · one path';
  }

  String get _status {
    final target = _target ?? widget.initialHost;
    final all = _mode == TraceMode.all;
    final n = _length;
    final hops = '$n ${n == 1 ? 'hop' : 'hops'}';
    return switch (_phase) {
      _Phase.idle when _protocol == TraceProtocol.udp =>
        'Over UDP to port $udpTracePort, as games, calls and QUIC travel',
      _Phase.idle when all =>
        'Every router of every load-balanced path, hop by hop',
      _Phase.idle => 'Every router on the path to the host, hop by hop',
      _Phase.running when all => 'Tracing all paths to $target · hop ${n + 1}',
      _Phase.running => 'Tracing $target · hop ${n + 1}',
      _Phase.done when _reached && all => '$target reached in $hops$_widthNote',
      _Phase.done when _reached => '$target reached in $hops',
      _Phase.done => 'No answer from $target within ${widget.maxHops} hops',
      _Phase.stopped => 'Stopped after $hops',
      _Phase.failed => 'Trace failed',
    };
  }

  /// " · UDP" after the summary of a UDP trace.
  String get _via => _protocol == TraceProtocol.udp ? ' · UDP' : '';

  /// The verdict on a finished single-path trace ([judgePath]).
  PathVerdict? _verdict() {
    if (_mode == TraceMode.all || _phase != _Phase.done || _hops.isEmpty) {
      return null;
    }
    return judgePath(
      [
        for (final h in _hops)
          (
            ttl: h.ttl,
            sent: h.probes.length,
            lost: h.probes.where((p) => p.rttMs == null).length,
            avgMs: h.avgMs,
          ),
      ],
      targetTtl: _hops.where((h) => h.isFinal).firstOrNull?.ttl,
      name: (ttl) {
        final ip = _hops
            .where((h) => h.ttl == ttl)
            .firstOrNull
            ?.responders
            .firstOrNull;
        if (ip == null) return 'no reply';
        final as = asCell(_info[ip]).split(' ').first;
        return as.isEmpty ? ip : '$ip, $as';
      },
    );
  }

  Report _report() {
    final all = _mode == TraceMode.all;
    final verdict = _verdict();
    final facts = [
      if (_target != null) ('Address', _target!),
      ('Mode', _mode.label),
      if (_protocol == TraceProtocol.udp)
        ('Protocol', 'UDP to port $udpTracePort'),
      ('Result', _status),
      if (verdict != null) ('Verdict', verdict.headline),
    ];
    String probeKind(ProbeResult p) => switch (p.kind) {
      ProbeKind.echoReply => 'reply',
      ProbeKind.timeExceeded => 'ttl_exceeded',
      ProbeKind.unreachable => 'unreachable',
      ProbeKind.timeout => 'timeout',
    };
    if (all) {
      return Report(
        tool: 'traceroute',
        title: 'Traceroute',
        target: _host.text.trim(),
        appVersion: widget.engine.appVersion,
        network: runNetwork,
        summary: '$_status · all paths$_via',
        facts: facts,
        // The image draws the Paths graph above the router table.
        chart: switch (buildPathGraph(_paths)) {
          final g when g.branches => PathGraphView(graph: g),
          _ => null,
        },
        chartOwnHeight: true,
        table: ReportTable(
          columns: const [
            ReportColumn('#', numeric: true),
            ReportColumn('Router', wide: true),
            ReportColumn('AS'),
            ReportColumn('Flows', numeric: true),
            ReportColumn('Avg, ms', numeric: true),
          ],
          rows: [
            for (final h in _paths)
              if (h.routers.isEmpty)
                ['${h.ttl}', '*', '', '0/${h.sent}', '—']
              else
                for (final (i, r) in h.routers.indexed)
                  [
                    i == 0 ? '${h.ttl}' : '',
                    hostCell(r.address, _info[r.address]),
                    asCell(_info[r.address]),
                    '${r.flows.length}/${h.sent}',
                    reportMs(r.avgMs),
                  ],
          ],
        ),
        imageTable: ReportTable(
          columns: const [
            ReportColumn('#', numeric: true),
            ReportColumn('Router', wide: true),
            ReportColumn('Flows', numeric: true),
            ReportColumn('Avg, ms', numeric: true),
          ],
          rows: [
            for (final h in _paths)
              if (h.routers.isEmpty)
                ['${h.ttl}', '*', '0/${h.sent}', '—']
              else
                for (final (i, r) in h.routers.indexed)
                  [
                    i == 0 ? '${h.ttl}' : '',
                    hostLines(r.address, _info[r.address]),
                    '${r.flows.length}/${h.sent}',
                    reportMs(r.avgMs),
                  ],
          ],
        ),
        json: {
          'address': _target,
          'mode': 'all_paths',
          // Routers linked by the flows that went through both (the graph).
          'links': [
            for (final l in buildPathGraph(_paths).links)
              {
                'from': {'ttl': l.from.ttl, 'address': l.from.address},
                'to': {'ttl': l.to.ttl, 'address': l.to.address},
                'flows': l.flows,
              },
          ],
          'hops': [
            for (final h in _paths)
              {
                'ttl': h.ttl,
                'final': h.isFinal,
                'sent': h.sent,
                'lost': h.lost,
                'routers': [
                  for (final r in h.routers)
                    {
                      'address': r.address,
                      ...hopInfoJson(_info[r.address]),
                      ..._country(r.address),
                      'flows': r.flows.toList(),
                      'avg_ms': jsonMs(r.avgMs),
                      'target': r.isTarget,
                    },
                ],
              },
          ],
        },
      );
    }
    List<String> row(TraceHop h) {
      final rtts = [
        for (final p in h.probes)
          if (p.rttMs != null) p.rttMs!,
      ]..sort();
      final first = h.responders.firstOrNull;
      return [
        '${h.ttl}',
        h.responders.isEmpty
            ? '*'
            : [for (final ip in h.responders) hostCell(ip, _info[ip])]
                  .join(', '),
        asCell(first == null ? null : _info[first]),
        '${h.lossPct.toStringAsFixed(0)}%',
        reportMs(rtts.firstOrNull),
        reportMs(h.avgMs),
        reportMs(rtts.lastOrNull),
      ];
    }

    return Report(
      tool: 'traceroute',
      title: 'Traceroute',
      target: _host.text.trim(),
      appVersion: widget.engine.appVersion,
      network: runNetwork,
      summary: verdict == null
          ? '$_status$_via'
          : '$_status$_via · ${verdict.headline}',
      facts: facts,
      table: ReportTable(
        columns: const [
          ReportColumn('#', numeric: true),
          ReportColumn('Host', wide: true),
          ReportColumn('AS'),
          ReportColumn('Loss', numeric: true),
          ReportColumn('Best', numeric: true),
          ReportColumn('Avg', numeric: true),
          ReportColumn('Worst', numeric: true),
        ],
        rows: [for (final h in _hops) row(h)],
      ),
      imageTable: ReportTable(
        columns: const [
          ReportColumn('#', numeric: true),
          ReportColumn('Host', wide: true),
          ReportColumn('Loss', numeric: true),
          ReportColumn('Best', numeric: true),
          ReportColumn('Avg', numeric: true),
          ReportColumn('Worst', numeric: true),
        ],
        rows: [
          for (final h in _hops)
            [
              for (final (i, cell) in row(h).indexed)
                if (i == 1)
                  h.responders.isEmpty
                      ? '*'
                      : [
                          for (final ip in h.responders)
                            hostLines(ip, _info[ip]),
                        ].join('\n')
                else if (i != 2)
                  cell,
            ],
        ],
      ),
      notes: [if (verdict?.detail != null) verdict!.detail!],
      json: {
        'address': _target,
        'mode': 'single_path',
        if (verdict != null) 'verdict': verdict.toJson(),
        'hops': [
          for (final h in _hops)
            {
              'ttl': h.ttl,
              'final': h.isFinal,
              'loss_pct': jsonMs(h.lossPct),
              'avg_ms': jsonMs(h.avgMs),
              'responders': [
                for (final ip in h.responders)
                  {'address': ip, ...hopInfoJson(_info[ip]), ..._country(ip)},
              ],
              'probes': [
                for (final p in h.probes)
                  {
                    'result': probeKind(p),
                    'from': p.from,
                    'rtt_ms': jsonMs(p.rttMs),
                  },
              ],
            },
        ],
      },
    );
  }

  /// The trace on the map: its hops' countries, if any is known.
  TracePlaces? _places() {
    final geo = _geo;
    if (geo == null) return null;
    final places = placeTrace(geo, [
      if (_mode == TraceMode.all)
        for (final h in _paths)
          (
            ttl: h.ttl,
            addresses: h.routers.map((r) => r.address),
            target: h.isFinal,
          )
      else
        for (final h in _hops)
          (ttl: h.ttl, addresses: h.responders, target: h.isFinal),
    ]);
    return places.stops.isEmpty ? null : places;
  }

  /// `"country": "DE"` for an address the map places.
  Map<String, Object> _country(String ip) => switch (_geo?.countryOf(ip)) {
    final c? => {'country': c},
    null => const {},
  };

  void _actions(int ttl, String ip, {int paths = 1}) =>
      inspectHop(ttl: ttl, ip: ip, info: _info[ip], paths: paths);

  @override
  Widget build(BuildContext context) {
    final running = _phase == _Phase.running;
    final verdict = _verdict();
    final embedded = EmbeddedPage.of(context);
    final graph = _mode == TraceMode.all ? buildPathGraph(_paths) : null;
    final places = _places();

    return AdaptivePage(
      title: 'Traceroute',
      side: hopSide(info: (ip) => _info[ip]),
      actions: [
        if (!embedded)
          ipVersionAction(
            context,
            family: _family,
            onChanged: running ? null : (f) => setState(() => _family = f),
          ),
        shareAction(context, enabled: _length > 0, report: _report),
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
              label: _length == 0 ? 'Start' : 'Trace again',
              icon: _length == 0 ? Icons.play_arrow : Icons.refresh,
              cupertinoIcon: _length == 0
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
        AdaptiveSegmented<TraceMode>(
          title: 'Paths',
          segments: {for (final m in TraceMode.values) m: m.label},
          selected: _mode,
          onChanged: _setMode,
        ),
        // iOS gives UDP sockets no Time Exceeded: ICMP only there.
        if (widget.engine.udpTraceSupported && !isApple(context)) ...[
          const SizedBox(height: 8),
          AdaptiveSegmented<TraceProtocol>(
            title: 'Probes',
            segments: const {
              TraceProtocol.icmp: 'ICMP',
              TraceProtocol.udp: 'UDP',
            },
            selected: _protocol,
            onChanged: _setProtocol,
          ),
        ],
        const SizedBox(height: 8),
        StatusLine(text: _status, busy: running),
        if (_error != null) ErrorNotice(_error!),
        if (verdict != null) VerdictCard(verdict),
        if (_mode == TraceMode.single)
          for (final hop in _hops)
            HopMenu(
              engine: widget.engine,
              ttl: hop.ttl,
              ip: hop.responders.firstOrNull,
              info: _info[hop.responders.firstOrNull],
              paths: hop.responders.length,
              child: _HopTile(
                hop: hop,
                info: _info,
                limited: verdict?.of(hop.ttl) == HopLoss.limited,
                selected: inspected(hop.ttl, hop.responders.firstOrNull),
                onTap: hop.responders.isEmpty
                    ? null
                    : () => _actions(
                        hop.ttl,
                        hop.responders.first,
                        paths: hop.responders.length,
                      ),
              ),
            )
        else ...[
          if (graph != null && graph.branches)
            _PathGraphCard(
              graph: graph,
              onRouter: (n) => _actions(
                n.ttl,
                n.address!,
                paths: graph.levels[n.level].length,
              ),
              routerMenu: (n, cell) => HopMenu(
                engine: widget.engine,
                ttl: n.ttl,
                ip: n.address,
                info: _info[n.address],
                paths: graph.levels[n.level].length,
                child: cell,
              ),
            ),
          for (final hop in _paths)
            _PathHopTile(
              engine: widget.engine,
              hop: hop,
              info: _info,
              onRouter: (ip) =>
                  _actions(hop.ttl, ip, paths: hop.routers.length),
            ),
        ],
        if (places != null) TraceMapCard(geo: _geo!, places: places),
      ],
    );
  }
}

/// The diamonds of an all-paths trace, above its hop list.
class _PathGraphCard extends StatelessWidget {
  const _PathGraphCard({
    required this.graph,
    required this.onRouter,
    required this.routerMenu,
  });

  final PathGraph graph;
  final void Function(GraphNode node) onRouter;
  final Widget Function(GraphNode node, Widget cell) routerMenu;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return AdaptiveCard(
      child: Padding(
        padding: const EdgeInsets.all(12),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text('Paths', style: theme.textTheme.titleSmall),
            const SizedBox(height: 8),
            PathGraphView(
              graph: graph,
              onRouter: onRouter,
              routerMenu: routerMenu,
            ),
            const SizedBox(height: 4),
            Text(
              'Lines join routers that the same flows went through, one hop '
              'after the other; thicker = more flows. * = no reply. Tap a '
              'router for its actions; touch and hold for who runs it.',
              style: theme.textTheme.bodySmall?.copyWith(
                color: theme.colorScheme.onSurfaceVariant,
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// One probe's time without the unit; "*" for no answer, as traceroute.
String _ms(double? v) => v == null ? '*' : formatFigure(v);

/// TTL badge at the start of a hop row.
class _TtlBadge extends StatelessWidget {
  const _TtlBadge({required this.ttl, required this.isFinal});

  final int ttl;
  final bool isFinal;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    return CircleAvatar(
      radius: 14,
      backgroundColor: isFinal
          ? scheme.primary
          : scheme.surfaceContainerHighest,
      child: Text(
        '$ttl',
        style: theme.textTheme.labelMedium?.copyWith(
          color: isFinal ? scheme.onPrimary : scheme.onSurfaceVariant,
        ),
      ),
    );
  }
}

/// Address with its reverse name and origin AS, once known.
class _Address extends StatelessWidget {
  const _Address({required this.ip, required this.info});

  final String ip;
  final HopInfo? info;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(ip, style: theme.textTheme.bodyLarge),
        if (info?.hostname case final host?)
          Text(
            host,
            style: theme.textTheme.bodySmall,
            overflow: TextOverflow.ellipsis,
          ),
        if (info?.asn case final asn?)
          Text(
            ['AS${asn.asn}', if (asn.asName != null) asn.asName!].join(' · '),
            style: theme.textTheme.bodySmall?.copyWith(
              color: theme.colorScheme.secondary,
            ),
            overflow: TextOverflow.ellipsis,
          ),
      ],
    );
  }
}

class _NoReply extends StatelessWidget {
  const _NoReply();

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Text(
      'no reply',
      style: theme.textTheme.bodyLarge?.copyWith(
        color: theme.colorScheme.onSurfaceVariant,
        fontStyle: FontStyle.italic,
      ),
    );
  }
}

class _HopTile extends StatelessWidget {
  const _HopTile({
    required this.hop,
    required this.info,
    this.limited = false,
    this.selected = false,
    this.onTap,
  });

  final TraceHop hop;

  /// Its details are beside the list.
  final bool selected;
  final Map<String, HopInfo> info;

  /// The hop's loss is only ICMP rate limiting (see [judgePath]).
  final bool limited;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final silent = hop.responders.isEmpty;
    final lossy = hop.lossPct > 0 && !silent;
    final probes = hop.probes.every((p) => p.rttMs == null)
        ? '*  *  *'
        : '${[for (final p in hop.probes) _ms(p.rttMs)].join('  ')} ms';
    final stacked = largeText(context);
    final figures = Column(
      crossAxisAlignment: stacked
          ? CrossAxisAlignment.start
          : CrossAxisAlignment.end,
      children: [
        Figure(
          silent ? '—' : msText(hop.avgMs),
          style: theme.textTheme.titleSmall,
        ),
        if (lossy)
          Text(
            limited
                ? '${lossText(hop.lossPct)} · ICMP limit'
                : '${lossText(hop.lossPct)} loss',
            style: theme.textTheme.bodySmall?.copyWith(
              color: limited ? scheme.onSurfaceVariant : scheme.error,
            ),
          ),
      ],
    );

    return AdaptiveCard(
      highlight: hop.isFinal,
      selected: selected,
      child: InkWell(
        onTap: onTap,
        borderRadius: BorderRadius.circular(12),
        child: Padding(
          padding: const EdgeInsets.fromLTRB(12, 10, 12, 10),
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              _TtlBadge(ttl: hop.ttl, isFinal: hop.isFinal),
              const SizedBox(width: 12),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    if (silent)
                      const _NoReply()
                    else
                      for (final r in hop.responders)
                        _Address(ip: r, info: info[r]),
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
                    if (stacked) figures,
                  ],
                ),
              ),
              if (!stacked) figures,
            ],
          ),
        ),
      ),
    );
  }
}

/// One TTL of an "all paths" trace: every router that answered, with the
/// share of flows that went through it.
class _PathHopTile extends StatelessWidget {
  const _PathHopTile({
    required this.engine,
    required this.hop,
    required this.info,
    required this.onRouter,
  });

  final MultipathHop hop;
  final Map<String, HopInfo> info;
  final NetEngine engine;
  final ValueChanged<String> onRouter;

  /// A router: address on the left, time and share of flows on the right;
  /// at large text the figures go under the address (no room beside it).
  Widget _routerRow(
    BuildContext context,
    PathRouter r, {
    required bool balanced,
  }) {
    final theme = Theme.of(context);
    final address = _Address(ip: r.address, info: info[r.address]);
    final time = Figure(msText(r.avgMs), style: theme.textTheme.titleSmall);
    final share = balanced
        ? Text(
            '${r.flows.length} of ${hop.sent} flows',
            style: theme.textTheme.bodySmall?.copyWith(
              color: theme.colorScheme.onSurfaceVariant,
              fontFeatures: const [FontFeature.tabularFigures()],
            ),
          )
        : null;
    if (largeText(context)) {
      return Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [address, time, ?share],
      );
    }
    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Expanded(child: address),
        const SizedBox(width: 8),
        Column(
          crossAxisAlignment: CrossAxisAlignment.end,
          children: [time, ?share],
        ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final balanced = hop.routers.length > 1;

    return AdaptiveCard(
      highlight: hop.isFinal,
      child: Padding(
        padding: const EdgeInsets.fromLTRB(12, 10, 12, 10),
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            _TtlBadge(ttl: hop.ttl, isFinal: hop.isFinal),
            const SizedBox(width: 12),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  if (hop.routers.isEmpty) const _NoReply(),
                  for (final r in hop.routers)
                    HopMenu(
                      engine: engine,
                      ttl: hop.ttl,
                      ip: r.address,
                      info: info[r.address],
                      paths: hop.routers.length,
                      child: InkWell(
                        onTap: () => onRouter(r.address),
                        borderRadius: BorderRadius.circular(8),
                        child: Padding(
                          padding: const EdgeInsets.symmetric(vertical: 2),
                          child: _routerRow(context, r, balanced: balanced),
                        ),
                      ),
                    ),
                  if (balanced)
                    Text(
                      'load-balanced: ${hop.routers.length} routers',
                      style: theme.textTheme.bodySmall?.copyWith(
                        color: scheme.tertiary,
                      ),
                    ),
                  Text(
                    hop.lost == 0
                        ? '${hop.sent} flows, all answered'
                        : hop.lost == hop.sent
                        ? '${hop.sent} flows, none answered'
                        : '${hop.sent} flows, ${hop.lost} lost',
                    style: theme.textTheme.bodySmall?.copyWith(
                      color: hop.lost > 0 && hop.routers.isNotEmpty
                          ? scheme.error
                          : scheme.onSurfaceVariant,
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
