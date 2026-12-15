import 'package:cupertino_ui/cupertino_ui.dart';
import 'package:material_ui/material_ui.dart';

import '../about/about_screen.dart';
import '../bandwidth/bandwidth_screen.dart';
import '../lookup/lookup_screen.dart';
import '../monitor/path_monitor_screen.dart';
import '../mtu/path_mtu_screen.dart';
import '../scan/lan_scan_screen.dart';
import '../scan/port_scan_screen.dart';
import '../net/net_engine.dart';
import '../net/target_kind.dart';
import '../netinfo/network_info_screen.dart';
import '../ping/ping_screen.dart';
import '../target/target_screen.dart';
import '../trace/traceroute_screen.dart';
import '../history/history_screen.dart';
import '../ui/numbers.dart';
import '../ui/adaptive.dart';
import '../ui/live.dart';
import 'favourites_screen.dart';
import 'saved_targets.dart';

/// Top level: Overview, History and Tools. Phones: a tab bar on iOS and an
/// M3 navigation bar on Android. Larger windows (docs/ux/screen-sizes.md): a
/// navigation rail on Android from 600 wide, a sidebar on iPad from 840.
class HomeShell extends StatefulWidget {
  const HomeShell({super.key, required this.engine, this.initialTab = 0});

  final NetEngine engine;
  final int initialTab;

  @override
  State<HomeShell> createState() => _HomeShellState();
}

class _HomeShellState extends State<HomeShell> {
  late int _tab = widget.initialTab;
  late final _iosTabs = CupertinoTabController(initialIndex: widget.initialTab)
    ..addListener(_iosTabChanged);

  /// iOS: the Overview tab's own navigation stack.
  final _overview = GlobalKey<NavigatorState>();

  /// Each tab keeps its pages and their state when the window changes from
  /// tabs to a sidebar or a rail and back (rotation, resizing, unfolding).
  final _tabKeys = List.generate(3, (_) => GlobalKey());
  final _pagesKey = GlobalKey();

  void _iosTabChanged() => setState(() {});

  @override
  void dispose() {
    _iosTabs.dispose();
    super.dispose();
  }

  Widget _page(int i) => switch (i) {
    0 => OverviewScreen(engine: widget.engine),
    1 => HistoryScreen(engine: widget.engine),
    _ => ToolsScreen(engine: widget.engine),
  };

  static const _labels = ['Overview', 'History', 'Tools'];

  @override
  Widget build(BuildContext context) => Stack(
    fit: StackFit.expand,
    children: [
      LayoutBuilder(builder: (context, c) => _tabs(context, c.maxWidth)),
      // Measurements left with Back keep running here, off screen.
      Positioned.fill(child: LiveHost(showOverview: _showOverview)),
    ],
  );

  /// Overview, where measurements left with Back are listed, and the
  /// navigator to reopen one in.
  NavigatorState? _showOverview() {
    if (isApple(context)) {
      _iosTabs.index = 0;
      return _overview.currentState;
    }
    if (_tab != 0) setState(() => _tab = 0);
    return Navigator.of(context);
  }

  /// iOS: tab [i] with its own navigation stack, as iOS apps do. The root
  /// titles label the Back button of pages pushed above them.
  Widget _iosTab(int i, {required bool sidebar}) => KeyedSubtree(
    key: _tabKeys[i],
    child: CupertinoTabView(
      navigatorKey: i == 0 ? _overview : null,
      defaultTitle: i == 0 && !sidebar ? 'HopLens' : _labels[i],
      builder: (_) => _page(i),
    ),
  );

  Widget _tabs(BuildContext context, double width) {
    if (isApple(context)) {
      if (expandedWidth(width)) {
        final i = _iosTabs.index;
        return _Sidebar.layout(
          context,
          width: width,
          selected: i,
          onSelected: (n) => _iosTabs.index = n,
          child: IndexedStack(
            index: i,
            children: [for (var t = 0; t < 3; t++) _iosTab(t, sidebar: true)],
          ),
        );
      }
      return CupertinoTabScaffold(
        controller: _iosTabs,
        tabBar: CupertinoTabBar(
          items: [
            for (var i = 0; i < 3; i++)
              BottomNavigationBarItem(
                icon: _icon(i, selected: false),
                label: _labels[i],
              ),
          ],
        ),
        tabBuilder: (_, i) => _iosTab(i, sidebar: false),
      );
    }
    final pages = IndexedStack(
      key: _pagesKey,
      index: _tab,
      children: [_page(0), _page(1), _page(2)],
    );
    void select(int i) => setState(() => _tab = i);
    if (mediumWidth(width)) {
      return Scaffold(
        body: Row(
          children: [
            SafeArea(
              right: false,
              child: NavigationRail(
                selectedIndex: _tab,
                onDestinationSelected: select,
                labelType: NavigationRailLabelType.all,
                destinations: [
                  for (var i = 0; i < 3; i++)
                    NavigationRailDestination(
                      icon: _icon(i, selected: false),
                      selectedIcon: _icon(i, selected: true),
                      label: Text(_labels[i]),
                    ),
                ],
              ),
            ),
            // The rail keeps the left inset (a camera cutout on its side).
            Expanded(child: _BesidePanel(sidebar: false, child: pages)),
          ],
        ),
      );
    }
    return Scaffold(
      body: pages,
      bottomNavigationBar: NavigationBar(
        selectedIndex: _tab,
        onDestinationSelected: select,
        destinations: [
          for (var i = 0; i < 3; i++)
            NavigationDestination(
              icon: _icon(i, selected: false),
              selectedIcon: _icon(i, selected: true),
              label: _labels[i],
            ),
        ],
      ),
    );
  }

