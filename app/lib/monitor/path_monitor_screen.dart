import 'dart:async';
import 'dart:convert';
import 'dart:math' as math;

import 'package:clock/clock.dart';
import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoIcons;
import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';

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
import '../ui/chart_axis.dart';
import '../ui/chart_semantics.dart';
import '../ui/numbers.dart';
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
    this.family = IpFamily.auto,
    this.initialSnapshot,
    this.initialTime,
    this.autoStart = false,
  });

  final NetEngine engine;
  final String initialHost;

  /// IP version to probe [initialHost] over (chosen on the target screen).
  final IpFamily family;

  /// Pre-filled state (used for screenshots).
  final MonitorSnapshot? initialSnapshot;

  /// When the last round of [initialSnapshot] ended (its time axis).
  final DateTime? initialTime;

  /// Start monitoring as soon as the screen opens (target screen).
  final bool autoStart;

  @override
  State<PathMonitorScreen> createState() => _PathMonitorScreenState();
}

class _PathMonitorScreenState extends State<PathMonitorScreen>
    with KeepsScreenOn, RecordsNetwork, LiveTool, HopInspecting {
  @override
  NetEngine get inspectEngine => widget.engine;

  /// IP version for the host typed here (the target screen passes its own).
  late IpFamily _family = widget.family;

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

  @override
  bool get liveRunning => _running;

  @override
  String get liveLabel => 'Path monitor · ${_host.text.trim()}';

  /// "Round 34 · target 18 ms, 0% loss".
  @override
  String get liveStatus {
    final snap = _snap;
    if (snap == null || snap.rounds == 0) return 'Starting';
    final target = snap.hops.where((h) => h.ttl == snap.targetTtl).firstOrNull;
    return [
      'Round ${snap.rounds}',
      if (target != null)
        'target ${msText(target.avgMs)}, ${lossText(target.lossPct)} loss'
      else
        'target not answering',
    ].join(' · ');
  }

  /// The target's round trips.
  @override
  List<double?> get liveSeries {
    final snap = _snap;
    final target = snap?.hops.where((h) => h.ttl == snap.targetTtl).firstOrNull;
    final ms = target?.historyMs ?? const <double?>[];
    return ms.length > 60 ? ms.sublist(ms.length - 60) : ms;
  }

  @override
  void liveStop() => _pause();

  /// The host the session runs for; Resume continues it only while the
  /// field still says the same.
  String? _sessionHost;

  /// When the session started: its History entry's time, so each save of
  /// the same session replaces the last one.
  DateTime? _startedAt;

  /// When each of the last [_chartRounds] rounds ended (the time axis).
  final List<DateTime> _roundTimes = [];
  static const _chartRounds = 60;

  /// Pauses so far, drawn on the timeline like background stretches.
  final List<MonitorPause> _pauses = [];
  DateTime? _pausedAt;

  _Scale _scale = _Scale.shared;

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
    _loadScale();
    // A new host while paused turns Resume into Start.
    _host.addListener(() {
      if (_canResume != _resumable) setState(() {});
    });
    if (widget.autoStart && _snap == null) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _start();
      });
    }
  }

  @override
  void dispose() {
    // Leaving the screen ends the session: keep what it measured.
    _save(later: true);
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

  static const _scaleKey = 'monitorScale';

  Future<void> _loadScale() async {
    final prefs = await SharedPreferences.getInstance();
    final s = _Scale.values.asNameMap()[prefs.getString(_scaleKey)];
    if (s != null && mounted) setState(() => _scale = s);
  }

  void _setScale(_Scale s) {
    setState(() => _scale = s);
    SharedPreferences.getInstance().then((p) => p.setString(_scaleKey, s.name));
  }

  /// Keeps the session in History; saving it again replaces the entry.
  void _save({bool later = false}) {
    if (_session == null || (_snap?.rounds ?? 0) == 0) return;
    (later ? saveToHistoryLater : saveToHistory)(
      _report(),
      engine: widget.engine,
    );
  }

  /// A new session: the last one is kept in History, then forgotten.
  Future<void> _start() async {
    noteNetwork(widget.engine);
    FocusManager.instance.primaryFocus?.unfocus();
    _save();
    final run = ++_run;
    _session?.dispose();
    _session = null;
    setState(() {
      _running = true;
      _error = null;
      _snap = null;
      _away.clear();
      _pauses.clear();
      _pausedAt = null;
      _roundTimes.clear();
      _sessionHost = _host.text.trim();
      _startedAt = clock.now();
    });
    try {
      final ip = await widget.engine.resolve(_host.text, family: _family);
      if (!mounted || run != _run) return;
      await explainLocalNetworkOnce(context, ip);
      if (!mounted || run != _run) return;
      final session = widget.engine.openMonitor(ip);
      setState(() {
        _target = ip;
        _session = session;
      });
      await _rounds(session, run);
    } catch (e) {
      _failed(e, run);
    }
  }

  /// Continues the paused session: same statistics, a mark where it paused.
  Future<void> _resume() async {
    final session = _session;
    if (session == null) return _start();
    final run = ++_run;
    final at = _pausedAt;
    setState(() {
      _running = true;
      _error = null;
      if (at != null) {
        _pauses.add((
          at: at,
          length: clock.now().difference(at),
          after: _snap?.rounds ?? 0,
        ));
        if (_pauses.length > 20) _pauses.removeAt(0);
      }
      _pausedAt = null;
    });
    try {
      await _rounds(session, run);
    } catch (e) {
      _failed(e, run);
    }
  }

  Future<void> _rounds(MonitorSession session, int run) async {
    keepScreenOn(true);
    while (mounted && run == _run) {
      final started = DateTime.now();
      final snap = await session.round();
      if (!mounted || run != _run) return;
      setState(() {
        _snap = snap;
        _roundTimes.add(clock.now());
        if (_roundTimes.length > _chartRounds) _roundTimes.removeAt(0);
      });
      snap.hops.forEach(_enrich);
      final wait =
          Duration(seconds: _intervalSec) - DateTime.now().difference(started);
      if (wait > Duration.zero) await Future<void>.delayed(wait);
    }
  }

  void _failed(Object e, int run) {
    if (!mounted || run != _run) return;
    keepScreenOn(false);
    setState(() {
      _running = false;
      _error = errorText(e);
    });
  }

  /// Stops the rounds but keeps the session, to resume or share.
  void _pause() {
    _run++;
    keepScreenOn(false);
    _save();
    setState(() {
      _running = false;
      _pausedAt = clock.now();
    });
  }

  bool _resumable = false;

  /// Paused, and the field still names the session's host.
  bool get _canResume =>
      !_running &&
      _session != null &&
      (_snap?.rounds ?? 0) > 0 &&
      _host.text.trim() == _sessionHost;

  /// When each round on the chart ended: recorded, or for a pre-filled
  /// snapshot spread back from [PathMonitorScreen.initialTime].
  List<DateTime> _times(int n) {
    if (_roundTimes.length >= n) {
      return _roundTimes.sublist(_roundTimes.length - n);
    }
    final last = widget.initialTime ?? clock.now();
    return [
      for (var i = 0; i < n; i++)
        last.subtract(Duration(seconds: (n - 1 - i) * _intervalSec)),
    ];
  }

  Report _report() => monitorReport(
    host: _host.text.trim(),
    address: _target,
    snap: _snap!,
    info: _info,
    intervalSec: _intervalSec,
    away: _away,
    pauses: _pauses,
    sessionJson: _session?.exportJson(),
    appVersion: widget.engine.appVersion,
    time: _startedAt,
    network: runNetwork,
  );

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final snap = _snap;
    final verdict = snap == null ? null : monitorVerdict(snap, _info);
    final hops = snap?.hops ?? const <MonitorHop>[];
    // Rounds on the chart: the longest history, so every hop lines up with
    // the same time axis.
    final shown = hops.fold<int>(0, (n, h) => math.max(n, h.historyMs.length));
    // One latency scale for all sparklines, so hops compare at a glance.
    final sharedTop = niceCeiling(
      math.max(
        1.0,
        hops
            .expand((h) => h.historyMs.whereType<double>())
            .fold<double>(0, math.max),
      ),
    );
    final rounds = snap?.rounds ?? 0;
    final gaps = [
      for (final a in _away) rounds - awayMark(a),
      for (final p in _pauses) rounds - p.after,
    ];
    final paused = _resumable = _canResume;
    final secondary = theme.textTheme.bodySmall?.copyWith(
      color: theme.colorScheme.onSurfaceVariant,
      fontStyle: FontStyle.italic,
    );

    final embedded = EmbeddedPage.of(context);
    return AdaptivePage(
      title: 'Path monitor',
      side: hopSide(info: (ip) => _info[ip]),
      actions: [
        if (!embedded)
          ipVersionAction(
            context,
            family: _family,
            onChanged: _running ? null : (f) => setState(() => _family = f),
          ),
        shareAction(context, enabled: snap != null, report: _report),
      ],
      primary: _running
          ? PrimaryAction(
              label: 'Pause',
              icon: Icons.pause,
              cupertinoIcon: CupertinoIcons.pause_fill,
              onPressed: _pause,
              stop: true,
            )
          : paused
          ? PrimaryAction(
              label: 'Resume',
              icon: Icons.play_arrow,
              cupertinoIcon: CupertinoIcons.play_fill,
              onPressed: _resume,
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
        AdaptiveSegmented<int>(
          title: 'Interval',
          segments: {for (final s in _intervals) s: 'Every ${s}s'},
          selected: _intervalSec,
          onChanged: (v) => setState(() => _intervalSec = v),
        ),
        const SizedBox(height: 12),
        if (_error != null) ErrorNotice(_error!),
        if (snap != null)
          _StatusLine(snap: snap, target: _target, paused: paused),
        if (paused)
          Align(
            alignment: Alignment.centerLeft,
            child: AdaptiveTextButton(label: 'New session', onPressed: _start),
          ),
        if (verdict != null) VerdictCard(verdict),
        for (final a in _away.reversed.take(3))
          Padding(
            padding: const EdgeInsets.only(bottom: 6),
            child: Text(awayLine(a, unit: 'round'), style: secondary),
          ),
        for (final p in _pauses.reversed.take(3))
          Padding(
            padding: const EdgeInsets.only(bottom: 6),
            child: Text(pauseLine(p), style: secondary),
          ),
        if (_running && snap == null)
          const Padding(
            padding: EdgeInsets.all(24),
            child: Center(child: AdaptiveSpinner(size: 28)),
          ),
        if (hops.isNotEmpty) ...[
          AdaptiveSegmented<_Scale>(
            title: 'Scale',
            segments: const {
              _Scale.shared: 'Shared scale',
              _Scale.perHop: 'Scale per hop',
            },
            selected: _scale,
            onChanged: _setScale,
          ),
          const SizedBox(height: 10),
        ],
        for (final h in hops)
          HopMenu(
            engine: widget.engine,
            ttl: h.ttl,
            ip: h.address,
            info: h.address == null ? null : _info[h.address!],
            child: _HopRow(
              hop: h,
              info: h.address == null ? null : _info[h.address!],
              isTarget: h.ttl == snap?.targetTtl,
              topMs: _scale == _Scale.shared
                  ? sharedTop
                  : niceCeiling(
                      math.max(
                        1.0,
                        h.historyMs.whereType<double>().fold<double>(
                          0,
                          math.max,
                        ),
                      ),
                    ),
              offset: shown - h.historyMs.length,
              limited: verdict?.of(h.ttl) == HopLoss.limited,
              gaps: gaps,
              selected: inspected(h.ttl, h.address),
              onTap: h.address == null
                  ? null
                  : () => inspectHop(
                      ttl: h.ttl,
                      ip: h.address!,
                      info: _info[h.address!],
                    ),
            ),
          ),
        if (shown > 0) _TimeAxis(times: _times(shown)),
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
            'Bars: the last $shown rounds, '
            '${_scale == _Scale.shared ? 'one scale for all hops' : 'each hop on its own scale'}'
            '; × = lost, a dashed line = paused or in the background. '
            'Every probe follows one path through load balancers (flow '
            '${snap.flow}); a new session may take another. '
            'Runs while this screen is open.',
            style: theme.textTheme.bodySmall?.copyWith(
              color: theme.colorScheme.onSurfaceVariant,
            ),
          ),
        ],
      ],
    );
  }
}

