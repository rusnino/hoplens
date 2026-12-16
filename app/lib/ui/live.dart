import 'dart:async';

import 'package:cupertino_ui/cupertino_ui.dart';
import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'adaptive.dart';
import 'notify.dart';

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
///
/// When a measurement ends by itself (not stopped from the strip), the host
/// says so: a banner if it was left with Back and the app is on screen, a
/// local notification if the app is in the background ([MeasurementNotices]).
class LiveMeasurements extends ChangeNotifier {
  LiveMeasurements._();

  static final instance = LiveMeasurements._();

  final List<LivePageController> _away = [];
  int _hosts = 0;

  /// Every tool screen that exists, on a page or left.
  final Set<LiveTool> _all = {};
  bool _anyRunning = false;

  /// Stopped from the strip: ending is no news.
  final Set<LiveTool> _quiet = {};

  /// Notifications posted, by id, for a tap to find their tool.
  final Map<int, LiveTool> _posted = {};
  int _nextId = 1;

  /// Set by the host.
  void Function(LiveTool tool)? _onEnded;
  void Function()? _onLeft;
  void Function(LivePageController page)? _openLeft;

  /// Set by the app's shell: brings a measurement on a page into view (its
  /// section, its tool tab, the pages over it closed as with Back).
  void Function(LiveTool tool)? reveal;

  /// Pages left while measuring, oldest first.
  List<LivePageController> get away => List.unmodifiable(_away);

  /// Tools left running, or finished since, that the strip lists.
  List<LiveTool> get tools => [for (final p in _away) ...p.watched];

  /// Running tools that were left: the Overview tab's badge.
  int get running => tools.where((t) => t.liveRunning).length;

  /// What the Measuring lists show (Overview, the iPad sidebar, a tablet's
  /// rail): every measurement that runs — on a page or left with Back — and
  /// those left that have ended since; oldest first.
  List<LiveTool> get listed {
    final left = tools.toSet();
    return [
      for (final t in _all)
        if (t.liveRunning || left.contains(t)) t,
    ];
  }

  /// [tool] was left with Back and runs (or ran) off screen.
  bool isLeft(LiveTool tool) => _pageOf(tool) != null;

  /// [tool] is on screen now: its page is in front, its section and tool
  /// tab are the ones shown (as the tool last saw them).
  bool isShown(LiveTool tool) => !isLeft(tool) && tool._shown;

  /// Goes to [tool]: a page left with Back opens again on Overview; one
  /// still on a page comes into view.
  void open(LiveTool tool) {
    final page = _pageOf(tool);
    if (page != null) {
      _openLeft?.call(page);
    } else if (tool.mounted) {
      reveal?.call(tool);
    }
  }

  /// A [LiveHost] is mounted (the app's shell); without one, Back ends a
  /// measurement as it used to.
  bool get canKeep => _hosts > 0;

  /// Whether any measurement runs, left or on screen.
  bool get anyRunning => _anyRunning;

  /// A tool started or ended (seen in its `setState`).
  void _runningChanged(LiveTool tool, bool running) {
    if (!running && !_quiet.remove(tool)) _onEnded?.call(tool);
    _updateAny();
    notifyListeners();
  }

  void _updateAny() {
    final any = _all.any((t) => t.liveRunning);
    if (any == _anyRunning) return;
    _anyRunning = any;
    unawaited(MeasurementNotices.measuring(any));
  }

  /// Stop from the strip: the user ended it, so nothing tells them.
  void stop(LiveTool tool) {
    _quiet.add(tool);
    tool.liveStop();
    notifyListeners();
  }

  int _post(LiveTool tool) {
    final id = _nextId++;
    _posted[id] = tool;
    return id;
  }

  void _forget(LiveTool tool) {
    _all.remove(tool);
    _quiet.remove(tool);
    _posted.removeWhere((_, t) => t == tool);
    _updateAny();
  }

  LivePageController? _pageOf(LiveTool tool) =>
      _away.where((p) => p.watched.contains(tool)).firstOrNull;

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
    _onLeft?.call();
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
    _all.clear();
    _quiet.clear();
    _posted.clear();
    _anyRunning = false;
    notifyListeners();
  }
}

