import 'dart:async';

import 'package:cupertino_ui/cupertino_ui.dart';
import 'package:material_ui/material_ui.dart';

import '../about/about_screen.dart';
import '../bandwidth/bandwidth_screen.dart';
import '../lookup/lookup_screen.dart';
import '../monitor/path_monitor_screen.dart';
import '../mtu/path_mtu_screen.dart';
import '../scan/lan_scan_screen.dart';
import '../scan/port_scan_screen.dart';
import '../subnet/subnet_screen.dart';
import '../tls/tls_screen.dart';
import '../wol/wake_screen.dart';
import '../workspace/workspace_screen.dart';
import '../net/net_engine.dart';
import '../net/target_kind.dart';
import '../netinfo/network_info_screen.dart';
import '../ping/ping_screen.dart';
import '../target/target_screen.dart';
import '../trace/traceroute_screen.dart';
import '../doctor/doctor_baseline.dart' show SavedRun;
import '../doctor/doctor_screen.dart';
import '../doctor/saved_runs.dart'
    show OpenedFiles, SavedRunPage, keepComputerRun, savedRunTitle;
import '../history/history_screen.dart';
import '../ui/numbers.dart';
import '../ui/pointer.dart';
import '../ui/adaptive.dart';
import '../ui/list_detail.dart';
import '../ui/live.dart';
import 'favourites_screen.dart';
import 'measuring.dart';
import 'saved_targets.dart';

/// Top level: Overview, History and Tools. Phones: a tab bar on iOS and an
/// M3 navigation bar on Android. Larger windows (docs/ux/screen-sizes.md): a
/// navigation rail on Android from 600 wide, a sidebar on iPad from 840.
class HomeShell extends StatefulWidget {
  const HomeShell({super.key, required this.engine});

  final NetEngine engine;

  @override
  State<HomeShell> createState() => _HomeShellState();
}

class _HomeShellState extends State<HomeShell> {
  /// Android: the open section, shared with the rail ([AppFrame]).
  ShellTabs? _shared;
  final _local = ShellTabs();
  ShellTabs get _sections => _shared ?? _local;
  int get _tab => _sections.value;
  set _tab(int i) => _sections.value = i;
  late final _iosTabs = CupertinoTabController()..addListener(_iosTabChanged);

  /// iOS: each tab's own navigation stack (Overview's reopens measurements),
  /// and a watch on each, for the iPad tab bar at the top, shown only on a
  /// tab's first page.
  final _navigators = List.generate(3, (_) => GlobalKey<NavigatorState>());
  late final _watches = List.generate(3, (_) => _StackWatch(_stackChanged));

  void _stackChanged() => WidgetsBinding.instance.addPostFrameCallback((_) {
    if (mounted) setState(() {});
  });

  bool _atRoot(int tab) => !(_navigators[tab].currentState?.canPop() ?? false);

  /// Each tab keeps its pages and their state when the window changes from
  /// tabs to a sidebar or a rail and back (rotation, resizing, unfolding).
  final _tabKeys = List.generate(3, (_) => GlobalKey());
  final _pagesKey = GlobalKey();

