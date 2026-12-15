import 'dart:async';

import 'package:cupertino_ui/cupertino_ui.dart';
import 'package:material_ui/material_ui.dart';

import 'adaptive.dart';

/// Measurements that keep running after their screen is left with Back
/// (docs/running.md).
///
/// Every page pushed with [pushPage] sits in a [LivePage]. Tool screens
/// (Ping, Traceroute, Path monitor, Path MTU, port and LAN scans,
/// Bandwidth) mix in [LiveTool] and so register with the page they are on.
/// When that page is popped while one of them runs, its whole subtree —
/// the screen's `State`, its streams and timers — moves under a
/// [LiveHost] that keeps it alive off screen (a `GlobalKey` reparents it,
/// so nothing restarts). [LiveStrip], at the top of Overview, lists what
/// runs there; a tap moves the subtree back into a new page.
class LiveMeasurements extends ChangeNotifier {
  LiveMeasurements._();

  static final instance = LiveMeasurements._();

  final List<LivePageController> _away = [];
  int _hosts = 0;

  /// Pages left while measuring, oldest first.
  List<LivePageController> get away => List.unmodifiable(_away);

  /// Tools left running, or finished since, that the strip lists.
  List<LiveTool> get tools => [for (final p in _away) ...p.watched];

  /// Running tools that were left: the Overview tab's badge.
  int get running => tools.where((t) => t.liveRunning).length;

  /// A [LiveHost] is mounted (the app's shell); without one, Back ends a
  /// measurement as it used to.
  bool get canKeep => _hosts > 0;

  void _detach(LivePageController page) {
    page.watched
      ..clear()
      ..addAll(page._tools.where((t) => t.liveRunning));
    _away.add(page);
    // At most a handful kept: the oldest finished page goes first.
    while (_away.length > 6) {
      final done = _away.where((p) => !p.running).firstOrNull;
      if (done == null) break;
      _away.remove(done);
    }
    notifyListeners();
  }

  void _attach(LivePageController page) {
    page.watched.clear();
    _away.remove(page);
    notifyListeners();
  }

  /// Forget a finished tool; its page goes once none is left.
  void dismiss(LiveTool tool) {
    for (final p in [..._away]) {
      if (!p.watched.remove(tool)) continue;
      if (p.watched.isEmpty) _away.remove(p);
    }
    notifyListeners();
  }

  /// What the tools show moved on (statuses, one finished).
  void changed() => notifyListeners();

  /// Tests: nothing kept.
  @visibleForTesting
  void reset() {
    _away.clear();
    notifyListeners();
  }
}

/// What a tool screen tells the strip: whether it runs, what it measures
/// and how far it got; and how to stop it.
mixin LiveTool<T extends StatefulWidget> on State<T> {
  LivePageController? _page;

  bool get liveRunning;

  /// "Path monitor · 1.1.1.1".
  String get liveLabel;

  /// "34 rounds · 18 ms" — the screen's own status line, short.
  String get liveStatus;

  /// Stop (or pause) the measurement; what it measured is saved as when
  /// the screen's own Stop is pressed.
  void liveStop();

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final page = _LiveScope.maybeOf(context);
    if (page != _page) {
      _page?._tools.remove(this);
      _page = page?.._tools.add(this);
    }
  }

  @override
  void dispose() {
    final page = _page?.._tools.remove(this);
    super.dispose();
    if (page != null && page.watched.contains(this)) {
      // Not while the tree is being torn down.
      scheduleMicrotask(() => LiveMeasurements.instance.dismiss(this));
    }
  }
}

/// One pushed page: its tools, and the key that moves its subtree.
class LivePageController {
  LivePageController(this.title, this.child);

  final String title;

  /// The page as built once; it moves with [_key].
  final Widget child;
  final GlobalKey _key = GlobalKey();
  final Set<LiveTool> _tools = {};

  /// Tools that ran when the page was left (and stay listed when done).
  final Set<LiveTool> watched = {};

  bool get running => _tools.any((t) => t.liveRunning);
}

/// The page of a route pushed with [pushPage].
class LivePage extends StatefulWidget {
  const LivePage({super.key, required this.title, required this.builder})
    : reopen = null;

  /// A page that was left while measuring, shown again.
  const LivePage.reopen(LivePageController this.reopen, {super.key})
    : title = '',
      builder = null;

  final String title;
  final WidgetBuilder? builder;
  final LivePageController? reopen;

  @override
  State<LivePage> createState() => _LivePageState();
}

class _LivePageState extends State<LivePage> {
  LivePageController? _page;
  bool _left = false;

  LivePageController _controller(BuildContext context) => _page ??=
      widget.reopen ??
      LivePageController(widget.title, Builder(builder: widget.builder!));

  void _popped(bool didPop, Object? _) {
    final page = _page;
    final live = LiveMeasurements.instance;
    if (!didPop || page == null || !page.running || !live.canKeep) return;
    // The keyboard goes with the screen.
    FocusManager.instance.primaryFocus?.unfocus();
    live._detach(page);
    setState(() => _left = true);
  }

