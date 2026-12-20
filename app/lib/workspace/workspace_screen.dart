import 'dart:async';

import 'package:cupertino_ui/cupertino_ui.dart'
    show CupertinoColors, CupertinoIcons, CupertinoTheme;
import 'package:material_ui/material_ui.dart';

import '../home/measuring.dart' show LiveSparkline;
import '../home/saved_targets.dart';
import '../net/net_engine.dart';
import '../net/run_network.dart';
import '../share/report.dart';
import '../share/share_report.dart';
import '../target/target_screen.dart' show TargetTool, openTarget;
import '../ui/adaptive.dart';
import '../ui/numbers.dart';
import 'workspace_targets.dart';

/// Up to four hosts pinged side by side, each with its own live graph, as
/// PingPlotter's workspace has them: two columns on a tablet, one on a
/// phone. The set is kept between launches ([WorkspaceTargets]); the pings
/// run while the page is open (docs/running.md#workspace).
class WorkspaceScreen extends StatefulWidget {
  const WorkspaceScreen({super.key, required this.engine});

  final NetEngine engine;

  /// One ping a second to each target.
  static const every = Duration(seconds: 1);

  /// Round trips kept per target: two minutes.
  static const keep = 120;

  @override
  State<WorkspaceScreen> createState() => _WorkspaceScreenState();
}

class _WorkspaceScreenState extends State<WorkspaceScreen> with RecordsNetwork {
  final _pinned = WorkspaceTargets.instance;
  final _saved = SavedTargets.instance;
  final _pingers = <String, _Pinger>{};
  bool _paused = false;

  @override
  void initState() {
    super.initState();
    _pinned.addListener(_sync);
    _saved.addListener(_changed);
    _saved.load();
    _pinned.load().then((_) {
      if (!mounted) return;
      if (_pinned.targets.isNotEmpty) noteNetwork(widget.engine);
      _sync();
    });
  }

  void _changed() => setState(() {});

  /// A pinger for each pinned target, none for the others.
  void _sync() {
    final targets = _pinned.targets;
    for (final gone in [..._pingers.keys.where((t) => !targets.contains(t))]) {
      _pingers.remove(gone)?.dispose();
    }
    for (final t in targets) {
      _pingers.putIfAbsent(t, () {
        final p = _Pinger(widget.engine, t)..addListener(_changed);
        if (!_paused) p.start();
        return p;
      });
    }
    setState(() {});
  }

  @override
  void dispose() {
    _pinned.removeListener(_sync);
    _saved.removeListener(_changed);
    for (final p in _pingers.values) {
      p.dispose();
    }
    super.dispose();
  }

  void _pause(bool paused) {
    setState(() => _paused = paused);
    for (final p in _pingers.values) {
      paused ? p.stop() : p.start();
    }
  }

  Future<void> _add() async {
    final t = await showTextPrompt(
      context,
      title: 'Pin a target',
      message: 'Pinged every second while the workspace is open.',
      placeholder: 'example.com or 192.0.2.1',
      action: 'Pin',
    );
    if (t == null || t.trim().isEmpty) return;
    noteNetwork(widget.engine);
    await _pinned.add(t);
  }

  Report _shared() => Report(
    tool: 'workspace',
    title: 'Workspace',
    target: _pinned.targets.join(', '),
    appVersion: widget.engine.appVersion,
    network: runNetwork,
    summary: '${_pinned.targets.length} targets',
    table: ReportTable(
      columns: const [
        ReportColumn('Target'),
        ReportColumn('Address'),
        ReportColumn('Sent', numeric: true),
        ReportColumn('Loss %', numeric: true),
        ReportColumn('Avg ms', numeric: true),
        ReportColumn('p95 ms', numeric: true),
      ],
      rows: [
        for (final t in _pinned.targets)
          if (_pingers[t] case final p?)
            [
              _saved.labelOf(t),
              p.ip ?? '—',
              '${p.sent}',
              p.summary == null ? '—' : p.summary!.lossPct.toStringAsFixed(1),
              reportMs(p.summary?.avgMs),
              reportMs(p.summary?.p95Ms),
            ],
      ],
    ),
    json: {
      'workspace': [
        for (final t in _pinned.targets)
          if (_pingers[t] case final p?)
            {
              'target': t,
              'address': p.ip,
              'sent': p.sent,
              'loss_pct': p.summary?.lossPct,
              'avg_ms': jsonMs(p.summary?.avgMs),
              'p95_ms': jsonMs(p.summary?.p95Ms),
              'rtt_ms': [for (final v in p.rtts) jsonMs(v)],
            },
      ],
    },
  );

