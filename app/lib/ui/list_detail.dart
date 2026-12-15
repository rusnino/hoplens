// A section's list beside the page opened from it in a wide window — iPad
// split views (Apple HIG) and Material's list–detail layout. Below 840 wide,
// one page at a time, as on a phone. docs/ux/screen-sizes.md, item 3.

import 'package:cupertino_ui/cupertino_ui.dart';
import 'package:material_ui/material_ui.dart';

import 'adaptive.dart';
import 'live.dart';

/// The list ([list]) beside the page opened from one of its rows, once the
/// section is at least 840 wide; the pane shows [empty] until a row is
/// chosen. Rows open their pages with [openDetail]: in the pane, a page
/// replaces the one before, which keeps measuring if it was (as after Back);
/// in a narrower window the page is pushed as usual. When the window changes
/// the open page moves between the pane and a pushed page, its state kept.
class ListDetail extends StatefulWidget {
  const ListDetail({super.key, required this.list, required this.empty});

  final Widget list;
  final Widget empty;

  /// The width of the list beside the pane: wider with large text, at
  /// most half the section.
  static double listWidth(double width, {bool large = false}) {
    final w = large ? 420.0 : (width >= 1000 ? 360.0 : 320.0);
    return w > width / 2 ? width / 2 : w;
  }

  @override
  State<ListDetail> createState() => _ListDetailState();
}

/// Opens the page of the list row [id]: beside the list in a wide section
/// (replacing the page there), pushed otherwise, or outside a [ListDetail].
void openDetail(
  BuildContext context, {
  required String id,
  required String title,
  required WidgetBuilder builder,
}) {
  final scope = context.getInheritedWidgetOfExactType<_ListScope>();
  if (scope == null) {
    pushPage<void>(context, title: title, builder: builder);
    return;
  }
  scope.state._open(id: id, title: title, builder: builder);
}

/// True for the row whose page is open beside the list.
bool detailShown(BuildContext context, String id) =>
    context.dependOnInheritedWidgetOfExactType<_ListScope>()?.shown == id;

/// Closes the page of row [id] (any page when null) if it is beside the
/// list: its row was deleted.
void closeDetail(BuildContext context, [String? id]) =>
    context.getInheritedWidgetOfExactType<_ListScope>()?.state._close(id);

class _ListDetailState extends State<ListDetail> {
  final _pane = GlobalKey<NavigatorState>();
  final _heroes = HeroController();
  bool _wide = false;
  bool _visible = true;
  bool _moving = false;

  /// The page opened from the list, its row and its route: in the pane
  /// ([_inPane]) or pushed over the section.
  LivePageController? _page;
  String? _id;
  Route<void>? _route;
  bool _inPane = false;

  @override
  void dispose() {
    _heroes.dispose();
    super.dispose();
  }

  NavigatorState get _outer => Navigator.of(context);

  void _open({
    required String id,
    required String title,
    required WidgetBuilder builder,
  }) {
    final page = LivePageController(title, Builder(builder: builder));
    if (_wide) {
      final pane = _pane.currentState!;
      // The page there leaves as with Back: if it measures, it keeps on.
      pane.popUntil((r) => r.isFirst);
      _show(page, id, _paneRoute(page), inPane: true);
    } else {
      _show(page, id, _pushRoute(page, instant: false), inPane: false);
    }
  }

  void _close(String? id) {
    if (!_inPane || _route == null || (id != null && id != _id)) return;
    _pane.currentState?.popUntil((r) => r.isFirst);
  }

  void _show(
    LivePageController page,
    String id,
    Route<void> route, {
    required bool inPane,
  }) {
    setState(() {
      _page = page;
      _id = id;
      _route = route;
      _inPane = inPane;
    });
    (inPane ? _pane.currentState! : _outer).push(route);
    // Back (or a page chosen after it) closes it: the row is no longer open.
    route.popped.whenComplete(() {
      if (mounted && _route == route) {
        setState(() {
          _page = null;
          _id = null;
          _route = null;
        });
      }
    });
  }