  @override
  Widget build(BuildContext context) {
    final page = _controller(context);
    return PopScope(
      onPopInvokedWithResult: _popped,
      child: _left
          ? _Leaving(title: page.title)
          : _LiveScope(key: page._key, page: page, child: page.child),
    );
  }
}

class _LiveScope extends InheritedWidget {
  const _LiveScope({super.key, required this.page, required super.child});

  final LivePageController page;

  static LivePageController? maybeOf(BuildContext context) =>
      context.getInheritedWidgetOfExactType<_LiveScope>()?.page;

  @override
  bool updateShouldNotify(_LiveScope old) => old.page != page;
}

/// What the page shows while it slides away, its subtree already moved.
class _Leaving extends StatelessWidget {
  const _Leaving({required this.title});

  final String title;

  @override
  Widget build(BuildContext context) => AdaptivePage(
    title: title,
    children: const [
      Padding(
        padding: EdgeInsets.only(top: 24),
        child: Text(
          'Keeps measuring. It is at the top of Overview.',
          textAlign: TextAlign.center,
        ),
      ),
    ],
  );
}

/// Keeps the pages left while measuring alive, off screen. One sits in the
/// app's shell, under its tabs.
class LiveHost extends StatefulWidget {
  const LiveHost({super.key});

  @override
  State<LiveHost> createState() => _LiveHostState();
}

class _LiveHostState extends State<LiveHost> {
  final _live = LiveMeasurements.instance;
  Timer? _tick;

  @override
  void initState() {
    super.initState();
    _live._hosts++;
    _live.addListener(_changed);
    _retick();
  }

  @override
  void dispose() {
    _live._hosts--;
    _live.removeListener(_changed);
    _tick?.cancel();
    super.dispose();
  }

  /// While something left runs, the strip and badge move every second;
  /// the tick after the last one ends shows it done.
  void _changed() {
    _retick();
    if (mounted) setState(() {});
  }

  void _retick() {
    if (_live.running > 0) {
      _tick ??= Timer.periodic(const Duration(seconds: 1), (_) {
        if (_live.running == 0) {
          _tick?.cancel();
          _tick = null;
        }
        _live.changed();
      });
    }
  }

  @override
  Widget build(BuildContext context) => Offstage(
    // Laid out at the screen's size, as on screen; not painted, not
    // hit-tested, not read by screen readers, out of focus traversal;
    // animations stopped, and no hero (a FAB) flies out of here when a
    // page opens above the tabs.
    child: ExcludeFocus(
      child: TickerMode(
        enabled: false,
        child: HeroMode(
          enabled: false,
          child: Stack(
            children: [
              for (final p in _live.away)
                Positioned.fill(
                  child: _LiveScope(key: p._key, page: p, child: p.child),
                ),
            ],
          ),
        ),
      ),
    ),
  );
}

/// The measurements left with Back, at the top of Overview: each with its
/// status, a tap to go back to it, Stop while it runs and a way to clear it
/// once it is done.
class LiveStrip extends StatefulWidget {
  const LiveStrip({super.key});

  @override
  State<LiveStrip> createState() => _LiveStripState();
}

class _LiveStripState extends State<LiveStrip> {
  final _live = LiveMeasurements.instance;

  @override
  void initState() {
    super.initState();
    _live.addListener(_changed);
  }

  @override
  void dispose() {
    _live.removeListener(_changed);
    super.dispose();
  }

  void _changed() {
    if (mounted) setState(() {});
  }

  void _open(LiveTool tool) {
    final page = _live.away.where((p) => p.watched.contains(tool)).firstOrNull;
    if (page == null) return;
    final apple = isApple(context);
    // The host lets go of the page in the frame the new route first
    // builds it: the subtree moves, nothing restarts.
    _live._attach(page);
    Navigator.of(context).push(
      apple
          ? CupertinoPageRoute<void>(
              title: page.title,
              builder: (_) => LivePage.reopen(page),
            )
          : MaterialPageRoute<void>(builder: (_) => LivePage.reopen(page)),
    );
  }

  @override
  Widget build(BuildContext context) {
    final tools = _live.tools;
    if (tools.isEmpty) return const SizedBox.shrink();
    return AdaptiveSection(
      header: 'Measuring',
      children: [
        for (final t in tools)
          AdaptiveTile(
            icon: t.liveRunning
                ? const AdaptiveIcon(Icons.sensors, CupertinoIcons.waveform)
                : const AdaptiveIcon(
                    Icons.check_circle_outline,
                    CupertinoIcons.checkmark_circle,
                  ),
            title: t.liveLabel,
            subtitle: t.liveRunning ? t.liveStatus : 'Done · ${t.liveStatus}',
            trailing: t.liveRunning
                ? AdaptiveTextButton(
                    label: 'Stop',
                    onPressed: () {
                      t.liveStop();
                      _live.changed();
                    },
                  )
                : AdaptiveAction(
                    label: 'Clear ${t.liveLabel}',
                    icon: Icons.close,
                    cupertinoIcon: CupertinoIcons.clear,
                    onPressed: () => _live.dismiss(t),
                  ).build(context),
            onTap: () => _open(t),
          ),
      ],
    );
  }
}