  @override
  Widget build(BuildContext context) {
    final targets = _pinned.targets;
    final suggestions = [
      for (final f in _saved.favourites)
        if (!_pinned.contains(f)) f,
    ].take(6);
    return AdaptivePage(
      title: 'Workspace',
      maxWidth: 1400,
      actions: [
        AdaptiveAction(
          label: 'Pin a target',
          icon: Icons.add,
          cupertinoIcon: CupertinoIcons.add,
          onPressed: _pinned.full ? null : _add,
        ),
        shareAction(context, enabled: targets.isNotEmpty, report: _shared),
      ],
      primary: targets.isEmpty
          ? null
          : _paused
          ? PrimaryAction(
              label: 'Resume',
              icon: Icons.play_arrow,
              cupertinoIcon: CupertinoIcons.play_fill,
              onPressed: () => _pause(false),
            )
          : PrimaryAction(
              label: 'Pause',
              icon: Icons.pause,
              cupertinoIcon: CupertinoIcons.pause_fill,
              onPressed: () => _pause(true),
              stop: true,
            ),
      children: [
        StatusLine(
          text: targets.isEmpty
              ? 'Pin up to ${WorkspaceTargets.max} hosts to watch them '
                    'side by side'
              : _paused
              ? 'Paused'
              : 'Pinging ${targets.length} '
                    '${targets.length == 1 ? 'target' : 'targets'} every '
                    'second',
          busy: targets.isNotEmpty && !_paused,
        ),
        if (targets.isNotEmpty)
          LayoutBuilder(
            builder: (context, c) {
              final columns = c.maxWidth >= 520 ? 2 : 1;
              final tiles = [
                for (final t in targets)
                  if (_pingers[t] case final p?)
                    _Tile(
                      label: _saved.labelOf(t),
                      pinger: p,
                      onOpen: () => openTarget(
                        context,
                        engine: widget.engine,
                        host: t,
                        tool: TargetTool.ping,
                      ),
                      onRemove: () => _pinned.remove(t),
                    ),
              ];
              return Column(
                children: [
                  for (var i = 0; i < tiles.length; i += columns)
                    IntrinsicHeight(
                      child: Row(
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: [
                          for (var j = 0; j < columns; j++) ...[
                            if (j > 0) const SizedBox(width: 12),
                            Expanded(
                              child: i + j < tiles.length
                                  ? tiles[i + j]
                                  : const SizedBox.shrink(),
                            ),
                          ],
                        ],
                      ),
                    ),
                ],
              );
            },
          ),
        if (!_pinned.full && suggestions.isNotEmpty)
          AdaptiveSection(
            header: 'Your favourites',
            footer: 'Tap one to pin it.',
            children: [
              for (final f in suggestions)
                AdaptiveTile(
                  icon: const AdaptiveIcon(
                    Icons.push_pin_outlined,
                    CupertinoIcons.pin,
                  ),
                  title: _saved.labelOf(f),
                  subtitle: _saved.nameOf(f) == null ? null : f,
                  onTap: () {
                    noteNetwork(widget.engine);
                    _pinned.add(f);
                  },
                  chevron: false,
                ),
            ],
          ),
        if (targets.isEmpty)
          AdaptiveSection(
            footer:
                'Each pinned host gets a ping a second and its own graph, '
                'two side by side on a tablet. They are kept for the next '
                'time; the pings run while this page is open.',
            children: [
              AdaptiveTile(
                icon: const AdaptiveIcon(Icons.add, CupertinoIcons.add),
                title: 'Pin a target',
                onTap: _add,
                chevron: false,
              ),
            ],
          ),
      ],
    );
  }
}

/// One pinned host: its name and address, the last round trip, loss and
/// average, and the last two minutes as bars. A tap opens its ping.
class _Tile extends StatelessWidget {
  const _Tile({
    required this.label,
    required this.pinger,
    required this.onOpen,
    required this.onRemove,
  });

  final String label;
  final _Pinger pinger;
  final VoidCallback onOpen;
  final VoidCallback onRemove;