  Route<void> _paneRoute(LivePageController page) => isApple(context)
      ? _InstantCupertinoRoute(
          title: page.title,
          builder: (_) => PaneRoot(child: LivePage.reopen(page)),
          swipeBack: false,
        )
      : _InstantMaterialRoute(
          builder: (_) => PaneRoot(child: LivePage.reopen(page)),
          popDuration: Duration.zero,
        );

  /// Pushed over the section: as [pushPage] does, or at once (the window
  /// changed, the page was already on screen).
  Route<void> _pushRoute(LivePageController page, {required bool instant}) {
    final apple = isApple(context);
    if (!instant) {
      return apple
          ? CupertinoPageRoute<void>(
              title: page.title,
              builder: (_) => LivePage.reopen(page),
            )
          : MaterialPageRoute<void>(builder: (_) => LivePage.reopen(page));
    }
    return apple
        ? _InstantCupertinoRoute(
            title: page.title,
            builder: (_) => LivePage.reopen(page),
            swipeBack: true,
          )
        : _InstantMaterialRoute(
            builder: (_) => LivePage.reopen(page),
            popDuration: const Duration(milliseconds: 300),
          );
  }

  /// The window changed: the open page moves to where it now belongs. Its
  /// route goes without a pop (nothing is left), and the page's subtree
  /// moves to the new route in the same frame.
  void _move() {
    _moving = false;
    if (!mounted) return;
    final page = _page;
    final route = _route;
    final id = _id;
    if (page == null || route == null || id == null) return;
    if (_wide && !_inPane && route.isCurrent) {
      page.release();
      _outer.removeRoute(route);
      _show(page, id, _paneRoute(page), inPane: true);
    } else if (!_wide && _inPane && _visible) {
      final pane = _pane.currentState!;
      // Pages opened from it inside the pane close as with Back.
      pane.popUntil((r) => r == route);
      page.release();
      pane.removeRoute(route);
      _show(page, id, _pushRoute(page, instant: true), inPane: false);
    }
  }

  @override
  Widget build(BuildContext context) {
    // Where the page belongs follows the section's width as the window now
    // has it: a page pushed over the section keeps the section from being
    // laid out, and the page moves all the same.
    final wide = expandedWidth(SectionWidth.of(context));
    _wide = wide;
    // Pushed over another section on Android, the page would cover it: it
    // moves out of the pane once this section is on screen.
    _visible = _onScreen(context) || isApple(context);
    final move = _page != null && (wide ? !_inPane : _inPane && _visible);
    if (move && !_moving) {
      _moving = true;
      WidgetsBinding.instance.addPostFrameCallback((_) => _move());
    }
    // How it is drawn follows the room it is laid out in, so it always fits.
    return LayoutBuilder(builder: (context, c) => _layout(context, c.maxWidth));
  }

  Widget _layout(BuildContext context, double width) {
    final wide = expandedWidth(width);
    final list = _ListScope(
      state: this,
      shown: wide && _inPane ? _id : null,
      child: widget.list,
    );
    final pane = _paneNavigator(context, active: wide);
    if (!wide) {
      // The pane stays, out of sight, so a page in it survives until it
      // moves (above).
      return Stack(
        fit: StackFit.expand,
        children: [
          list,
          Offstage(child: pane),
        ],
      );
    }
    final media = MediaQuery.of(context);
    final listWidth = ListDetail.listWidth(width, large: largeText(context));
    Widget part(double width, Widget child, {required bool left}) => MediaQuery(
      data: media
          .removePadding(removeLeft: !left, removeRight: left)
          .removeViewPadding(removeLeft: !left, removeRight: left)
          .copyWith(size: Size(width, media.size.height)),
      child: Semantics(container: true, explicitChildNodes: true, child: child),
    );
    final apple = isApple(context);
    final divider = apple ? 0.5 : 1.0;
    return Row(
      children: [
        SizedBox(width: listWidth, child: part(listWidth, list, left: true)),
        apple
            ? ColoredBox(
                color: CupertinoColors.separator.resolveFrom(context),
                child: SizedBox(width: divider),
              )
            : VerticalDivider(width: divider),
        Expanded(child: part(width - listWidth - divider, pane, left: false)),
      ],
    );
  }