/// What a tool screen tells the strip: whether it runs, what it measures
/// and how far it got; and how to stop it.
mixin LiveTool<T extends StatefulWidget> on State<T> {
  LivePageController? _page;
  bool _wasRunning = false;

  /// On screen: in front, in the section and tab shown ([LiveMeasurements.
  /// isShown]); updated when any of that changes.
  bool _shown = false;

  bool get liveRunning;

  /// "Path monitor · 1.1.1.1".
  String get liveLabel;

  /// "34 rounds · 18 ms" — the screen's own status line, short.
  String get liveStatus;

  /// The latest round trips in milliseconds (null: lost), oldest first, for
  /// a small chart in the Measuring lists; none for a tool without one.
  List<double?> get liveSeries => const [];

  /// The unit of [liveSeries].
  String get liveUnit => 'ms';

  /// Stop (or pause) the measurement; what it measured is saved as when
  /// the screen's own Stop is pressed.
  void liveStop();

  /// Every change a screen shows goes through here, so starting and ending
  /// are seen without the screens saying so.
  @override
  void setState(VoidCallback fn) {
    super.setState(fn);
    final running = liveRunning;
    if (running == _wasRunning) return;
    _wasRunning = running;
    LiveMeasurements.instance._runningChanged(this, running);
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final shown =
        TickerMode.valuesOf(context).enabled &&
        Visibility.of(context) &&
        (ModalRoute.of(context)?.isCurrent ?? true);
    if (shown != _shown) {
      _shown = shown;
      // The Measuring lists mark it; not while this tree builds.
      scheduleMicrotask(LiveMeasurements.instance.changed);
    }
    LiveMeasurements.instance._all.add(this);
    final page = _LiveScope.maybeOf(context);
    if (page != _page) {
      _page?._tools.remove(this);
      _page = page?.._tools.add(this);
    }
  }

  @override
  void dispose() {
    final page = _page?.._tools.remove(this);
    LiveMeasurements.instance._forget(this);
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

  /// The route showing the page now.
  _LivePageState? _shownIn;

  /// The page is about to move to another route (list_detail.dart): the
  /// route it leaves lets go of it, so the page cannot be taken back there
  /// if that route builds once more before it goes.
  void release() => _shownIn?._release();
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
  bool _released = false;

  void _release() {
    if (mounted && !_released) setState(() => _released = true);
  }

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
    if (_released) return const SizedBox.shrink();
    if (!_left) page._shownIn = this;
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
  const LiveHost({super.key, required this.showOverview});

  /// Switches to the Overview tab and returns the navigator a page left
  /// with Back reopens in (a banner's Open, a tapped notification).
  final NavigatorState? Function() showOverview;

  @override
  State<LiveHost> createState() => _LiveHostState();
}

/// Whether HopLens has offered notifications once (on the first Back from a
/// running measurement).
const _offeredKey = 'notificationsOffered';

class _LiveHostState extends State<LiveHost> {
  final _live = LiveMeasurements.instance;
  Timer? _tick;
  bool _offering = false;

  @override
  void initState() {
    super.initState();
    _live._hosts++;
    _live.addListener(_changed);
    _live._onEnded = _ended;
    _live._onLeft = _offer;
    _live._openLeft = _open;
    MeasurementNotices.onTap = _tapped;
    MeasurementNotices.listen();
    _retick();
  }

  @override
  void dispose() {
    _live._hosts--;
    _live.removeListener(_changed);
    if (_live._onEnded == _ended) _live._onEnded = null;
    if (_live._onLeft == _offer) _live._onLeft = null;
    if (_live._openLeft == _open) _live._openLeft = null;
    if (MeasurementNotices.onTap == _tapped) MeasurementNotices.onTap = null;
    _tick?.cancel();
    super.dispose();
  }

  /// A measurement ended by itself: a notification if the app is in the
  /// background (whatever screen it was on), a banner if it was left with
  /// Back and the app is on screen.
  void _ended(LiveTool tool) {
    final state = WidgetsBinding.instance.lifecycleState;
    if (state == AppLifecycleState.hidden ||
        state == AppLifecycleState.paused) {
      unawaited(
        MeasurementNotices.post(
          id: _live._post(tool),
          title: tool.liveLabel,
          body: tool.liveStatus,
        ),
      );
      return;
    }
    final page = _live._pageOf(tool);
    if (page == null || !mounted) return;
    showBanner(
      context,
      title: tool.liveLabel,
      body: 'Done · ${tool.liveStatus}',
      action: 'Open',
      onOpen: () => _open(page),
    );
  }

  void _tapped(int id) {
    final tool = _live._posted.remove(id);
    final page = tool == null ? null : _live._pageOf(tool);
    if (page != null && mounted) _open(page);
  }

  void _open(LivePageController page) {
    if (!_live._away.contains(page)) return;
    final navigator = widget.showOverview();
    if (navigator != null) _reopen(navigator, page, apple: isApple(context));
  }

  /// After the first Back from a running measurement: may HopLens tell
  /// when one ends in the background? Asked once, before the system asks.
  Future<void> _offer() async {
    if (_offering) return;
    _offering = true;
    try {
      final prefs = await SharedPreferences.getInstance();
      if (prefs.getBool(_offeredKey) ?? false) return;
      final permission = await MeasurementNotices.permission();
      if (permission != NotifyPermission.undetermined) return;
      // The page slides away first.
      await Future<void>.delayed(const Duration(milliseconds: 450));
      if (!mounted) return;
      await prefs.setBool(_offeredKey, true);
      if (!mounted) return;
      if (await _askToNotify(context)) await MeasurementNotices.request();
    } finally {
      _offering = false;
    }
  }

  /// While something runs, the Measuring lists and the badge move every
  /// second; the tick after the last one ends shows it done.
  void _changed() {
    _retick();
    if (mounted) setState(() {});
  }

  void _retick() {
    if (_live.anyRunning) {
      _tick ??= Timer.periodic(const Duration(seconds: 1), (_) {
        if (!_live.anyRunning) {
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

/// The measurements running (and those left with Back that have ended), at
/// the top of Overview on a phone: each with its status, a tap to go to it,
/// Stop while it runs and a way to clear it once it is done.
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

  @override
  Widget build(BuildContext context) {
    final tools = _live.listed;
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
                    onPressed: () => _live.stop(t),
                  )
                : AdaptiveAction(
                    label: 'Clear ${t.liveLabel}',
                    icon: Icons.close,
                    cupertinoIcon: CupertinoIcons.clear,
                    onPressed: () => _live.dismiss(t),
                  ).build(context),
            onTap: () => _live.open(t),
          ),
      ],
    );
  }
}

/// Around a tool that shares its page with others (the target screen's
/// tabs): how to show it when it is opened from a Measuring list.
class RevealTool extends InheritedWidget {
  const RevealTool({super.key, required this.onReveal, required super.child});

  final VoidCallback onReveal;

  static VoidCallback? of(BuildContext context) =>
      context.getInheritedWidgetOfExactType<RevealTool>()?.onReveal;

  @override
  bool updateShouldNotify(RevealTool old) => false;
}

/// Shows a page left with Back again in [navigator]. The host lets go of it
/// in the frame the new route first builds it: the subtree moves, nothing
/// restarts.
void _reopen(
  NavigatorState navigator,
  LivePageController page, {
  required bool apple,
}) {
  LiveMeasurements.instance._attach(page);
  navigator.push(
    apple
        ? CupertinoPageRoute<void>(
            title: page.title,
            builder: (_) => LivePage.reopen(page),
          )
        : MaterialPageRoute<void>(builder: (_) => LivePage.reopen(page)),
  );
}

/// "Tell you when it ends?" — true for Allow.
Future<bool> _askToNotify(BuildContext context) async {
  const title = 'Tell you when it ends?';
  const body =
      'If HopLens is in the background when a measurement you started ends, '
      'a notification can show its result. It is made on this phone; '
      'nothing is sent anywhere.';
  final bool? yes;
  if (isApple(context)) {
    yes = await showCupertinoDialog<bool>(
      context: context,
      builder: (ctx) => CupertinoAlertDialog(
        title: const Text(title),
        content: const Text(body),
        actions: [
          CupertinoDialogAction(
            onPressed: () => Navigator.of(ctx).pop(false),
            child: const Text('Not now'),
          ),
          CupertinoDialogAction(
            isDefaultAction: true,
            onPressed: () => Navigator.of(ctx).pop(true),
            child: const Text('Allow'),
          ),
        ],
      ),
    );
  } else {
    yes = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: const Text(title),
        content: const Text(body),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(false),
            child: const Text('Not now'),
          ),
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(true),
            child: const Text('Allow'),
          ),
        ],
      ),
    );
  }
  return yes ?? false;
}