enum _Scale { shared, perHop }

/// A pause: when, how long, and after how many rounds.
typedef MonitorPause = ({DateTime at, Duration length, int after});

/// "Paused 15:02–15:04 (2 min 5 s)".
String pauseLine(MonitorPause p) =>
    'Paused ${clockText(p.at)}–${clockText(p.at.add(p.length))} '
    '(${awayText(p.length)})';

/// The sparklines' room on the right for their scale ("60 ms").
double _gutter(BuildContext context) => chartTextScaler(context).scale(46);

/// Left of the sparklines: card padding and the TTL column.
const _sparkLeft = 36.0;

/// Clock times under the sparklines: the oldest round, the newest, and
/// the middle when there is room — rounds are not evenly spaced when the
/// interval changes or the session paused.
class _TimeAxis extends StatelessWidget {
  const _TimeAxis({required this.times});

  final List<DateTime> times;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.fromLTRB(_sparkLeft, 2, 12, 4),
    child: ExcludeSemantics(
      child: SizedBox(
        height: chartTextScaler(context).scale(16),
        width: double.infinity,
        child: CustomPaint(
          painter: _TimeAxisPainter(
            times: times,
            gutter: _gutter(context),
            style: chartLabelStyle(context),
            textScaler: chartTextScaler(context),
          ),
        ),
      ),
    ),
  );
}