  void _iosTabChanged() => setState(() {});
  void _tabChanged() => setState(() {});

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final shared = ShellTabs.maybeOf(context);
    if (shared != _shared) {
      _sections.removeListener(_tabChanged);
      _shared = shared;
      _sections.addListener(_tabChanged);
    }
  }

  @override
  void initState() {
    super.initState();
    _local.addListener(_tabChanged);
    LiveMeasurements.instance.reveal = _reveal;
    OpenedFiles.onOpened = _opened;
    // A file that started the app is taken once the tabs are built.
    WidgetsBinding.instance.addPostFrameCallback((_) => OpenedFiles.listen());
  }

  /// "Open in HopLens": a run `hoplens doctor --save` wrote, kept with the
  /// saved runs and shown over Overview; what is wrong with it otherwise.
  Future<void> _opened({String? text, String? error}) async {
    if (!mounted) return;
    if (text == null) {
      showNotice(context, 'Not opened: ${error ?? 'no file'}', error: true);
      return;
    }
    final SavedRun run;
    try {
      run = await keepComputerRun(widget.engine, text);
    } on FormatException catch (e) {
      if (mounted) showNotice(context, e.message, error: true);
      return;
    }
    if (!mounted) return;
    final navigator = _showOverview();
    if (navigator == null) return;
    unawaited(
      pushPage<bool>(
        context,
        navigator: navigator,
        title: savedRunTitle(run),
        builder: (_) => SavedRunPage(engine: widget.engine, run: run),
      ),
    );
  }

  /// A measurement opened from a Measuring list, still on its page: its
  /// section, the pages over it closed as with Back (from its own navigator
  /// out to the app's), its tab of a target.
  void _reveal(LiveTool tool) {
    final at = tool.context;
    final section = _SectionIndex.of(at);
    if (section != null) {
      if (isApple(context)) {
        _iosTabs.index = section;
      } else {
        _tab = section;
      }
    }
    BuildContext? c = at;
    while (c != null) {
      final route = ModalRoute.of(c);
      final navigator = route?.navigator;
      if (route == null || navigator == null) break;
      if (!route.isCurrent) navigator.popUntil((r) => r == route);
      c = navigator.context;
    }
    RevealTool.of(at)?.call();
  }

  @override
  void dispose() {
    final live = LiveMeasurements.instance;
    if (live.reveal == _reveal) live.reveal = null;
    if (OpenedFiles.onOpened == _opened) OpenedFiles.onOpened = null;
    _sections.removeListener(_tabChanged);
    _local.dispose();
    _iosTabs.dispose();
    super.dispose();
  }

  Widget _page(int i) => switch (i) {
    0 => OverviewScreen(engine: widget.engine),
    // In a wide window, the list beside the opened run or tool.
    1 => ListDetail(
      list: HistoryScreen(engine: widget.engine),
      empty: const EmptyPane(
        icon: AdaptiveIcon(Icons.history, CupertinoIcons.clock),
        text: 'Choose a run to see it here.',
      ),
    ),
    _ => ListDetail(
      list: ToolsScreen(engine: widget.engine),
      empty: const EmptyPane(
        icon: AdaptiveIcon(Icons.handyman_outlined, CupertinoIcons.wrench),
        text: 'Choose a tool to open it here.',
      ),
    ),
  };

  static const _labels = ['Overview', 'History', 'Tools'];

  @override
  Widget build(BuildContext context) => Stack(
    fit: StackFit.expand,
    children: [
      // Laid out for the room it gets; the sections learn their width from
      // the window before that (a page pushed over them moves by it).
      SectionWidth(
        width: _sectionWidth(context),
        child: LayoutBuilder(
          builder: (context, c) => _tabs(context, c.maxWidth),
        ),
      ),
      // Measurements left with Back keep running here, off screen.
      Positioned.fill(child: LiveHost(showOverview: _showOverview)),
    ],
  );

  /// Overview, where measurements left with Back are listed, and the
  /// navigator to reopen one in.
  NavigatorState? _showOverview() {
    if (isApple(context)) {
      _iosTabs.index = 0;
      return _navigators[0].currentState;
    }
    _tab = 0;
    return Navigator.of(context);
  }

  /// iOS: tab [i] with its own navigation stack, as iOS apps do. The root
  /// titles label the Back button of pages pushed above them.
  Widget _iosTab(int i, {required bool sidebar}) => KeyedSubtree(
    key: _tabKeys[i],
    child: _SectionIndex(
      index: i,
      child: CupertinoTabView(
        navigatorKey: _navigators[i],
        navigatorObservers: [_watches[i]],
        defaultTitle: i == 0 && !sidebar ? 'HopLens' : _labels[i],
        builder: (_) => _page(i),
      ),
    ),
  );

  Widget _tabs(BuildContext context, double width) {
    if (isApple(context)) {
      final i = _iosTabs.index;
      // Every tab built, as on Android: the same tabs, with their pages and
      // state, move between the tab bar and the sidebar.
      final tabs = IndexedStack(
        key: _pagesKey,
        index: i,
        children: [
          for (var t = 0; t < 3; t++) _iosTab(t, sidebar: expandedWidth(width)),
        ],
      );
      if (mediumWidth(width) && !expandedWidth(width)) {
        return _TopTabs(
          selected: i,
          onSelected: (n) => _iosTabs.index = n,
          shown: _atRoot(i),
          labels: _labels,
          child: tabs,
        );
      }
      if (expandedWidth(width)) {
        return _Sidebar.layout(
          context,
          width: width,
          selected: i,
          onSelected: (n) => _iosTabs.index = n,
          icon: (n) => _icon(n, selected: n == i),
          child: tabs,
        );
      }
      return _IosTabScaffold(
        tabBar: CupertinoTabBar(
          currentIndex: i,
          onTap: (n) => _iosTabs.index = n,
          items: [
            for (var t = 0; t < 3; t++)
              BottomNavigationBarItem(
                icon: _icon(t, selected: false),
                label: _labels[t],
              ),
          ],
        ),
        child: tabs,
      );
    }
    final pages = IndexedStack(
      key: _pagesKey,
      index: _tab,
      children: [
        for (var i = 0; i < 3; i++) _SectionIndex(index: i, child: _page(i)),
      ],
    );
    // A tablet's rail is the app's, beside every page (AppFrame).
    if (AppFrame.railShown(context)) return Scaffold(body: pages);
    return Scaffold(
      body: pages,
      bottomNavigationBar: NavigationBar(
        selectedIndex: _tab,
        onDestinationSelected: (i) => _tab = i,
        destinations: [
          for (var i = 0; i < 3; i++)
            NavigationDestination(
              icon: _sectionIcon(context, i, selected: false),
              selectedIcon: _sectionIcon(context, i, selected: true),
              label: _labels[i],
            ),
        ],
      ),
    );
  }

  /// A section's width in the window as it is now: the window less the
  /// sidebar or the rail, as [_tabs] lays them out.
  double _sectionWidth(BuildContext context) {
    final w = MediaQuery.sizeOf(context).width;
    if (isApple(context)) {
      return expandedWidth(w) ? w - _Sidebar.widthFor(w) : w;
    }
    // Android: AppFrame already gives the app the room beside the rail.
    return w;
  }

  Widget _icon(int i, {required bool selected}) =>
      _sectionIcon(context, i, selected: selected);
}

const _sectionLabels = _HomeShellState._labels;

Widget _sectionIcon(BuildContext context, int i, {required bool selected}) {
  final apple = isApple(context);
  final icon = Icon(switch ((i, apple, selected)) {
    (0, true, _) => CupertinoIcons.dot_radiowaves_left_right,
    (1, true, _) => CupertinoIcons.clock,
    (_, true, _) => CupertinoIcons.wrench,
    (0, false, false) => Icons.radar_outlined,
    (0, false, true) => Icons.radar,
    (1, false, false) => Icons.history_outlined,
    (1, false, true) => Icons.history,
    (_, false, false) => Icons.handyman_outlined,
    (_, false, true) => Icons.handyman,
  });
  return i == 0 ? _LiveBadge(child: icon) : icon;
}

/// The open section on Android, shared by the rail ([AppFrame]) and
/// [HomeShell] through [ShellScope]; with the app's navigator, which the rail
/// returns to its first page.
class ShellTabs extends ValueNotifier<int> {
  ShellTabs() : super(0);

  final navigator = GlobalKey<NavigatorState>();

  /// Watches the app's navigator for dialogs and sheets.
  final modals = ModalWatch();

  static ShellTabs? maybeOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<ShellScope>()?.tabs;

  /// Opens section [i] from the rail: the pages over the sections close as
  /// with Back (a measurement on one keeps running, listed on Overview).
  void select(int i) {
    navigator.currentState?.popUntil((r) => r.isFirst);
    value = i;
  }

  @override
  void dispose() {
    modals.barrier.dispose();
    super.dispose();
  }
}

/// Puts [tabs] above the app, for its rail and its sections.
class ShellScope extends InheritedWidget {
  const ShellScope({super.key, required this.tabs, required super.child});

  final ShellTabs tabs;

  @override
  bool updateShouldNotify(ShellScope old) => old.tabs != tabs;
}

/// Android from 600 wide: the navigation rail beside the whole app, so the
/// pages opened from a section stay beside it (Material 3: the rail stays
/// in place across a destination's pages), above them the app's navigator
/// with the room that is left. A dialog or a sheet dims and blocks it too.
class AppFrame extends StatelessWidget {
  const AppFrame({super.key, required this.child});

  /// The app's navigator.
  final Widget child;