  @override
  Widget build(BuildContext context) {
    final p = pinger;
    final apple = isApple(context);
    final theme = Theme.of(context);
    final secondary = apple
        ? CupertinoColors.secondaryLabel.resolveFrom(context)
        : theme.colorScheme.onSurfaceVariant;
    final accent = apple
        ? CupertinoTheme.of(context).primaryColor
        : theme.colorScheme.primary;
    final lost = apple
        ? CupertinoColors.systemRed.resolveFrom(context)
        : theme.colorScheme.error;
    final base = apple
        ? CupertinoTheme.of(context).textTheme.textStyle
        : theme.textTheme.bodyMedium!;
    final s = p.summary;
    final last = p.rtts.isEmpty ? null : p.rtts.last;
    return AdaptiveCard(
      margin: const EdgeInsets.only(bottom: 12),
      child: Material(
        type: MaterialType.transparency,
        child: InkWell(
          onTap: onOpen,
          child: Padding(
            padding: const EdgeInsets.fromLTRB(16, 8, 4, 12),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Row(
                  children: [
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            label,
                            style: base.copyWith(fontWeight: FontWeight.w600),
                            overflow: TextOverflow.ellipsis,
                          ),
                          // The address when the name is not it already.
                          if (p.error != null || p.ip != label)
                            Text(
                              p.error ?? p.ip ?? 'Resolving…',
                              style: base.copyWith(
                                fontSize: 13,
                                color: p.error == null ? secondary : lost,
                              ),
                              maxLines: 2,
                              overflow: TextOverflow.ellipsis,
                            ),
                        ],
                      ),
                    ),
                    AdaptiveAction(
                      label: 'Unpin $label',
                      icon: Icons.close,
                      cupertinoIcon: CupertinoIcons.clear,
                      onPressed: onRemove,
                    ).build(context),
                  ],
                ),
                const SizedBox(height: 4),
                Padding(
                  padding: const EdgeInsets.only(right: 12),
                  child: Wrap(
                    spacing: 16,
                    runSpacing: 4,
                    crossAxisAlignment: WrapCrossAlignment.end,
                    children: [
                      Text(
                        last == null
                            ? (p.rtts.isEmpty ? '—' : 'lost')
                            : '${formatFigure(last)} ms',
                        style: base.copyWith(
                          fontSize: 24,
                          fontWeight: FontWeight.w600,
                          color: last == null && p.rtts.isNotEmpty
                              ? lost
                              : null,
                          fontFeatures: const [FontFeature.tabularFigures()],
                        ),
                      ),
                      if (s != null) ...[
                        _figure(
                          base,
                          secondary,
                          'loss',
                          '${s.lossPct.toStringAsFixed(s.lossPct < 10 ? 1 : 0)} %',
                        ),
                        _figure(base, secondary, 'avg', msText(s.avgMs)),
                        _figure(base, secondary, 'p95', msText(s.p95Ms)),
                      ],
                    ],
                  ),
                ),
                const SizedBox(height: 8),
                Padding(
                  padding: const EdgeInsets.only(right: 12),
                  child: LiveSparkline(
                    values: p.rtts,
                    unit: 'ms',
                    color: accent,
                    lost: lost,
                    label: label,
                    height: 72,
                    slots: WorkspaceScreen.keep,
                  ),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }

  Widget _figure(TextStyle base, Color secondary, String name, String v) =>
      Text.rich(
        TextSpan(
          children: [
            TextSpan(
              text: '$name ',
              style: base.copyWith(fontSize: 13, color: secondary),
            ),
            TextSpan(text: v, style: base.copyWith(fontSize: 15)),
          ],
        ),
      );
}

/// Pings one target every second, keeping the last two minutes.
class _Pinger extends ChangeNotifier {
  _Pinger(this.engine, this.target);

  final NetEngine engine;
  final String target;

  String? ip;
  String? error;
  final rtts = <double?>[];
  int sent = 0;
  PingSummary? summary;
  Timer? _timer;
  bool _disposed = false;
  int _seq = 0;

  Future<void> start() async {
    if (_timer != null) return;
    _timer = Timer.periodic(WorkspaceScreen.every, (_) => _ping());
    if (ip == null) {
      try {
        ip = await engine.resolve(target);
        error = null;
      } catch (e) {
        error = errorText(e);
      }
      if (!_disposed) notifyListeners();
    }
    _ping();
  }

  void stop() {
    _timer?.cancel();
    _timer = null;
  }

  Future<void> _ping() async {
    final addr = ip;
    if (addr == null || _disposed) return;
    final seq = ++_seq;
    double? rtt;
    try {
      final r = await engine.ping(addr, seq: seq);
      rtt = r.kind == ProbeKind.echoReply ? r.rttMs : null;
      error = null;
    } catch (e) {
      error = errorText(e);
    }
    if (_disposed) return;
    sent++;
    rtts.add(rtt);
    if (rtts.length > WorkspaceScreen.keep) rtts.removeAt(0);
    summary = engine.summarize(rtts);
    notifyListeners();
  }

  @override
  void dispose() {
    _disposed = true;
    stop();
    super.dispose();
  }
}