  /// This section is the one on screen: not a hidden tab (IndexedStack,
  /// the tab scaffold) nor under a pushed page.
  static bool _onScreen(BuildContext context) =>
      Visibility.of(context) && TickerMode.valuesOf(context).enabled;

  Widget _paneNavigator(BuildContext context, {required bool active}) =>
      NavigatorPopHandler<Object?>(
        // Android Back closes the page in the pane while the section is on
        // screen (IndexedStack keeps the others, with their tickers off).
        enabled: active && _onScreen(context),
        onPopWithResult: (_) {
          if (!_wide || !_onScreen(context)) return;
          _pane.currentState?.maybePop();
        },
        child: HeroControllerScope(
          controller: _heroes,
          child: Navigator(
            key: _pane,
            onGenerateRoute: (_) => PageRouteBuilder<void>(
              pageBuilder: (_, _, _) => widget.empty,
              transitionDuration: Duration.zero,
            ),
          ),
        ),
      );
}

/// What the pane shows before a row is chosen.
class EmptyPane extends StatelessWidget {
  const EmptyPane({super.key, required this.icon, required this.text});

  final AdaptiveIcon icon;
  final String text;

  @override
  Widget build(BuildContext context) {
    final apple = isApple(context);
    final scheme = Theme.of(context).colorScheme;
    final secondary = apple
        ? CupertinoColors.secondaryLabel.resolveFrom(context)
        : scheme.onSurfaceVariant;
    return ColoredBox(
      color: apple
          ? CupertinoColors.systemGroupedBackground.resolveFrom(context)
          : scheme.surface,
      child: SafeArea(
        child: Center(
          child: SingleChildScrollView(
            padding: const EdgeInsets.all(24),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                Icon(
                  apple ? icon.cupertino : icon.material,
                  size: 48,
                  color: secondary,
                ),
                const SizedBox(height: 12),
                Text(
                  text,
                  textAlign: TextAlign.center,
                  style:
                      (apple
                              ? CupertinoTheme.of(context).textTheme.textStyle
                              : Theme.of(context).textTheme.bodyLarge)
                          ?.copyWith(color: secondary),
                ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// The width a section of the app has in the window as it is now, known
/// before layout (the window less the sidebar or the rail): [ListDetail]
/// moves its page by it. Without one, the window's width.
class SectionWidth extends InheritedWidget {
  const SectionWidth({super.key, required this.width, required super.child});

  final double width;

  static double of(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<SectionWidth>()?.width ??
      MediaQuery.sizeOf(context).width;

  @override
  bool updateShouldNotify(SectionWidth old) => old.width != width;
}

class _ListScope extends InheritedWidget {
  const _ListScope({
    required this.state,
    required this.shown,
    required super.child,
  });

  final _ListDetailState state;

  /// The row whose page is beside the list.
  final String? shown;

  @override
  bool updateShouldNotify(_ListScope old) => old.shown != shown;
}

/// Marks the first page beside a list: its bar has no Back (the pane is
/// not a stack to go back in, as in a split view's detail column); Android
/// Back still closes it.
class PaneRoot extends InheritedWidget {
  const PaneRoot({super.key, required super.child});

  /// True on the first page beside a list. Pages opened from it are routes
  /// of their own, outside this widget.
  static bool of(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<PaneRoot>() != null;

  @override
  bool updateShouldNotify(PaneRoot old) => false;
}

class _InstantCupertinoRoute extends CupertinoPageRoute<void> {
  _InstantCupertinoRoute({
    required super.builder,
    super.title,
    required this.swipeBack,
  });

  final bool swipeBack;

  @override
  Duration get transitionDuration => Duration.zero;

  @override
  Duration get reverseTransitionDuration =>
      swipeBack ? const Duration(milliseconds: 500) : Duration.zero;

  @override
  bool get popGestureEnabled => swipeBack && super.popGestureEnabled;
}

class _InstantMaterialRoute extends MaterialPageRoute<void> {
  _InstantMaterialRoute({required super.builder, required this.popDuration});

  final Duration popDuration;

  @override
  Duration get transitionDuration => Duration.zero;

  @override
  Duration get reverseTransitionDuration => popDuration;
}