String _hms(DateTime t) =>
    '${clockText(t)}:${t.second.toString().padLeft(2, '0')}';

class _TimeAxisPainter extends CustomPainter {
  _TimeAxisPainter({
    required this.times,
    required this.gutter,
    required this.style,
    required this.textScaler,
  });

  final List<DateTime> times;
  final double gutter;
  final TextStyle style;
  final TextScaler textScaler;

  @override
  void paint(Canvas canvas, Size size) {
    if (times.isEmpty) return;
    final slot = (size.width - gutter) / _Sparkline.slots;
    TextPainter label(DateTime t) => TextPainter(
      text: TextSpan(text: _hms(t), style: style),
      textDirection: TextDirection.ltr,
      textScaler: textScaler,
    )..layout();
    final first = label(times.first);
    first.paint(canvas, Offset.zero);
    if (times.length < 2) return;
    final last = label(times.last);
    final lastX = math.max(first.width + 8, (times.length * slot) - last.width);
    last.paint(canvas, Offset(lastX, 0));
    // The middle round, if it fits between the two.
    final mid = label(times[times.length ~/ 2]);
    final midX = (times.length ~/ 2 + 0.5) * slot - mid.width / 2;
    if (midX > first.width + 12 && midX + mid.width + 12 < lastX) {
      mid.paint(canvas, Offset(midX, 0));
    }
  }