  /// True inside the app when the rail is beside it.
  static bool railShown(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<_RailShown>() != null;

  /// The rail as wide as its longest label at the user's text size, and
  /// known before layout (the app beside it lays out for the rest).
  static double railWidth(BuildContext context) {
    final style = Theme.of(context).textTheme.labelMedium
        ?.copyWith(fontWeight: FontWeight.w700);
    var widest = 0.0;
    for (final label in _sectionLabels) {
      final p = TextPainter(
        text: TextSpan(text: label, style: style),
        textDirection: TextDirection.ltr,
        textScaler: MediaQuery.textScalerOf(context),
      )..layout();
      if (p.width > widest) widest = p.width;
      p.dispose();
    }
    return widest + 32 > 80 ? widest + 32 : 80;
  }

  /// The expanded rail: 256 (Material's), wider for large text.
  static double extendedRailWidth(BuildContext context) {
    final style = Theme.of(context).textTheme.labelLarge;
    var widest = 0.0;
    for (final label in _sectionLabels) {
      final p = TextPainter(
        text: TextSpan(text: label, style: style),
        textDirection: TextDirection.ltr,
        textScaler: MediaQuery.textScalerOf(context),
      )..layout();
      if (p.width > widest) widest = p.width;
      p.dispose();
    }
    return widest + 112 > 256 ? widest + 112 : 256;
  }

  @override
  Widget build(BuildContext context) {
    final media = MediaQuery.of(context);
    final tabs = ShellTabs.maybeOf(context);
    if (tabs == null || isApple(context) || !mediumWidth(media.size.width)) {
      return child;
    }
    // A large window (1200 and up, a 10" tablet on its side): the expanded
    // rail, labels beside the icons and what is measuring under them.
    final extended = media.size.width >= 1200;
    final rail = extended ? extendedRailWidth(context) : railWidth(context);
    final width = media.size.width - rail - media.padding.left;
    return Material(
      child: Row(
        children: [
          SafeArea(
            right: false,
            child: ValueListenableBuilder<Color?>(
              valueListenable: tabs.modals.barrier,
              builder: (context, barrier, _) => Stack(
                children: [
                  IgnorePointer(
                    ignoring: barrier != null,
                    child: ValueListenableBuilder<int>(
                      valueListenable: tabs,
                      builder: (context, tab, _) => NavigationRail(
                        minWidth: extended ? 80 : rail,
                        minExtendedWidth: extended ? rail : null,
                        extended: extended,
                        scrollable: extended,
                        trailing: extended ? RailMeasuring(width: rail) : null,
                        selectedIndex: tab,
                        onDestinationSelected: tabs.select,
                        labelType: extended
                            ? NavigationRailLabelType.none
                            : NavigationRailLabelType.all,
                        destinations: [
                          for (var i = 0; i < 3; i++)
                            NavigationRailDestination(
                              icon: _sectionIcon(context, i, selected: false),
                              selectedIcon: _sectionIcon(
                                context,
                                i,
                                selected: true,
                              ),
                              label: Text(_sectionLabels[i]),
                            ),
                        ],
                      ),
                    ),
                  ),
                  Positioned.fill(
                    child: IgnorePointer(
                      child: AnimatedContainer(
                        duration: const Duration(milliseconds: 200),
                        color: barrier ?? const Color(0x00000000),
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ),
          // The rail keeps the left inset (a camera cutout on its side).
          Expanded(
            child: MediaQuery(
              data: media
                  .removePadding(removeLeft: true)
                  .removeViewPadding(removeLeft: true)
                  .copyWith(size: Size(width, media.size.height)),
              // Its own semantics container: modal routes block what was
              // painted before them, and the rail stays readable.
              child: Semantics(
                container: true,
                explicitChildNodes: true,
                child: _RailShown(child: child),
              ),
            ),
          ),
        ],
      ),
    );
  }
}

/// Which section a widget is in (Overview 0, History 1, Tools 2).
class _SectionIndex extends InheritedWidget {
  const _SectionIndex({required this.index, required super.child});

  final int index;

  static int? of(BuildContext context) =>
      context.getInheritedWidgetOfExactType<_SectionIndex>()?.index;

  @override
  bool updateShouldNotify(_SectionIndex old) => old.index != index;
}

class _RailShown extends InheritedWidget {
  const _RailShown({required super.child});

  @override
  bool updateShouldNotify(_RailShown old) => false;
}

/// The barrier colour of the dialog or sheet on top of the app's navigator,
/// if one is open.
class ModalWatch extends NavigatorObserver {
  final barrier = ValueNotifier<Color?>(null);
  final _open = <Route<dynamic>>[];

  void _update() {
    final top = _open.lastOrNull;
    barrier.value = top is ModalRoute
        ? (top.barrierColor ?? const Color(0x8A000000))
        : null;
  }

  void _add(Route<dynamic>? route) {
    if (route is PopupRoute) {
      _open.add(route);
      _update();
    }
  }

  void _remove(Route<dynamic>? route) {
    if (_open.remove(route)) _update();
  }

  @override
  void didPush(Route<dynamic> route, Route<dynamic>? previousRoute) =>
      _add(route);

  @override
  void didPop(Route<dynamic> route, Route<dynamic>? previousRoute) =>
      _remove(route);

  @override
  void didRemove(Route<dynamic> route, Route<dynamic>? previousRoute) =>
      _remove(route);

  @override
  void didReplace({Route<dynamic>? newRoute, Route<dynamic>? oldRoute}) {
    _remove(oldRoute);
    _add(newRoute);
  }
}

/// iOS on a phone (and an iPad up to 840 wide): the tabs above a tab bar,
/// laid out as `CupertinoTabScaffold` does (a translucent bar the content
/// scrolls under; the keyboard covers it). Unlike it, every tab is built
/// from the start, so a tab keeps its pages when the window changes to the
/// sidebar and back, even one never opened in this layout.
/// Calls [onChange] when its navigator's stack changes.
class _StackWatch extends NavigatorObserver {
  _StackWatch(this.onChange);

  final VoidCallback onChange;

  @override
  void didPush(Route<dynamic> route, Route<dynamic>? previousRoute) =>
      onChange();

  @override
  void didPop(Route<dynamic> route, Route<dynamic>? previousRoute) =>
      onChange();

  @override
  void didRemove(Route<dynamic> route, Route<dynamic>? previousRoute) =>
      onChange();

  @override
  void didReplace({Route<dynamic>? newRoute, Route<dynamic>? oldRoute}) =>
      onChange();
}

/// iPad between 600 and 840 pt (an 11" or mini upright, a narrower window):
/// the tab bar at the top, as iPadOS 18 has it — a capsule in the middle
/// of the navigation bar's row, over each tab's first page (whose own
/// title then stays in its large title), gone on the pages opened from it,
/// as iPadOS 26 hides it there (Apple HIG, "Tab bars").
class _TopTabs extends StatelessWidget {
  const _TopTabs({
    required this.selected,
    required this.onSelected,
    required this.shown,
    required this.labels,
    required this.child,
  });

  final int selected;
  final ValueChanged<int> onSelected;

  /// On a tab's first page.
  final bool shown;
  final List<String> labels;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final top = MediaQuery.paddingOf(context).top;
    return DecoratedBox(
      decoration: BoxDecoration(
        color: CupertinoTheme.of(context).scaffoldBackgroundColor,
      ),
      child: Stack(
        children: [
          Positioned.fill(child: TopTabBarShown(child: child)),
          Positioned(
            top: top + 5,
            left: 0,
            right: 0,
            child: Center(
              child: IgnorePointer(
                ignoring: !shown,
                child: AnimatedOpacity(
                  opacity: shown ? 1 : 0,
                  duration: const Duration(milliseconds: 150),
                  child: ExcludeSemantics(
                    excluding: !shown,
                    child: _capsule(context),
                  ),
                ),
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _capsule(BuildContext context) {
    final tint = CupertinoTheme.of(context).primaryColor;
    return MediaQuery.withClampedTextScaling(
      maxScaleFactor: 1.3,
      child: Container(
        padding: const EdgeInsets.all(3),
        decoration: BoxDecoration(
          color: CupertinoColors.secondarySystemGroupedBackground.resolveFrom(
            context,
          ),
          borderRadius: BorderRadius.circular(20),
          border: Border.all(
            color: CupertinoColors.separator.resolveFrom(context),
            width: 0.5,
          ),
          boxShadow: const [
            BoxShadow(
              color: Color(0x14000000),
              blurRadius: 12,
              offset: Offset(0, 2),
            ),
          ],
        ),
        child: Semantics(
          container: true,
          explicitChildNodes: true,
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              for (var i = 0; i < labels.length; i++)
                _segment(context, i, tint),
            ],
          ),
        ),
      ),
    );
  }

  Widget _segment(BuildContext context, int i, Color tint) {
    final on = i == selected;
    final text = Text(
      labels[i],
      style: CupertinoTheme.of(context).textTheme.textStyle.copyWith(
        fontSize: 15,
        fontWeight: on ? FontWeight.w600 : FontWeight.w400,
        color: on ? tint : CupertinoColors.label.resolveFrom(context),
      ),
    );
    return Semantics(
      button: true,
      selected: on,
      label: labels[i],
      excludeSemantics: true,
      onTap: () => onSelected(i),
      child: PointerHover(
        builder: (context, over) => GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: () => onSelected(i),
          child: AnimatedContainer(
            duration: const Duration(milliseconds: 150),
            constraints: const BoxConstraints(minHeight: 34, minWidth: 44),
            padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 7),
            decoration: BoxDecoration(
              color: on
                  ? CupertinoColors.tertiarySystemFill.resolveFrom(context)
                  : over
                  ? CupertinoColors.quaternarySystemFill.resolveFrom(context)
                  : CupertinoColors.quaternarySystemFill
                        .resolveFrom(context)
                        .withValues(alpha: 0),
              borderRadius: BorderRadius.circular(17),
            ),
            child: i == 0 ? _LiveBadge(child: text) : text,
          ),
        ),
      ),
    );
  }
}

class _IosTabScaffold extends StatelessWidget {
  const _IosTabScaffold({required this.tabBar, required this.child});

  final CupertinoTabBar tabBar;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final media = MediaQuery.of(context);
    var inner = media.removeViewInsets(removeBottom: true);
    var padding = EdgeInsets.only(bottom: media.viewInsets.bottom);
    // Padded for the bar unless a keyboard already covers it.
    if (tabBar.preferredSize.height > media.viewInsets.bottom) {
      final bottom = tabBar.preferredSize.height + media.padding.bottom;
      if (tabBar.opaque(context)) {
        padding = EdgeInsets.only(bottom: bottom);
        inner = inner.removePadding(removeBottom: true);
      } else {
        inner = inner.copyWith(padding: inner.padding.copyWith(bottom: bottom));
      }
    }
    return DecoratedBox(
      decoration: BoxDecoration(
        color: CupertinoTheme.of(context).scaffoldBackgroundColor,
      ),
      child: Stack(
        children: [
          MediaQuery(
            data: inner,
            child: Padding(padding: padding, child: child),
          ),
          MediaQuery.withNoTextScaling(
            child: Align(alignment: Alignment.bottomCenter, child: tabBar),
          ),
        ],
      ),
    );
  }
}

/// The open section beside a sidebar or a rail: its window is the part it
/// gets (size, and no left inset, which the panel keeps), so its pages lay
/// out for that width.
class _BesidePanel extends StatelessWidget {
  const _BesidePanel({
    required this.sidebar,
    required this.width,
    required this.child,
  });

  final bool sidebar;

  /// The section's width: the window's less the sidebar or the rail.
  final double width;
  final Widget child;

  /// True on a page shown beside the iPad sidebar.
  static bool sidebarOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<_SidebarShown>() != null;

  @override
  Widget build(BuildContext context) {
    final media = MediaQuery.of(context);
    final page = MediaQuery(
      data: media
          .removePadding(removeLeft: true)
          .removeViewPadding(removeLeft: true)
          .copyWith(size: Size(width, media.size.height)),
      child: child,
    );
    // A semantics container of its own: the section's navigator blocks
    // what was painted before it (its routes' barriers), and the sidebar
    // or rail beside it has to stay readable.
    return Semantics(
      container: true,
      explicitChildNodes: true,
      child: sidebar ? _SidebarShown(child: page) : page,
    );
  }
}

class _SidebarShown extends InheritedWidget {
  const _SidebarShown({required super.child});

  @override
  bool updateShouldNotify(_SidebarShown oldWidget) => false;
}

/// iPad, from 840 wide: the sections in a sidebar beside the open one, as
/// iPadOS apps do (Apple HIG, Sidebars).
class _Sidebar extends StatelessWidget {
  const _Sidebar({
    required this.selected,
    required this.onSelected,
    required this.icon,
  });

  final int selected;
  final ValueChanged<int> onSelected;
  final Widget Function(int i) icon;

  /// The sidebar's width in a window [width] wide.
  static double widthFor(double width) => width >= 1200 ? 320 : 280;

  static Widget layout(
    BuildContext context, {
    required double width,
    required int selected,
    required ValueChanged<int> onSelected,
    required Widget Function(int i) icon,
    required Widget child,
  }) {
    final sidebar = widthFor(width);
    return Row(
      children: [
        SizedBox(
          width: sidebar,
          child: _Sidebar(
            selected: selected,
            onSelected: onSelected,
            icon: icon,
          ),
        ),
        Expanded(
          child: _BesidePanel(
            sidebar: true,
            width: width - sidebar,
            child: child,
          ),
        ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final tint = CupertinoTheme.of(context).primaryColor;
    final theme = CupertinoTheme.of(context).textTheme;
    return DecoratedBox(
      decoration: BoxDecoration(
        color: CupertinoColors.secondarySystemGroupedBackground.resolveFrom(
          context,
        ),
        border: Border(
          right: BorderSide(
            color: CupertinoColors.separator.resolveFrom(context),
            width: 0,
          ),
        ),
      ),
      child: SafeArea(
        right: false,
        child: ListView(
          padding: const EdgeInsets.fromLTRB(10, 0, 10, 16),
          children: [
            Semantics(
              header: true,
              child: SizedBox(
                height: 44,
                child: Center(
                  child: Text(
                    'HopLens',
                    style: theme.navTitleTextStyle,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                  ),
                ),
              ),
            ),
            const SizedBox(height: 8),
            for (var i = 0; i < 3; i++)
              _row(context, i, tint: tint, style: theme.textStyle),
            // What is measuring, in sight from every section.
            const SidebarMeasuring(),
          ],
        ),
      ),
    );
  }

  Widget _row(
    BuildContext context,
    int i, {
    required Color tint,
    required TextStyle style,
  }) {
    final on = i == selected;
    final color = on ? CupertinoColors.white : null;
    return Semantics(
      container: true,
      selected: on,
      button: true,
      excludeSemantics: true,
      label: _HomeShellState._labels[i],
      onTap: () => onSelected(i),
      child: Padding(
        padding: const EdgeInsets.symmetric(vertical: 1),
        child: PointerHover(
          builder: (context, over) => CupertinoButton(
            padding: EdgeInsets.zero,
            minimumSize: const Size(44, 44),
            pressedOpacity: on ? 1 : 0.6,
            onPressed: () => onSelected(i),
            child: DecoratedBox(
              decoration: BoxDecoration(
                color: on
                    ? tint
                    : over
                    ? CupertinoColors.systemFill.resolveFrom(context)
                    : null,
                borderRadius: BorderRadius.circular(10),
              ),
              child: Padding(
                padding: const EdgeInsets.symmetric(
                  horizontal: 10,
                  vertical: 11,
                ),
                child: Row(
                  children: [
                    IconTheme.merge(
                      data: IconThemeData(color: color ?? tint, size: 22),
                      child: icon(i),
                    ),
                    const SizedBox(width: 12),
                    Expanded(
                      child: Text(
                        _HomeShellState._labels[i],
                        style: style.copyWith(
                          color:
                              color ??
                              CupertinoColors.label.resolveFrom(context),
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// The number of measurements left running with Back, on the Overview tab
/// where they are listed.
class _LiveBadge extends StatelessWidget {
  const _LiveBadge({required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: LiveMeasurements.instance,
    builder: (context, _) {
      final n = LiveMeasurements.instance.running;
      final apple = isApple(context);
      return Badge(
        isLabelVisible: n > 0,
        backgroundColor: apple
            ? CupertinoColors.systemRed.resolveFrom(context)
            : null,
        textColor: apple ? CupertinoColors.white : null,
        label: Text('$n', semanticsLabel: '$n measuring'),
        child: child,
      );
    },
  );
}

/// Target-first start screen: enter a host once, see this network at a
/// glance, start common checks in one tap.
class OverviewScreen extends StatefulWidget {
  const OverviewScreen({super.key, required this.engine});

  final NetEngine engine;

  @override
  State<OverviewScreen> createState() => _OverviewScreenState();
}

typedef _Router = ({String? ip, double? ms, HopInfo? info});

class _OverviewScreenState extends State<OverviewScreen> {
  final _target = TextEditingController();
  PublicIp? _v4;
  String? _v4Error;
  PublicIp? _v6;
  String? _v6Error;
  _Router? _router;
  bool _loading = true;
  int _run = 0;

  @override
  void initState() {
    super.initState();
    _refresh();
    SavedTargets.instance.load();
    _target.addListener(_typed);
  }

  @override
  void dispose() {
    _run++;
    _target.dispose();
    super.dispose();
  }

  TargetKind _kind = TargetKind.empty;

  void _typed() {
    final kind = classifyTarget(_target.text).kind;
    if (kind != _kind) setState(() => _kind = kind);
  }

  /// What the field holds, under it: catches typos before Go, and shows
  /// what "router" and "my IP" stand for.
  String _helper() => switch (_kind) {
    TargetKind.empty => 'Also: “router”, “my IP”',
    TargetKind.ipv4 => 'IPv4 address',
    TargetKind.ipv6 => 'IPv6 address',
    TargetKind.host => 'Host name',
    TargetKind.asn => 'AS number · opens its WHOIS',
    TargetKind.router =>
      _router?.ip == null ? 'Your router' : 'Your router · ${_router!.ip}',
    TargetKind.myIp => switch (_v4?.ip ?? _v6?.ip) {
      null => 'Your public address',
      final ip => 'Your public address · $ip',
    },
    TargetKind.invalid => 'Not a host name, IP address or AS number',
  };

  Future<void> _refresh() async {
    final run = ++_run;
    setState(() {
      _loading = true;
      _v4 = null;
      _v4Error = null;
      _v6 = null;
      _v6Error = null;
      _router = null;
    });
    final e = widget.engine;
    final v4 = e
        .publicIp(ipv6: false)
        .then<void>(
          (v) => _v4 = v,
          onError: (Object err) => _v4Error = errorText(err),
        );
    final v6 = e
        .publicIp(ipv6: true)
        .then<void>(
          (v) => _v6 = v,
          onError: (Object err) => _v6Error = errorText(err),
        );
    final hop = probeFirstHop(e, firstSeq: 0xf100).then<void>((h) async {
      final ip = h.responders.firstOrNull;
      final info = ip == null ? null : await e.hopInfo(ip);
      _router = (ip: ip, ms: h.avgMs, info: info);
    }, onError: (Object _) => _router = (ip: null, ms: null, info: null));
    await Future.wait([v4, v6, hop]);
    if (mounted && run == _run) setState(() => _loading = false);
  }

  Future<void> _open([String? text]) async {
    final (:kind, :target) = classifyTarget(text ?? _target.text);
    if (kind == TargetKind.empty) return;
    FocusManager.instance.primaryFocus?.unfocus();
    switch (kind) {
      case TargetKind.asn:
        SavedTargets.instance.addRecent(target);
        pushPage(
          context,
          title: target,
          builder: (_) => LookupScreen(
            engine: widget.engine,
            initialQuery: target,
            initialMode: LookupMode.whois,
            autoRun: true,
          ),
        );
      case TargetKind.router:
        final ip = _router?.ip ?? await _probeRouter();
        if (!mounted) return;
        if (ip == null) {
          showNotice(
            context,
            'Your router does not answer probes; Network info may show its '
            'address.',
            error: true,
          );
          return;
        }
        openTarget(context, engine: widget.engine, host: ip);
      case TargetKind.myIp:
        final ip = _v4?.ip ?? _v6?.ip;
        if (ip == null) {
          showNotice(
            context,
            _loading
                ? 'Still detecting your public address — try again in a moment.'
                : 'Your public address could not be detected.',
            error: !_loading,
          );
          return;
        }
        openTarget(context, engine: widget.engine, host: ip);
      default:
        openTarget(context, engine: widget.engine, host: target);
    }
  }

  /// The first hop, when Overview has not found it yet.
  Future<String?> _probeRouter() async {
    try {
      final h = await probeFirstHop(widget.engine, firstSeq: 0xf200);
      return h.responders.firstOrNull;
    } catch (_) {
      return null;
    }
  }

  Widget _publicTile(String family, PublicIp? p, String? error) {
    final asn = p?.asn;
    return AdaptiveTile(
      icon: const AdaptiveIcon(Icons.public, CupertinoIcons.globe),
      title: 'Public $family',
      subtitle: p != null
          ? [
              p.ip,
              if (asn != null)
                'AS${asn.asn}${asn.asName == null ? '' : ' ${asn.asName}'}',
            ].join(' · ')
          : _loading && error == null
          ? 'Detecting…'
          : (error ?? 'Unavailable'),
      trailing: _loading && p == null && error == null
          ? const AdaptiveSpinner()
          : null,
      onTap: p == null
          ? null
          : () => openHostInfo(context, engine: widget.engine, host: p.ip),
    );
  }

  String? _ms(double? v) => v == null ? null : msText(v);

  bool _beside(BuildContext context) => _BesidePanel.sidebarOf(context);

  @override
  Widget build(BuildContext context) {
    final e = widget.engine;
    final v4 = _v4;
    final router = _router;
    final routerIp = router?.ip;

    final search = AdaptiveTextField(
      controller: _target,
      label: 'Host, IP address or AS number',
      helper: _helper(),
      prefix: const AdaptiveIcon(Icons.search, CupertinoIcons.search),
      onSubmitted: _open,
    );
    final network = AdaptiveSection(
      header: 'This network',
      children: [
        _publicTile('IPv4', v4, _v4Error),
        _publicTile('IPv6', _v6, _v6Error),
        AdaptiveTile(
          icon: const AdaptiveIcon(Icons.router_outlined, CupertinoIcons.wifi),
          title: 'Router',
          subtitle: routerIp != null
              ? [
                  routerIp,
                  if (router?.info?.hostname != null) router!.info!.hostname!,
                ].join(' · ')
              : router == null
              ? 'Probing the first hop…'
              : 'Does not answer ICMP',
          trailing: router == null
              ? const AdaptiveSpinner()
              : _ms(router.ms) == null
              ? null
              : Text(
                  _ms(router.ms)!,
                  style: const TextStyle(
                    fontFeatures: [FontFeature.tabularFigures()],
                  ),
                ),
          onTap: routerIp == null
              ? null
              : () => showHopActions(
                  context,
                  engine: e,
                  ttl: 1,
                  ip: routerIp,
                  info: router?.info,
                ),
        ),
        AdaptiveTile(
          icon: const AdaptiveIcon(Icons.radar, CupertinoIcons.scope),
          title: 'Devices on this network',
          subtitle: 'LAN scan',
          onTap: () => pushPage(
            context,
            title: 'LAN scan',
            builder: (_) => LanScanScreen(engine: e),
          ),
        ),
        AdaptiveTile(
          icon: const AdaptiveIcon(
            Icons.lan_outlined,
            CupertinoIcons.list_bullet,
          ),
          title: 'Network details',
          subtitle: 'Interfaces and first hop',
          onTap: () => pushPage(
            context,
            title: 'Network info',
            builder: (_) => NetworkInfoScreen(engine: e),
          ),
        ),
      ],
    );
    final quick = AdaptiveSection(
      header: 'Quick checks',
      footer: 'Tap a hop in any trace for ping, monitoring and WHOIS.',
      children: [
        AdaptiveTile(
          icon: const AdaptiveIcon(
            Icons.network_ping,
            CupertinoIcons.waveform_path,
          ),
          title: 'Ping the router',
          subtitle: routerIp ?? 'Waiting for the first hop',
          onTap: routerIp == null
              ? null
              : () => openTarget(
                  context,
                  engine: e,
                  host: routerIp,
                  tool: TargetTool.ping,
                ),
        ),
        AdaptiveTile(
          icon: const AdaptiveIcon(
            Icons.alt_route,
            CupertinoIcons.arrow_branch,
          ),
          title: 'Trace to 1.1.1.1',
          subtitle: 'Cloudflare DNS',
          onTap: () => openTarget(context, engine: e, host: '1.1.1.1'),
        ),
        AdaptiveTile(
          icon: const AdaptiveIcon(
            Icons.timeline,
            CupertinoIcons.chart_bar_alt_fill,
          ),
          title: 'Monitor path to 8.8.8.8',
          subtitle: 'Google DNS',
          onTap: () => openTarget(
            context,
            engine: e,
            host: '8.8.8.8',
            tool: TargetTool.monitor,
          ),
        ),
        AdaptiveTile(
          icon: const AdaptiveIcon(
            Icons.health_and_safety_outlined,
            CupertinoIcons.heart,
          ),
          title: 'Why doesn’t it work?',
          subtitle: 'Every layer checked, the cause named',
          onTap: () => pushPage(
            context,
            title: 'Network doctor',
            builder: (_) => DoctorScreen(engine: e, autoStart: true),
          ),
        ),
      ],
    );

    return AdaptivePage(
      // Beside the iPad sidebar, which carries the app's name: the section.
      title: _beside(context) ? 'Overview' : 'HopLens',
      largeTitle: true,
      onRefresh: _refresh,
      actions: [
        AdaptiveAction(
          label: 'About HopLens',
          icon: Icons.info_outline,
          cupertinoIcon: CupertinoIcons.info_circle,
          onPressed: () => pushPage(
            context,
            title: 'About',
            builder: (_) => AboutScreen(engine: e),
          ),
        ),
        AdaptiveAction(
          label: 'Refresh',
          icon: Icons.refresh,
          cupertinoIcon: CupertinoIcons.arrow_clockwise,
          onPressed: _loading ? null : _refresh,
        ),
      ],
      maxWidth: 1120,
      children: [
        // A dashboard where there is room for two columns (laid out for the
        // room it gets): this network and quick checks on the left, what is
        // measuring and recent targets on the right. One readable column
        // otherwise, under what is measuring.
        LayoutBuilder(
          builder: (context, c) {
            if (c.maxWidth < 808) {
              return Center(
                child: ConstrainedBox(
                  constraints: const BoxConstraints(
                    maxWidth: readableWidth - 32,
                  ),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      const LiveStrip(),
                      search,
                      const SizedBox(height: 16),
                      _SavedTargets(onOpen: _open, favourites: true),
                      network,
                      quick,
                      _SavedTargets(onOpen: _open, favourites: false),
                    ],
                  ),
                ),
              );
            }
            return Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                search,
                const SizedBox(height: 16),
                Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: [
                          _SavedTargets(onOpen: _open, favourites: true),
                          network,
                          quick,
                        ],
                      ),
                    ),
                    const SizedBox(width: 24),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: [
                          const MeasuringBoard(),
                          _SavedTargets(onOpen: _open, favourites: false),
                        ],
                      ),
                    ),
                  ],
                ),
              ],
            );
          },
        ),
      ],
    );
  }
}

/// Favourite targets (under the search field) or recent ones (at the end):
/// tap to open, ☆ to keep, swipe or long-press to remove. Favourites show
/// the user's name for them and open the editor from "Edit".
class _SavedTargets extends StatelessWidget {
  const _SavedTargets({required this.onOpen, required this.favourites});

  final void Function(String target) onOpen;
  final bool favourites;

  static const _shownRecent = 5;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: SavedTargets.instance,
    builder: (context, _) {
      final saved = SavedTargets.instance;
      final targets = favourites
          ? saved.favourites
          : saved.recent.take(_shownRecent).toList();
      if (targets.isEmpty) return const SizedBox.shrink();
      return AdaptiveSection(
        header: favourites ? 'Favourites' : 'Recent',
        headerAction: favourites
            ? SectionAction(
                label: 'Edit',
                semanticLabel: 'Edit favourites',
                onPressed: () => _edit(context),
              )
            : null,
        footer: favourites
            ? null
            : 'Kept on this phone only. Swipe to remove; ☆ keeps a target '
                  'under the search field.',
        children: [for (final t in targets) _tile(context, t)],
      );
    },
  );

  Widget _tile(BuildContext context, String target) {
    final saved = SavedTargets.instance;
    final starred = saved.isFavourite(target);
    final apple = isApple(context);
    final label = starred ? 'Remove from favourites' : 'Add to favourites';
    final star = apple
        ? CupertinoButton(
            padding: EdgeInsets.zero,
            minimumSize: const Size(44, 44),
            onPressed: () => saved.toggleFavourite(target),
            child: Icon(
              starred ? CupertinoIcons.star_fill : CupertinoIcons.star,
              semanticLabel: label,
            ),
          )
        : IconButton(
            tooltip: label,
            icon: Icon(starred ? Icons.star : Icons.star_border),
            onPressed: () => saved.toggleFavourite(target),
          );
    // A mouse or a trackpad: a secondary click, as on a desktop. Out of the
    // semantics tree: a screen reader has the long press.
    final tile = GestureDetector(
      excludeFromSemantics: true,
      onSecondaryTap: () => _more(context, target, starred: starred),
      child: GestureDetector(
        onLongPress: () => _more(context, target, starred: starred),
        child: AdaptiveTile(
          icon: starred
              ? const AdaptiveIcon(
                  Icons.place_outlined,
                  CupertinoIcons.location,
                )
              : const AdaptiveIcon(Icons.history, CupertinoIcons.clock),
          title: saved.labelOf(target),
          subtitle: saved.nameOf(target) == null ? null : target,
          trailing: star,
          onTap: () => onOpen(target),
        ),
      ),
    );
    return Dismissible(
      key: ValueKey('${favourites ? 'fav' : 'recent'}:$target'),
      direction: DismissDirection.endToStart,
      background: Container(
        alignment: Alignment.centerRight,
        padding: const EdgeInsets.symmetric(horizontal: 20),
        color: apple
            ? CupertinoColors.systemRed.resolveFrom(context)
            : Theme.of(context).colorScheme.error,
        child: Text(
          'Remove',
          style: TextStyle(
            color: apple
                ? CupertinoColors.white
                : Theme.of(context).colorScheme.onError,
          ),
        ),
      ),
      onDismissed: (_) => favourites
          ? saved.toggleFavourite(target)
          : saved.removeRecent(target),
      child: tile,
    );
  }

  void _edit(BuildContext context) => pushPage<void>(
    context,
    title: 'Favourites',
    builder: (_) => const FavouritesScreen(),
  );

  void _more(BuildContext context, String target, {required bool starred}) {
    final saved = SavedTargets.instance;
    showActionSheet(
      context,
      title: target,
      actions: [
        if (starred) ...[
          SheetAction(
            label: saved.nameOf(target) == null ? 'Name…' : 'Rename…',
            icon: Icons.edit_outlined,
            cupertinoIcon: CupertinoIcons.pencil,
            onPressed: () => renameFavourite(context, target),
          ),
          SheetAction(
            label: 'Edit favourites',
            icon: Icons.reorder,
            cupertinoIcon: CupertinoIcons.line_horizontal_3,
            onPressed: () => _edit(context),
          ),
        ],
        SheetAction(
          label: starred ? 'Remove from favourites' : 'Add to favourites',
          icon: starred ? Icons.star_border : Icons.star,
          onPressed: () => saved.toggleFavourite(target),
        ),
        if (!favourites) ...[
          SheetAction(
            label: 'Remove from recent',
            icon: Icons.remove_circle_outline,
            onPressed: () => saved.removeRecent(target),
          ),
          SheetAction(
            label: 'Clear all recent targets',
            icon: Icons.delete_outline,
            onPressed: saved.clearRecent,
          ),
        ],
      ],
    );
  }
}

/// A diagnostic tool on the Tools tab.
class Tool {
  // Only shipped tools are listed, never placeholders for unreleased ones
  // (App Review guideline 2.3.1 rejects advertising unavailable features).
  const Tool(
    this.title,
    this.subtitle,
    this.icon,
    this.cupertinoIcon, {
    required this.open,
    this.notOnApple = false,
  });

  final String title;
  final String subtitle;
  final IconData icon;
  final IconData cupertinoIcon;

  /// Builds the tool's screen.
  final Widget Function(NetEngine engine) open;

  /// Left out of the list on iOS, where the platform does not allow it
  /// (Wake-on-LAN's broadcast needs Apple's multicast entitlement).
  final bool notOnApple;

  bool shownIn(BuildContext context) => !(notOnApple && isApple(context));
}

final tools = <Tool>[
  Tool(
    'Network info',
    'Public IP, interfaces, first hop',
    Icons.public,
    CupertinoIcons.globe,
    open: (engine) => NetworkInfoScreen(engine: engine),
  ),
  Tool(
    'Ping',
    'Latency and loss to a host',
    Icons.network_ping,
    CupertinoIcons.waveform_path,
    open: (engine) => PingScreen(engine: engine),
  ),
  Tool(
    'Traceroute',
    'Every hop, on one path or all of them',
    Icons.alt_route,
    CupertinoIcons.arrow_branch,
    open: (engine) => TracerouteScreen(engine: engine),
  ),
  Tool(
    'Path MTU',
    'Largest packet without fragmentation',
    Icons.straighten,
    CupertinoIcons.arrow_left_right,
    open: (engine) => PathMtuScreen(engine: engine),
  ),
  Tool(
    'LAN scan',
    'Devices on this network',
    Icons.lan_outlined,
    CupertinoIcons.wifi,
    open: (engine) => LanScanScreen(engine: engine),
  ),
  Tool(
    'Port scan',
    'Open TCP ports of a host',
    Icons.radar,
    CupertinoIcons.scope,
    open: (engine) => PortScanScreen(engine: engine),
  ),
  Tool(
    'DNS / WHOIS / ASN',
    'Records, owners, prefixes',
    Icons.dns,
    CupertinoIcons.book,
    open: (engine) => LookupScreen(engine: engine),
  ),
  Tool(
    'Path monitor',
    'Continuous per-hop latency and loss',
    Icons.timeline,
    CupertinoIcons.chart_bar_alt_fill,
    open: (engine) => PathMonitorScreen(engine: engine),
  ),
  Tool(
    'Workspace',
    'Up to four hosts pinged side by side',
    Icons.dashboard_outlined,
    CupertinoIcons.square_grid_2x2,
    open: (engine) => WorkspaceScreen(engine: engine),
  ),
  Tool(
    'Bandwidth',
    'Speed test to an iperf3 or xfr server',
    Icons.speed,
    CupertinoIcons.speedometer,
    open: (engine) => BandwidthScreen(engine: engine),
  ),
  Tool(
    'TLS check',
    'Certificate, trust, interception',
    Icons.verified_user,
    CupertinoIcons.lock_shield,
    open: (engine) => TlsCheckScreen(engine: engine),
  ),
  Tool(
    'Network doctor',
    'Why it does not work, layer by layer',
    Icons.health_and_safety_outlined,
    CupertinoIcons.heart,
    open: (engine) => DoctorScreen(engine: engine),
  ),
  Tool(
    'Subnet calculator',
    'Ranges, masks, splitting a network',
    Icons.calculate_outlined,
    CupertinoIcons.number,
    open: (engine) => SubnetScreen(engine: engine),
  ),
  Tool(
    'Wake-on-LAN',
    'Wake a computer on this network',
    Icons.power_settings_new,
    CupertinoIcons.power,
    open: (engine) => WakeOnLanScreen(engine: engine),
    notOnApple: true,
  ),
];

class ToolsScreen extends StatelessWidget {
  const ToolsScreen({super.key, required this.engine});

  final NetEngine engine;

  @override
  Widget build(BuildContext context) {
    return AdaptivePage(
      title: 'Tools',
      largeTitle: true,
      children: [
        AdaptiveSection(
          children: [
            for (final t in tools.where((t) => t.shownIn(context)))
              AdaptiveTile(
                icon: AdaptiveIcon(t.icon, t.cupertinoIcon),
                title: t.title,
                subtitle: t.subtitle,
                selected: detailShown(context, t.title),
                onTap: () => openDetail(
                  context,
                  id: t.title,
                  title: t.title,
                  builder: (_) => t.open(engine),
                ),
              ),
          ],
        ),
        AdaptiveSection(
          children: [
            AdaptiveTile(
              icon: const AdaptiveIcon(
                Icons.info_outline,
                CupertinoIcons.info_circle,
              ),
              title: 'About HopLens',
              subtitle: 'Version, privacy policy, source code',
              selected: detailShown(context, 'about'),
              onTap: () => openDetail(
                context,
                id: 'about',
                title: 'About',
                builder: (_) => AboutScreen(engine: engine),
              ),
            ),
          ],
        ),
      ],
    );
  }
}