  Widget _icon(int i, {required bool selected}) {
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
}

/// The open section beside a sidebar or a rail: its window is the part it
/// gets (size, and no left inset, which the panel keeps), so its pages lay
/// out for that width.
class _BesidePanel extends StatelessWidget {
  const _BesidePanel({required this.sidebar, required this.child});

  final bool sidebar;
  final Widget child;

  /// True on a page shown beside the iPad sidebar.
  static bool sidebarOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<_SidebarShown>() != null;

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, c) {
      final media = MediaQuery.of(context);
      final page = MediaQuery(
        data: media
            .removePadding(removeLeft: true)
            .removeViewPadding(removeLeft: true)
            .copyWith(size: Size(c.maxWidth, media.size.height)),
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
    },
  );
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

  static Widget layout(
    BuildContext context, {
    required double width,
    required int selected,
    required ValueChanged<int> onSelected,
    required Widget child,
  }) {
    final shell = context.findAncestorStateOfType<_HomeShellState>();
    return Row(
      children: [
        SizedBox(
          width: width >= 1200 ? 320 : 280,
          child: _Sidebar(
            selected: selected,
            onSelected: onSelected,
            icon: (i) => shell!._icon(i, selected: i == selected),
          ),
        ),
        Expanded(child: _BesidePanel(sidebar: true, child: child)),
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
        child: CupertinoButton(
          padding: EdgeInsets.zero,
          minimumSize: const Size(44, 44),
          pressedOpacity: on ? 1 : 0.6,
          onPressed: () => onSelected(i),
          child: DecoratedBox(
            decoration: BoxDecoration(
              color: on ? tint : null,
              borderRadius: BorderRadius.circular(10),
            ),
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 11),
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
                            color ?? CupertinoColors.label.resolveFrom(context),
                      ),
                    ),
                  ),
                ],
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
      children: [
        // Measurements left with Back, while there are any.
        const LiveStrip(),
        AdaptiveTextField(
          controller: _target,
          label: 'Host, IP address or AS number',
          helper: _helper(),
          prefix: const AdaptiveIcon(Icons.search, CupertinoIcons.search),
          onSubmitted: _open,
        ),
        const SizedBox(height: 16),
        _SavedTargets(onOpen: _open, favourites: true),
        AdaptiveSection(
          header: 'This network',
          children: [
            _publicTile('IPv4', v4, _v4Error),
            _publicTile('IPv6', _v6, _v6Error),
            AdaptiveTile(
              icon: const AdaptiveIcon(
                Icons.router_outlined,
                CupertinoIcons.wifi,
              ),
              title: 'Router',
              subtitle: routerIp != null
                  ? [
                      routerIp,
                      if (router?.info?.hostname != null)
                        router!.info!.hostname!,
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
        ),
        AdaptiveSection(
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
          ],
        ),
        _SavedTargets(onOpen: _open, favourites: false),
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
    final tile = GestureDetector(
      onLongPress: () => _more(context, target, starred: starred),
      child: AdaptiveTile(
        icon: starred
            ? const AdaptiveIcon(Icons.place_outlined, CupertinoIcons.location)
            : const AdaptiveIcon(Icons.history, CupertinoIcons.clock),
        title: saved.labelOf(target),
        subtitle: saved.nameOf(target) == null ? null : target,
        trailing: star,
        onTap: () => onOpen(target),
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
  });

  final String title;
  final String subtitle;
  final IconData icon;
  final IconData cupertinoIcon;

  /// Builds the tool's screen.
  final Widget Function(NetEngine engine) open;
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
    'Bandwidth',
    'Speed test to an iperf3 or xfr server',
    Icons.speed,
    CupertinoIcons.speedometer,
    open: (engine) => BandwidthScreen(engine: engine),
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
            for (final t in tools)
              AdaptiveTile(
                icon: AdaptiveIcon(t.icon, t.cupertinoIcon),
                title: t.title,
                subtitle: t.subtitle,
                onTap: () => pushPage(
                  context,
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
              onTap: () => pushPage(
                context,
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