  @override
  bool shouldRepaint(_TimeAxisPainter old) => true;
}

class _StatusLine extends StatelessWidget {
  const _StatusLine({
    required this.snap,
    required this.target,
    this.paused = false,
  });

  final MonitorSnapshot snap;
  final String? target;
  final bool paused;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final reached = snap.targetTtl != null;
    final targetHop = reached
        ? snap.hops.where((h) => h.ttl == snap.targetTtl).firstOrNull
        : null;
    final parts = [
      if (paused) 'Paused',
      'Round ${snap.rounds}',
      '${snap.hops.length} hops',
      if (targetHop != null)
        'target loss ${lossText(targetHop.lossPct)}'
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

class _HopRow extends StatelessWidget {
  const _HopRow({
    required this.hop,
    required this.info,
    required this.isTarget,
    required this.topMs,
    this.offset = 0,
    this.limited = false,
    this.gaps = const [],
    this.selected = false,
    this.onTap,
  });

  /// Its details are beside the list.
  final bool selected;

  /// The hop's loss is only ICMP rate limiting (see [judgePath]).
  final bool limited;

  final MonitorHop hop;
  final HopInfo? info;
  final bool isTarget;

  /// The top of this row's latency scale (shared or its own).
  final double topMs;

  /// Empty slots before the first sample: a hop seen later than the
  /// others starts later on the time axis.
  final int offset;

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
      selected: selected,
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
                      Figure(
                        msText(hop.avgMs),
                        style: theme.textTheme.titleSmall,
                      ),
                      Text(
                        silent ? 'silent' : '${lossText(loss)} loss',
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
                padding: const EdgeInsets.only(left: _sparkLeft - 10),
                child: SizedBox(
                  height: 34,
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
                        topMs: topMs,
                        offset: offset,
                        gaps: gaps,
                        bar: scheme.primary,
                        lost: muted
                            ? scheme.onSurfaceVariant.withValues(alpha: 0.6)
                            : scheme.error,
                        muted: muted,
                        gap: scheme.onSurfaceVariant,
                        grid: scheme.outlineVariant,
                        gutter: _gutter(context),
                        label: chartLabelStyle(context),
                        textScaler: chartTextScaler(context),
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

/// Fixed 60-slot bar chart, oldest on the left, with the scale's top on
/// the right. A lost round is a "×" under the bars (red), or a quiet dash
/// for a hop that only rate-limits or never answers.
class _Sparkline extends CustomPainter {
  _Sparkline({
    required this.samples,
    required this.topMs,
    this.offset = 0,
    this.gaps = const [],
    required this.bar,
    required this.lost,
    this.muted = false,
    required this.gap,
    required this.grid,
    required this.gutter,
    required this.label,
    this.textScaler = TextScaler.noScaling,
  });

  final List<double?> samples;
  final double topMs;
  final int offset;
  final List<int> gaps;
  final Color bar;
  final Color lost;
  final bool muted;
  final Color gap;
  final Color grid;
  final double gutter;
  final TextStyle label;
  final TextScaler textScaler;

  static const slots = 60;
  static const _strip = 8.0;

  @override
  void paint(Canvas canvas, Size size) {
    final plot = Rect.fromLTRB(
      0,
      2,
      math.max(0, size.width - gutter),
      size.height - _strip,
    );
    final slot = plot.width / slots;
    final line = Paint()
      ..color = grid
      ..strokeWidth = 1;
    canvas
      ..drawLine(plot.topLeft, plot.topRight, line)
      ..drawLine(plot.bottomLeft, plot.bottomRight, line);
    final top = TextPainter(
      text: TextSpan(text: '${axisNumber(topMs)} ms', style: label),
      textDirection: TextDirection.ltr,
      textScaler: textScaler,
    )..layout();
    top.paint(canvas, Offset(size.width - top.width, 0));

    final ok = Paint()..color = bar;
    for (var i = 0; i < samples.length; i++) {
      final v = samples[i];
      final x = plot.left + (offset + i) * slot;
      if (v == null) {
        final c = Offset(x + slot / 2, plot.bottom + _strip / 2);
        if (muted) {
          canvas.drawLine(
            c - Offset(slot * 0.3, 0),
            c + Offset(slot * 0.3, 0),
            Paint()
              ..color = lost
              ..strokeWidth = 1.5,
          );
        } else {
          paintLossMark(canvas, c, math.min(slot * 0.7, 6), lost);
        }
        continue;
      }
      // At least a sliver, so a fast reply still shows.
      final h = math.max(1.5, plot.height * math.min(1, v / topMs));
      canvas.drawRect(
        Rect.fromLTWH(x + slot * 0.12, plot.bottom - h, slot * 0.76, h),
        ok,
      );
    }
    // A dashed line where the session paused or the app was in the
    // background.
    final dash = Paint()
      ..color = gap
      ..strokeWidth = 1.5;
    final end = offset + samples.length;
    for (final after in gaps) {
      if (after > samples.length || after <= 0) continue;
      final x = plot.left + (end - after) * slot;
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
  List<MonitorPause> pauses = const [],
  String? sessionJson,
  required String appVersion,
  DateTime? time,
  RunNetwork? network,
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
    network: network,
    time: time,
    summary: judged
        ? '${verdict.headline} · ${snap.rounds} rounds'
        : '${snap.rounds} rounds',
    facts: [
      if (address != null) ('Address', address),
      ('Rounds', '${snap.rounds}, every $intervalSec s'),
      ('Path', 'one flow (Paris), ICMP id ${snap.flow}'),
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
      for (final p in pauses) pauseLine(p),
    ],
    json: {
      'address': address,
      'interval_s': intervalSec,
      'rounds': snap.rounds,
      'flow': snap.flow,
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
      'paused': [
        for (final p in pauses)
          {
            'at': isoTime(p.at),
            'seconds': p.length.inSeconds,
            'after_round': p.after,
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
