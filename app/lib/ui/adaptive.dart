// Thin platform layer: Apple HIG on iOS, Material Design 3 on Android.
//
// Screens build their content once and use these widgets for everything the
// platform guidelines regulate: navigation bars, primary actions, segmented
// controls, text fields, lists, sheets and notices. Charts and other data
// visuals stay shared. The platform comes from `Theme.of(context).platform`
// (not `dart:io`), so widget tests and screenshots can render both.
// See docs/ux/ux-review.md §6.

import 'dart:math' as math;

import 'package:cupertino_ui/cupertino_ui.dart';
import 'package:flutter/foundation.dart' show defaultTargetPlatform;
import 'package:flutter/scheduler.dart' show SchedulerBinding;
import 'package:flutter/semantics.dart' show SemanticsService;
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'list_detail.dart' show PaneRoot;
import 'live.dart';
import 'pointer.dart';

/// True when the UI should follow Apple's Human Interface Guidelines.
bool isApple(BuildContext context) => switch (Theme.of(context).platform) {
  TargetPlatform.iOS || TargetPlatform.macOS => true,
  _ => false,
};

/// An icon in both styles: Material Symbols and SF Symbols (CupertinoIcons).
class AdaptiveIcon extends StatelessWidget {
  const AdaptiveIcon(
    this.material,
    this.cupertino, {
    super.key,
    this.size,
    this.color,
  });

  final IconData material;
  final IconData cupertino;
  final double? size;
  final Color? color;

  @override
  Widget build(BuildContext context) =>
      Icon(isApple(context) ? cupertino : material, size: size, color: color);
}

/// A toolbar action: icon button with tooltip on Android, SF Symbol on iOS.
class AdaptiveAction {
  const AdaptiveAction({
    required this.label,
    required this.icon,
    required this.cupertinoIcon,
    required this.onPressed,
  });

  final String label;
  final IconData icon;
  final IconData cupertinoIcon;
  final VoidCallback? onPressed;

  Widget build(BuildContext context) {
    if (isApple(context)) {
      // One node: the label on the button itself, so VoiceOver reads it.
      return MergeSemantics(
        key: ValueKey('action:$label'),
        child: Semantics(
          label: label,
          button: true,
          child: PointerHighlight(
            enabled: onPressed != null,
            child: CupertinoButton(
              padding: const EdgeInsets.symmetric(horizontal: 8),
              minimumSize: const Size(44, 44),
              onPressed: onPressed,
              child: Icon(cupertinoIcon, size: 24),
            ),
          ),
        ),
      );
    }
    return IconButton(
      key: ValueKey('action:$label'),
      tooltip: label,
      icon: Icon(icon),
      onPressed: onPressed,
    );
  }
}

/// A bar's actions. On a narrow screen or with large text, past two the
/// last one stays (Share, Copy) and the others go into a More menu at the
/// end, as Material's overflow menu and iOS's "…" button do.
List<Widget> barActions(BuildContext context, List<AdaptiveAction> actions) {
  final narrow = MediaQuery.sizeOf(context).width < 360 || largeText(context);
  if (!narrow || actions.length <= 2) {
    return [for (final a in actions) a.build(context)];
  }
  final rest = [
    for (final a in actions.take(actions.length - 1))
      if (a.onPressed != null) a,
  ];
  final more = AdaptiveAction(
    label: 'More',
    icon: Icons.more_vert,
    cupertinoIcon: CupertinoIcons.ellipsis_circle,
    onPressed: rest.isEmpty
        ? null
        : () => showActionSheet(
            context,
            title: 'More',
            actions: [
              for (final a in rest)
                SheetAction(
                  label: a.label,
                  icon: a.icon,
                  cupertinoIcon: a.cupertinoIcon,
                  onPressed: a.onPressed!,
                ),
            ],
          ),
  );
  return [actions.last.build(context), more.build(context)];
}

/// Compact height: a phone on its side (under 480 high), where bars and
/// content compete for little room.
bool compactHeight(BuildContext context) =>
    MediaQuery.sizeOf(context).height < 480;

/// The widest a column of rows, fields and notices gets in a large window,
/// so rows do not stretch across a tablet (docs/ux/screen-sizes.md).
const double readableWidth = 720;

/// Side padding that keeps content at most [readableWidth] wide in a box
/// [width] wide, and never less than [min].
double readablePadding(
  double width,
  double min, {
  double max = readableWidth,
}) => (width - max) / 2 > min ? (width - max) / 2 : min;

/// [padding] with its sides widened so the content between them is at most
/// [readableWidth] wide in a box [width] wide.
EdgeInsets readableInsets(
  EdgeInsets padding,
  double width, {
  double max = readableWidth,
}) => padding.copyWith(
  left: readablePadding(width, padding.left, max: max),
  right: readablePadding(width, padding.right, max: max),
);

/// Window size classes of Material 3, used on both platforms: medium from
/// 600 wide (a navigation rail), expanded from 840 (the iPad sidebar).
bool mediumWidth(double width) => width >= 600;
bool expandedWidth(double width) => width >= 840;

/// The screen's main action (Start / Stop / Retry), kept in thumb reach:
/// a full-width prominent button in a bottom toolbar on iOS, an extended FAB
/// on Android.
class PrimaryAction {
  const PrimaryAction({
    required this.label,
    required this.icon,
    required this.cupertinoIcon,
    required this.onPressed,
    this.stop = false,
  });

  final String label;
  final IconData icon;
  final IconData cupertinoIcon;
  final VoidCallback? onPressed;

  /// A Stop action: shown tonal (Android) or tinted, not filled (iOS).
  final bool stop;
}

/// Marks a subtree whose [AdaptivePage]s are embedded in another page (the
/// target screen): they render without their own navigation bar.
class EmbeddedPage extends InheritedWidget {
  const EmbeddedPage({super.key, required super.child});

  static bool of(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<EmbeddedPage>() != null;

  @override
  bool updateShouldNotify(EmbeddedPage old) => false;
}

/// A page with a navigation bar, a scrolling list of [children] and an
/// optional [primary] action.
class AdaptivePage extends StatelessWidget {
  const AdaptivePage({
    super.key,
    required this.title,
    this.subtitle,
    this.actions = const [],
    required this.children,
    this.primary,
    this.padding = const EdgeInsets.fromLTRB(16, 12, 16, 16),
    this.largeTitle = false,
    this.onRefresh,
    this.side,
    this.maxWidth = readableWidth,
  });

  /// The widest the content gets in a large window: [readableWidth] for
  /// lists and forms, more for a dashboard of columns.
  final double maxWidth;

  /// Shown beside the list on a page at least 840 wide ([besideShown]): the
  /// details of what was chosen in it (a hop). Not shown on narrower pages.
  final Widget? side;

  final String title;
  final String? subtitle;
  final List<AdaptiveAction> actions;
  final List<Widget> children;
  final PrimaryAction? primary;
  final EdgeInsets padding;

  /// iOS: a large title that shrinks into the bar on scroll
  /// (`CupertinoSliverNavigationBar`), as on the root page of each tab.
  /// Android keeps its top app bar. No [subtitle] with a large title.
  final bool largeTitle;

  /// Pull to refresh: `CupertinoSliverRefreshControl` on iOS,
  /// `RefreshIndicator` on Android. The page keeps any Refresh action too.
  final Future<void> Function()? onRefresh;

  @override
  Widget build(BuildContext context) {
    final apple = isApple(context);
    final embedded = EmbeddedPage.of(context);
    final fabSpace = !apple && primary != null ? 88.0 : 0.0;
    final listPadding = padding.copyWith(bottom: padding.bottom + fabSpace);
    final items = [
      if (embedded && actions.isNotEmpty)
        Align(
          alignment: Alignment.centerRight,
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [for (final a in actions) a.build(context)],
          ),
        ),
      ...children,
    ];
    final refresh = onRefresh;
    // Short pages still pull down to refresh.
    final physics = refresh == null
        ? null
        : const AlwaysScrollableScrollPhysics();
    // A readable column in a large window, centred; and [side] beside it.
    // Laid out for the room the page gets (not its window's width): a page
    // under another one is not laid out while the window changes, and must
    // not build for a width its last layout did not have.
    final side = besideShown(context) ? this.side : null;
    final sideWidth = besideWidth(context);
    Widget readable(Widget Function(EdgeInsets padding) list) => LayoutBuilder(
      builder: (context, c) {
        final side = this.side;
        if (side == null || !expandedWidth(c.maxWidth)) {
          return list(readableInsets(listPadding, c.maxWidth, max: maxWidth));
        }
        final width = c.maxWidth >= 1100 ? 380.0 : 340.0;
        final divider = apple ? 0.5 : 1.0;
        final rest = c.maxWidth - width - divider;
        return Row(
          children: [
            Expanded(
              child: list(readableInsets(listPadding, rest, max: maxWidth)),
            ),
            apple
                ? ColoredBox(
                    color: CupertinoColors.separator.resolveFrom(context),
                    child: SizedBox(width: divider),
                  )
                : VerticalDivider(width: divider),
            SizedBox(
              width: width,
              child: Semantics(
                container: true,
                explicitChildNodes: true,
                child: side,
              ),
            ),
          ],
        );
      },
    );

    final trailing = actions.isEmpty
        ? null
        : Row(
            mainAxisSize: MainAxisSize.min,
            children: barActions(context, actions),
          );

    if (apple) {
      // On a phone on its side iOS shows no large titles: the bar is small.
      final largeTitle = this.largeTitle && !compactHeight(context);
      final slivers = !embedded && (this.largeTitle || refresh != null);
      Widget list = readable(
        (listPadding) => slivers
            ? CustomScrollView(
                physics: physics,
                slivers: [
                  if (largeTitle)
                    CupertinoSliverNavigationBar(
                      largeTitle: Text(title),
                      // Under the iPad's top tab bar, nothing in the middle
                      // when the large title folds away.
                      middle: TopTabBarShown.under(context)
                          ? const SizedBox.shrink()
                          : null,
                      trailing: trailing,
                    ),
                  if (refresh != null)
                    CupertinoSliverRefreshControl(onRefresh: refresh),
                  // Keyed: the large title comes and goes with rotation, and
                  // the content keeps its state.
                  SliverPadding(
                    key: const ValueKey('content'),
                    padding: listPadding,
                    sliver: SliverList.list(children: items),
                  ),
                ],
              )
            : ListView(physics: physics, padding: listPadding, children: items),
      );
      list = Material(type: MaterialType.transparency, child: list);
      final body = Column(
        children: [
          Expanded(child: list),
          if (primary != null)
            _PrimaryKeys(
              action: primary!,
              child: _BottomToolbar(action: primary!),
            ),
        ],
      );
      if (embedded) return body;
      return CupertinoPageScaffold(
        backgroundColor: CupertinoColors.systemGroupedBackground,
        navigationBar: largeTitle
            ? null
            : CupertinoNavigationBar(
                automaticallyImplyLeading: !PaneRoot.of(context),
                middle: TopTabBarShown.under(context)
                    ? null
                    : _Title(title: title, subtitle: subtitle),
                trailing: trailing,
              ),
        // The large title's bar pads for the status bar itself.
        child: SafeArea(top: !largeTitle, bottom: false, child: body),
      );
    }

    Widget list = readable(
      (listPadding) =>
          ListView(physics: physics, padding: listPadding, children: items),
    );
    if (refresh != null) {
      list = RefreshIndicator(onRefresh: refresh, child: list);
    }
    final fab = primary == null
        ? null
        : _PrimaryKeys(
            action: primary!,
            child: _Fab(action: primary!),
          );
    // The main action stays with the list it acts on, not over [side].
    final fabAt = side == null ? null : _BesideEndFloat(sideWidth + 1);
    if (embedded) {
      return Scaffold(
        backgroundColor: Colors.transparent,
        body: list,
        floatingActionButton: fab,
        floatingActionButtonLocation: fabAt,
      );
    }
    return Scaffold(
      appBar: AppBar(
        automaticallyImplyLeading: !PaneRoot.of(context),
        title: _Title(title: title, subtitle: subtitle),
        actions: barActions(context, actions),
      ),
      body: list,
      floatingActionButton: fab,
      floatingActionButtonLocation: fabAt,
    );
  }
}

/// Around the tabs while the iPad tab bar sits at the top, in the middle of
/// the navigation bar's row: a tab's first page then leaves that row's
/// middle empty (its title is in the large title) — iPadOS 18 hides it too.
class TopTabBarShown extends InheritedWidget {
  const TopTabBarShown({super.key, required super.child});

  /// On a tab's first page under the top tab bar.
  static bool under(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<TopTabBarShown>() != null &&
      (ModalRoute.of(context)?.isFirst ?? false);

  @override
  bool updateShouldNotify(TopTabBarShown old) => false;
}

/// A page wide enough for [AdaptivePage.side] beside its list: at least 840
/// (the page's window, which a sidebar, a rail or a list beside it leaves).
bool besideShown(BuildContext context) =>
    expandedWidth(MediaQuery.sizeOf(context).width);

/// The width of [AdaptivePage.side].
double besideWidth(BuildContext context) =>
    MediaQuery.sizeOf(context).width >= 1100 ? 380 : 340;

/// The FAB at the end of the list, left of the panel beside it.
class _BesideEndFloat extends StandardFabLocation
    with FabEndOffsetX, FabFloatOffsetY {
  const _BesideEndFloat(this.side);

  final double side;

  @override
  double getOffsetX(ScaffoldPrelayoutGeometry geometry, double adjustment) =>
      super.getOffsetX(geometry, adjustment) - side;
}

class _Title extends StatelessWidget {
  const _Title({required this.title, this.subtitle});

  final String title;
  final String? subtitle;

  @override
  Widget build(BuildContext context) {
    final apple = isApple(context);
    if (subtitle == null) return Text(title);
    final theme = Theme.of(context);
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: apple
          ? CrossAxisAlignment.center
          : CrossAxisAlignment.start,
      children: [
        Text(title),
        Text(
          subtitle!,
          style: apple
              ? TextStyle(
                  fontSize: 12,
                  fontWeight: FontWeight.w400,
                  color: CupertinoColors.secondaryLabel.resolveFrom(context),
                )
              : theme.textTheme.bodySmall?.copyWith(
                  color: theme.colorScheme.onSurfaceVariant,
                ),
          overflow: TextOverflow.ellipsis,
        ),
      ],
    );
  }
}

class _BottomToolbar extends StatelessWidget {
  const _BottomToolbar({required this.action});

  final PrimaryAction action;

  @override
  Widget build(BuildContext context) {
    final bar = CupertinoTheme.of(context).barBackgroundColor;
    // A phone on its side: a smaller button, so content keeps its room.
    final compact = compactHeight(context);
    final size = compact
        ? CupertinoButtonSize.medium
        : CupertinoButtonSize.large;
    final label = Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Icon(action.cupertinoIcon, size: 20),
        const SizedBox(width: 8),
        // Large Dynamic Type: wrap rather than overflow the button.
        Flexible(child: Text(action.label, textAlign: TextAlign.center)),
      ],
    );
    return DecoratedBox(
      decoration: BoxDecoration(
        color: bar,
        border: Border(
          top: BorderSide(
            color: CupertinoColors.separator.resolveFrom(context),
            width: 0,
          ),
        ),
      ),
      child: SafeArea(
        top: false,
        minimum: EdgeInsets.only(bottom: compact ? 4 : 8),
        child: Padding(
          padding: EdgeInsets.fromLTRB(16, compact ? 4 : 8, 16, 0),
          // As wide as the page's readable column in a large window.
          child: Center(
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: readableWidth - 32),
              child: PointerHighlight(
                lift: true,
                enabled: action.onPressed != null,
                child: SizedBox(
                  width: double.infinity,
                  child: action.stop
                      ? CupertinoButton.tinted(
                          sizeStyle: size,
                          onPressed: _haptic(action.onPressed),
                          child: label,
                        )
                      : CupertinoButton.filled(
                          sizeStyle: size,
                          onPressed: _haptic(action.onPressed),
                          child: label,
                        ),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// A hardware keyboard (an iPad's, a tablet's, a Mac's): ⌘R on iOS, Ctrl+R
/// on Android runs the main action of the page in front (Start, Run again);
/// Esc stops it. The page in front: on screen, in the current route (not
/// under a sheet or a dialog), not in a hidden tab or tool.
///
/// On iPadOS the two are also UIKit key commands (AppDelegate.swift), so the
/// menu bar (iPadOS 26) or the overlay shown while ⌘ is held (before it)
/// lists them under Measurement: after each frame the page in front's
/// action goes to the native side, which names the command after it
/// ("Check again") and enables only the one that applies; a command it
/// runs comes back here. A disabled command leaves the key to Flutter.
/// Tests: forget what went to the native key commands, and that there was
/// no native side.
@visibleForTesting
void debugResetKeyCommands() => _PrimaryKeysState._resetNative();

class _PrimaryKeys extends StatefulWidget {
  const _PrimaryKeys({required this.action, required this.child});

  final PrimaryAction action;
  final Widget child;

  @override
  State<_PrimaryKeys> createState() => _PrimaryKeysState();
}

class _PrimaryKeysState extends State<_PrimaryKeys> {
  static final _pages = <_PrimaryKeysState>[];

  @override
  void initState() {
    super.initState();
    if (_pages.isEmpty) HardwareKeyboard.instance.addHandler(_key);
    _pages.add(this);
    if (!_listening && defaultTargetPlatform == TargetPlatform.iOS) {
      _listening = true;
      _native.setMethodCallHandler(_fromNative);
      SchedulerBinding.instance.addPersistentFrameCallback((_) => _report());
    }
  }

  /// The native key commands (iPadOS): see the class comment.
  static const _native = MethodChannel('hoplens/keys');
  static bool _listening = false;

  /// No native side (Android, tests without one): nothing more is sent.
  static bool _nativeGone = false;

  /// The run and stop titles last sent; (null, null) when nothing applies.
  static (String?, String?) _sent = (null, null);

  static void _resetNative() {
    _nativeGone = false;
    _sent = (null, null);
  }

  /// After a frame: the page in front's action to the native side, when it
  /// changed.
  static void _report() {
    if (_nativeGone) return;
    (String?, String?) front = (null, null);
    for (final page in _pages.reversed) {
      if (!page._inFront) continue;
      final a = page.widget.action;
      if (a.onPressed != null) {
        front = a.stop ? (null, a.label) : (a.label, null);
      }
      break;
    }
    if (front == _sent) return;
    _sent = front;
    _native
        .invokeMethod<void>('front', {'run': front.$1, 'stop': front.$2})
        .catchError((Object e) {
          if (e is MissingPluginException) _nativeGone = true;
        });
  }

  static Future<void> _fromNative(MethodCall call) async {
    switch (call.method) {
      case 'run':
        _press(stop: false);
      case 'stop':
        _press(stop: true);
    }
  }

  /// Runs the page in front's action when it is the kind asked for (Stop
  /// for [stop]); whether it ran.
  static bool _press({required bool stop}) {
    for (final page in _pages.reversed) {
      if (!page._inFront) continue;
      final action = page.widget.action;
      final run = action.onPressed;
      if (run == null || action.stop != stop) return false;
      run();
      return true;
    }
    return false;
  }

  @override
  void dispose() {
    _pages.remove(this);
    if (_pages.isEmpty) HardwareKeyboard.instance.removeHandler(_key);
    super.dispose();
  }

  bool get _inFront =>
      mounted &&
      TickerMode.valuesOf(context).enabled &&
      Visibility.of(context) &&
      (ModalRoute.of(context)?.isCurrent ?? true);

  static bool _key(KeyEvent event) {
    if (event is! KeyDownEvent) return false;
    final keys = HardwareKeyboard.instance;
    final esc = event.logicalKey == LogicalKeyboardKey.escape;
    final r =
        event.logicalKey == LogicalKeyboardKey.keyR &&
        !keys.isShiftPressed &&
        !keys.isAltPressed;
    if (!esc && !r) return false;
    for (final page in _pages.reversed) {
      if (!page._inFront) continue;
      final action = page.widget.action;
      final run = action.onPressed;
      if (run == null) return false;
      final apple = isApple(page.context);
      final command = apple
          ? keys.isMetaPressed && !keys.isControlPressed
          : keys.isControlPressed && !keys.isMetaPressed;
      if (esc && action.stop || r && command && !action.stop) {
        run();
        return true;
      }
      return false;
    }
    return false;
  }

  @override
  Widget build(BuildContext context) => widget.child;
}

VoidCallback? _haptic(VoidCallback? f) => f == null
    ? null
    : () {
        HapticFeedback.lightImpact();
        f();
      };

class _Fab extends StatelessWidget {
  const _Fab({required this.action});

  final PrimaryAction action;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    return FloatingActionButton.extended(
      // Several pages of the target screen each have one; no hero flight.
      heroTag: null,
      onPressed: action.onPressed,
      icon: Icon(action.icon),
      label: Text(action.label),
      backgroundColor: action.stop ? scheme.secondaryContainer : null,
      foregroundColor: action.stop ? scheme.onSecondaryContainer : null,
    );
  }
}

/// Pushes a page with the platform transition: Cupertino (edge swipe-back,
/// back label with the previous title) on iOS, Material (predictive back) on
/// Android. Onto [navigator] if given (an iOS tab's), else the nearest.
Future<T?> pushPage<T>(
  BuildContext context, {
  required String title,
  required WidgetBuilder builder,
  NavigatorState? navigator,
}) {
  // A measurement on the page keeps running when it is left (live.dart).
  Widget page(BuildContext _) => LivePage(title: title, builder: builder);
  final route = isApple(context)
      ? CupertinoPageRoute<T>(title: title, builder: page)
      : MaterialPageRoute<T>(builder: page);
  return (navigator ?? Navigator.of(context)).push(route);
}

/// Text is scaled to 150% or more (Dynamic Type / Font size): rows that put
/// figures beside a name stack them instead.
bool largeText(BuildContext context) =>
    MediaQuery.textScalerOf(context).scale(10) >= 15;

/// Segmented control: `CupertinoSlidingSegmentedControl` on iOS, M3
/// `SegmentedButton` on Android.
class AdaptiveSegmented<T extends Object> extends StatelessWidget {
  const AdaptiveSegmented({
    super.key,
    required this.segments,
    required this.selected,
    required this.onChanged,
    this.title = 'Choose',
  });

  /// Value → short label, in display order.
  final Map<T, String> segments;
  final T selected;

  /// Null disables the control.
  final ValueChanged<T>? onChanged;

  /// What is chosen ("Tool", "Protocol"): the list's title when the labels
  /// do not fit in a row and the control becomes a menu.
  final String title;

  /// Whether the labels fit, measured as each control lays them out:
  /// Cupertino's 13-pt semibold with 10 pt either side and a separator;
  /// Material's label-large with padding that shrinks as text grows (from
  /// 12 + 16 to 4 + 4 at 200 %) and a border.
  bool _fits(BuildContext context, double width) {
    if (isApple(context)) {
      return labelsFit(
        context,
        segments.values,
        width - 4,
        style: CupertinoTheme.of(context).textTheme.textStyle
            .copyWith(fontSize: 13, fontWeight: FontWeight.w600),
        padding: 21,
      );
    }
    final grown = (MediaQuery.textScalerOf(context).scale(14) / 14 - 1).clamp(
      0.0,
      1.0,
    );
    return labelsFit(
      context,
      segments.values,
      width,
      style: Theme.of(context).textTheme.labelLarge,
      // 12 + 16 + borders in theory; labels a few pixels short of that
      // still show whole (Download, Upload, Both at 390 dp).
      padding: 22 - 13 * grown,
    );
  }

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, c) => c.hasBoundedWidth && !_fits(context, c.maxWidth)
        ? _ChoiceMenu<T>(
            title: title,
            choices: segments,
            selected: selected,
            onChanged: onChanged,
          )
        : _segmented(context),
  );

  Widget _segmented(BuildContext context) {
    if (isApple(context)) {
      // Cupertino text style even outside a Material (e.g. under a nav bar).
      return DefaultTextStyle(
        style: CupertinoTheme.of(context).textTheme.textStyle,
        child: SizedBox(
          width: double.infinity,
          child: CupertinoSlidingSegmentedControl<T>(
            groupValue: selected,
            onValueChanged: (v) {
              if (v != null && onChanged != null) {
                HapticFeedback.selectionClick();
                onChanged!(v);
              }
            },
            disabledChildren: onChanged == null ? segments.keys.toSet() : {},
            children: {
              for (final MapEntry(:key, :value) in segments.entries)
                key: Padding(
                  padding: const EdgeInsets.symmetric(vertical: 4),
                  child: Text(value, maxLines: 1),
                ),
            },
          ),
        ),
      );
    }
    return SizedBox(
      width: double.infinity,
      child: SegmentedButton<T>(
        showSelectedIcon: false,
        segments: [
          for (final MapEntry(:key, :value) in segments.entries)
            ButtonSegment(value: key, label: Text(value, maxLines: 1)),
        ],
        selected: {selected},
        onSelectionChanged: onChanged == null
            ? null
            : (s) => onChanged!(s.first),
      ),
    );
  }
}

/// Whether [labels] fit side by side in equal parts of [width] (a
/// segmented control, fixed tabs), each with [padding] around it, at the
/// user's text size.
bool labelsFit(
  BuildContext context,
  Iterable<String> labels,
  double width, {
  TextStyle? style,
  double padding = 24,
}) {
  final scaler = MediaQuery.textScalerOf(context);
  var widest = 0.0;
  for (final l in labels) {
    final p = TextPainter(
      text: TextSpan(text: l, style: style),
      textDirection: TextDirection.ltr,
      textScaler: scaler,
      maxLines: 1,
    )..layout();
    if (p.width > widest) widest = p.width;
    p.dispose();
  }
  return labels.length * (widest + padding) <= width;
}

/// Choices too many or too long for one row (a small phone, large text):
/// a button that says the choice and lists the others — iOS's pull-down
/// button, a Material menu button.
class _ChoiceMenu<T extends Object> extends StatelessWidget {
  const _ChoiceMenu({
    required this.title,
    required this.choices,
    required this.selected,
    required this.onChanged,
  });

  final String title;
  final Map<T, String> choices;
  final T selected;
  final ValueChanged<T>? onChanged;

  void _open(BuildContext context) => showActionSheet(
    context,
    title: title,
    actions: [
      for (final MapEntry(:key, :value) in choices.entries)
        SheetAction(
          label: value,
          selected: key == selected,
          onPressed: () {
            if (key != selected) onChanged?.call(key);
          },
        ),
    ],
  );

  @override
  Widget build(BuildContext context) {
    final label = choices[selected] ?? '';
    final enabled = onChanged != null;
    return Semantics(
      button: true,
      label: '$title: $label',
      hint: 'Shows the choices',
      excludeSemantics: true,
      child: SizedBox(
        key: const ValueKey('choice-menu'),
        width: double.infinity,
        child: isApple(context)
            ? CupertinoButton(
                padding: const EdgeInsets.symmetric(
                  horizontal: 12,
                  vertical: 8,
                ),
                color: CupertinoColors.tertiarySystemFill,
                onPressed: enabled ? () => _open(context) : null,
                child: Row(
                  children: [
                    Expanded(
                      child: Text(
                        label,
                        style: CupertinoTheme.of(context).textTheme.textStyle,
                      ),
                    ),
                    Icon(
                      CupertinoIcons.chevron_up_chevron_down,
                      size: 16,
                      color: CupertinoTheme.of(context).primaryColor,
                    ),
                  ],
                ),
              )
            : OutlinedButton(
                onPressed: enabled ? () => _open(context) : null,
                child: Row(
                  children: [
                    Expanded(child: Text(label)),
                    const Icon(Icons.arrow_drop_down),
                  ],
                ),
              ),
      ),
    );
  }
}

/// Text field: `CupertinoTextField` with placeholder and clear button on iOS,
/// outlined M3 field with floating label and helper text on Android.
class AdaptiveTextField extends StatelessWidget {
  const AdaptiveTextField({
    super.key,
    required this.controller,
    required this.label,
    this.helper,
    this.enabled = true,
    this.keyboardType = TextInputType.url,
    this.obscureText = false,
    this.textInputAction = TextInputAction.go,
    this.onSubmitted,
    this.prefix,
    this.hint,
    this.suffixText,
  });

  final TextEditingController controller;
  final String label;

  /// Example input (Android hint; on iOS shown as the helper line).
  final String? hint;

  /// Unit after the value, e.g. "Mbit/s".
  final String? suffixText;
  final String? helper;
  final bool enabled;
  final TextInputType keyboardType;
  final bool obscureText;
  final TextInputAction textInputAction;
  final ValueChanged<String>? onSubmitted;

  /// Leading icon (search fields).
  final AdaptiveIcon? prefix;

  @override
  Widget build(BuildContext context) {
    if (isApple(context)) {
      final secondary = CupertinoColors.secondaryLabel.resolveFrom(context);
      return Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          CupertinoTextField(
            controller: controller,
            enabled: enabled,
            placeholder: label,
            keyboardType: keyboardType,
            obscureText: obscureText,
            autocorrect: false,
            textInputAction: textInputAction,
            onSubmitted: onSubmitted,
            clearButtonMode: OverlayVisibilityMode.editing,
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 11),
            suffix: suffixText == null
                ? null
                : Padding(
                    padding: const EdgeInsets.only(right: 12),
                    child: Text(
                      suffixText!,
                      style: TextStyle(color: secondary),
                    ),
                  ),
            prefix: prefix == null
                ? null
                : Padding(
                    padding: const EdgeInsets.only(left: 10),
                    child: Icon(prefix!.cupertino, size: 18, color: secondary),
                  ),
            decoration: BoxDecoration(
              color: CupertinoColors.tertiarySystemFill.resolveFrom(context),
              borderRadius: BorderRadius.circular(10),
            ),
          ),
          if ((helper ?? hint) case final h? when h.trim().isNotEmpty)
            Padding(
              padding: const EdgeInsets.fromLTRB(12, 6, 12, 0),
              child: Text(h, style: TextStyle(fontSize: 13, color: secondary)),
            ),
        ],
      );
    }
    return TextField(
      controller: controller,
      enabled: enabled,
      keyboardType: keyboardType,
      obscureText: obscureText,
      autocorrect: false,
      textInputAction: textInputAction,
      onSubmitted: onSubmitted,
      decoration: InputDecoration(
        labelText: label,
        helperText: helper,
        helperMaxLines: 3,
        hintText: hint,
        suffixText: suffixText,
        prefixIcon: prefix == null ? null : Icon(prefix!.material),
        border: const OutlineInputBorder(),
      ),
    );
  }
}

/// A group of rows: inset grouped list on iOS, a titled block on Android.
/// A button at the end of a section header ("Edit"), as in the Health
/// app's pinned list on iOS and an M3 list header on Android.
class SectionAction {
  const SectionAction({
    required this.label,
    required this.onPressed,
    this.semanticLabel,
  });

  final String label;
  final VoidCallback onPressed;

  /// What a screen reader says when [label] alone is too short to mean
  /// anything ("Edit favourites" for "Edit").
  final String? semanticLabel;

  Widget build(BuildContext context, {required bool apple}) {
    final text = Text(label, semanticsLabel: semanticLabel);
    return apple
        ? PointerHighlight(
            child: CupertinoButton(
              padding: const EdgeInsets.symmetric(horizontal: 4),
              minimumSize: const Size(44, 44),
              onPressed: onPressed,
              child: DefaultTextStyle.merge(
                style: const TextStyle(fontSize: 15),
                child: text,
              ),
            ),
          )
        : TextButton(onPressed: onPressed, child: text);
  }
}

class AdaptiveSection extends StatelessWidget {
  const AdaptiveSection({
    super.key,
    this.header,
    this.headerAction,
    this.footer,
    required this.children,
  });

  final String? header;
  final SectionAction? headerAction;
  final String? footer;
  final List<Widget> children;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    if (isApple(context)) {
      final secondary = CupertinoColors.secondaryLabel.resolveFrom(context);
      final title = header == null
          ? null
          : Text(
              header!.toUpperCase(),
              style: TextStyle(
                fontSize: 13,
                fontWeight: FontWeight.w400,
                color: secondary,
              ),
            );
      return CupertinoListSection.insetGrouped(
        margin: const EdgeInsets.only(bottom: 16),
        header: headerAction == null
            ? title
            : Row(
                children: [
                  Expanded(child: title ?? const SizedBox.shrink()),
                  headerAction!.build(context, apple: true),
                ],
              ),
        footer: footer == null
            ? null
            : Text(footer!, style: TextStyle(fontSize: 13, color: secondary)),
        children: children,
      );
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        if (header != null || headerAction != null)
          Padding(
            padding: headerAction == null
                ? const EdgeInsets.fromLTRB(4, 8, 4, 8)
                : const EdgeInsets.fromLTRB(4, 0, 0, 0),
            child: Row(
              children: [
                Expanded(
                  child: Text(
                    header ?? '',
                    style: theme.textTheme.titleSmall?.copyWith(
                      color: theme.colorScheme.primary,
                    ),
                  ),
                ),
                if (headerAction != null)
                  headerAction!.build(context, apple: false),
              ],
            ),
          ),
        Card.filled(
          margin: EdgeInsets.zero,
          clipBehavior: Clip.antiAlias,
          color: theme.colorScheme.surfaceContainerLow,
          child: Column(children: children),
        ),
        if (footer != null)
          Padding(
            padding: const EdgeInsets.fromLTRB(4, 8, 4, 0),
            child: Text(
              footer!,
              style: theme.textTheme.bodySmall?.copyWith(
                color: theme.colorScheme.onSurfaceVariant,
              ),
            ),
          ),
        const SizedBox(height: 16),
      ],
    );
  }
}

/// A row in an [AdaptiveSection]: `CupertinoListTile` with disclosure chevron
/// on iOS, M3 `ListTile` on Android.
class AdaptiveTile extends StatelessWidget {
  const AdaptiveTile({
    super.key,
    this.icon,
    required this.title,
    this.subtitle,
    this.trailing,
    this.onTap,
    this.selected = false,
    this.chevron = true,
  });

  final AdaptiveIcon? icon;
  final String title;
  final String? subtitle;
  final Widget? trailing;
  final VoidCallback? onTap;

  /// The row whose page is open beside the list (list_detail.dart).
  final bool selected;

  /// iOS: the disclosure chevron of a row that opens something. Off for a
  /// row whose tap copies its value or acts in place (Apple HIG: the
  /// chevron means navigation).
  final bool chevron;

  @override
  Widget build(BuildContext context) {
    if (isApple(context)) {
      return PointerHover(
        enabled: onTap != null,
        builder: (context, over) => _appleTile(context, over),
      );
    }
    return ListTile(
      leading: icon == null ? null : Icon(icon!.material, color: icon!.color),
      title: Text(title),
      subtitle: subtitle == null ? null : Text(subtitle!),
      trailing: trailing,
      onTap: onTap,
      selected: selected,
      selectedTileColor: selected
          ? Theme.of(context).colorScheme.secondaryContainer
          : null,
    );
  }

  /// iOS: [over] while a pointer is over the row (iPad), which then shows
  /// a light highlight, as iPadOS list rows do.
  Widget _appleTile(BuildContext context, bool over) {
    final tile = CupertinoListTile(
      backgroundColor: selected
          ? CupertinoColors.systemFill.resolveFrom(context)
          : over
          ? CupertinoColors.tertiarySystemFill.resolveFrom(context)
          : null,
      leading: icon == null
          ? null
          : Icon(
              icon!.cupertino,
              color: icon!.color ?? CupertinoTheme.of(context).primaryColor,
            ),
      title: Text(title),
      // One line, as CupertinoListTile has it, unless the subtitle has
      // several (a port's banner and its web answer): each gets its own.
      subtitle: subtitle == null
          ? null
          : Text(
              subtitle!,
              maxLines: '\n'.allMatches(subtitle!).length + 1,
              overflow: TextOverflow.ellipsis,
            ),
      // CupertinoListTile gives the detail all the width it asks for: on a
      // small phone with large text it pushes past the edge. At most 40 %
      // of the screen, shortened with "…" (Material's ListTile does it).
      additionalInfo: trailing == null
          ? null
          : ConstrainedBox(
              constraints: BoxConstraints(
                maxWidth: MediaQuery.sizeOf(context).width * 0.4,
              ),
              child: DefaultTextStyle.merge(
                overflow: TextOverflow.ellipsis,
                child: trailing!,
              ),
            ),
      trailing: onTap == null || !chevron
          ? null
          : const CupertinoListTileChevron(),
      onTap: onTap,
    );
    return selected ? Semantics(selected: true, child: tile) : tile;
  }
}

/// A content card: rounded grouped-background block on iOS, outlined M3
/// card on Android.
class AdaptiveCard extends StatelessWidget {
  const AdaptiveCard({
    super.key,
    required this.child,
    this.highlight = false,
    this.selected = false,
    this.margin = const EdgeInsets.only(bottom: 8),
  });

  final Widget child;

  /// Emphasised card (the target hop, a summary).
  final bool highlight;

  /// The card whose details are shown beside the list: outlined in the
  /// tint, and read as selected.
  final bool selected;
  final EdgeInsets margin;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    Widget card;
    if (isApple(context)) {
      final tint = CupertinoTheme.of(context).primaryColor;
      // A Material, so ListTiles and InkWells inside keep their highlights.
      card = Padding(
        padding: margin,
        child: Material(
          color: highlight
              ? scheme.primaryContainer
              : CupertinoColors.secondarySystemGroupedBackground.resolveFrom(
                  context,
                ),
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(10),
            side: selected
                ? BorderSide(color: tint, width: 2)
                : BorderSide.none,
          ),
          clipBehavior: Clip.antiAlias,
          child: child,
        ),
      );
    } else {
      final edge = selected
          ? RoundedRectangleBorder(
              borderRadius: BorderRadius.circular(12),
              side: BorderSide(color: scheme.primary, width: 2),
            )
          : null;
      card = highlight
          ? Card.filled(
              margin: margin,
              color: scheme.primaryContainer,
              shape: edge,
              child: child,
            )
          : Card.outlined(margin: margin, shape: edge, child: child);
    }
    return selected ? Semantics(selected: true, child: card) : card;
  }
}

/// Activity indicator: `CupertinoActivityIndicator` / M3 circular progress.
class AdaptiveSpinner extends StatelessWidget {
  const AdaptiveSpinner({super.key, this.size = 18});

  final double size;

  @override
  Widget build(BuildContext context) => isApple(context)
      ? CupertinoActivityIndicator(radius: size / 2)
      : SizedBox.square(
          dimension: size,
          child: const CircularProgressIndicator(strokeWidth: 2),
        );
}

/// A secondary inline button (Retry, Load WHOIS…).
class AdaptiveTextButton extends StatelessWidget {
  const AdaptiveTextButton({
    super.key,
    required this.label,
    required this.onPressed,
  });

  final String label;
  final VoidCallback? onPressed;

  @override
  Widget build(BuildContext context) => isApple(context)
      ? CupertinoButton(
          padding: const EdgeInsets.symmetric(horizontal: 8),
          onPressed: onPressed,
          child: Text(label),
        )
      : TextButton(onPressed: onPressed, child: Text(label));
}

/// A destructive choice offered next to Save in [showTextPrompt].
typedef PromptDestructive = ({String label, VoidCallback onPressed});

/// Asks for one line of text: `CupertinoAlertDialog` with a text field on
/// iOS, an M3 `AlertDialog` on Android. Returns the text as typed (the
/// caller trims), or null when cancelled or when [destructive] was chosen
/// (its callback runs after the dialog closes).
Future<String?> showTextPrompt(
  BuildContext context, {
  required String title,
  String? message,
  String initial = '',
  String? placeholder,
  String action = 'Save',
  int? maxLength,
  PromptDestructive? destructive,
}) {
  final prompt = _TextPrompt(
    title: title,
    message: message,
    initial: initial,
    placeholder: placeholder,
    action: action,
    maxLength: maxLength,
    destructive: destructive,
  );
  return isApple(context)
      ? showCupertinoDialog<String>(context: context, builder: (_) => prompt)
      : showDialog<String>(context: context, builder: (_) => prompt);
}

class _TextPrompt extends StatefulWidget {
  const _TextPrompt({
    required this.title,
    required this.message,
    required this.initial,
    required this.placeholder,
    required this.action,
    required this.maxLength,
    required this.destructive,
  });

  final String title;
  final String? message;
  final String initial;
  final String? placeholder;
  final String action;
  final int? maxLength;
  final PromptDestructive? destructive;

  @override
  State<_TextPrompt> createState() => _TextPromptState();
}

class _TextPromptState extends State<_TextPrompt> {
  late final _controller = TextEditingController(text: widget.initial)
    ..selection = TextSelection(
      baseOffset: 0,
      extentOffset: widget.initial.length,
    );

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  void _done() => Navigator.of(context).pop(_controller.text);

  void _destroy() {
    Navigator.of(context).pop();
    widget.destructive!.onPressed();
  }

  @override
  Widget build(BuildContext context) {
    final limit = widget.maxLength == null
        ? const <TextInputFormatter>[]
        : [LengthLimitingTextInputFormatter(widget.maxLength)];
    if (isApple(context)) {
      return CupertinoAlertDialog(
        title: Text(widget.title),
        content: Column(
          children: [
            if (widget.message != null) ...[
              Text(widget.message!),
              const SizedBox(height: 12),
            ],
            CupertinoTextField(
              controller: _controller,
              autofocus: true,
              placeholder: widget.placeholder,
              clearButtonMode: OverlayVisibilityMode.editing,
              textInputAction: TextInputAction.done,
              inputFormatters: limit,
              onSubmitted: (_) => _done(),
            ),
          ],
        ),
        // Two actions side by side; with a third, iOS stacks them and
        // Cancel goes last.
        actions: widget.destructive == null
            ? [
                CupertinoDialogAction(
                  onPressed: () => Navigator.of(context).pop(),
                  child: const Text('Cancel'),
                ),
                CupertinoDialogAction(
                  isDefaultAction: true,
                  onPressed: _done,
                  child: Text(widget.action),
                ),
              ]
            : [
                CupertinoDialogAction(
                  isDefaultAction: true,
                  onPressed: _done,
                  child: Text(widget.action),
                ),
                CupertinoDialogAction(
                  isDestructiveAction: true,
                  onPressed: _destroy,
                  child: Text(widget.destructive!.label),
                ),
                CupertinoDialogAction(
                  onPressed: () => Navigator.of(context).pop(),
                  child: const Text('Cancel'),
                ),
              ],
      );
    }
    return AlertDialog(
      title: Text(widget.title),
      content: TextField(
        controller: _controller,
        autofocus: true,
        textInputAction: TextInputAction.done,
        inputFormatters: limit,
        decoration: InputDecoration(
          hintText: widget.placeholder,
          helperText: widget.message,
          helperMaxLines: 3,
        ),
        onSubmitted: (_) => _done(),
      ),
      actions: [
        if (widget.destructive != null)
          TextButton(
            style: TextButton.styleFrom(
              foregroundColor: Theme.of(context).colorScheme.error,
            ),
            onPressed: _destroy,
            child: Text(widget.destructive!.label),
          ),
        TextButton(
          onPressed: () => Navigator.of(context).pop(),
          child: const Text('Cancel'),
        ),
        TextButton(onPressed: _done, child: Text(widget.action)),
      ],
    );
  }
}

/// One action in [showActionSheet].
class SheetAction {
  const SheetAction({
    required this.label,
    this.icon,
    this.cupertinoIcon,
    required this.onPressed,
    this.selected = false,
  });

  final String label;
  final IconData? icon;
  final IconData? cupertinoIcon;
  final VoidCallback onPressed;

  /// The current choice of a list of choices: a check mark beside it.
  final bool selected;
}

/// Where the last touch or click went down in the window, and when: a
/// popover on an iPad opens beside the button that opened it. The app's
/// root records it (main.dart).
abstract final class PointerSpot {
  static Offset? _at;
  static DateTime _when = DateTime(0);

  static void down(Offset at) {
    _at = at;
    _when = DateTime.now();
  }

  /// The last spot if it is fresh (not from a keyboard shortcut later on).
  static Offset? get recent =>
      DateTime.now().difference(_when) < const Duration(seconds: 2)
      ? _at
      : null;
}

/// The window is a regular width (an iPad, not a phone; Stage Manager and
/// Split View windows of 600 and up).
bool _regularWidth(BuildContext context) {
  final view = View.of(context);
  return view.physicalSize.width / view.devicePixelRatio >= 600;
}

/// A popover: a small panel beside [anchor] (centred without one), closed
/// by a tap outside it or by Esc; the app behind is not dimmed.
class _PopoverRoute extends PopupRoute<void> {
  _PopoverRoute({
    required this.anchor,
    required this.label,
    required this.builder,
  });

  final Offset? anchor;
  final String label;
  final WidgetBuilder builder;

  @override
  Color? get barrierColor => const Color(0x00000000);

  @override
  bool get barrierDismissible => true;

  @override
  String get barrierLabel => 'Close $label';

  @override
  Duration get transitionDuration => const Duration(milliseconds: 180);

  @override
  Widget buildPage(
    BuildContext context,
    Animation<double> animation,
    Animation<double> secondaryAnimation,
  ) => SafeArea(
    child: CustomSingleChildLayout(
      delegate: _PopoverLayout(
        anchor: anchor,
        // The window's insets are left out by the SafeArea.
        origin: MediaQuery.paddingOf(context).topLeft,
      ),
      child: builder(context),
    ),
  );

  @override
  Widget buildTransitions(
    BuildContext context,
    Animation<double> animation,
    Animation<double> secondaryAnimation,
    Widget child,
  ) {
    final curve = CurvedAnimation(parent: animation, curve: Curves.easeOut);
    return FadeTransition(
      opacity: curve,
      child: ScaleTransition(
        scale: Tween(begin: 0.96, end: 1.0).animate(curve),
        child: child,
      ),
    );
  }
}

class _PopoverLayout extends SingleChildLayoutDelegate {
  _PopoverLayout({required this.anchor, required this.origin});

  final Offset? anchor;
  final Offset origin;
  static const _margin = 12.0;

  @override
  BoxConstraints getConstraintsForChild(BoxConstraints constraints) =>
      BoxConstraints(
        maxWidth: math.min(320, constraints.maxWidth - 2 * _margin),
        maxHeight: constraints.maxHeight * 0.7,
      );

  @override
  Offset getPositionForChild(Size size, Size child) {
    final a = anchor == null ? null : anchor! - origin;
    if (a == null) {
      return Offset(
        (size.width - child.width) / 2,
        (size.height - child.height) / 2,
      );
    }
    double clamp(double v, double lo, double hi) =>
        hi < lo ? lo : v.clamp(lo, hi);
    final x = clamp(
      a.dx - child.width / 2,
      _margin,
      size.width - child.width - _margin,
    );
    // Below what was tapped when it fits, above it otherwise.
    final below = a.dy + 24;
    final y = below + child.height <= size.height - _margin
        ? below
        : clamp(
            a.dy - 24 - child.height,
            _margin,
            size.height - child.height - _margin,
          );
    return Offset(x, y);
  }

  @override
  bool shouldRelayout(_PopoverLayout old) =>
      old.anchor != anchor || old.origin != origin;
}

/// The actions of [showActionSheet] in a popover, as an iPad menu: the
/// label, its symbol on the right, a check mark by the current choice.
class _ActionPopover extends StatelessWidget {
  const _ActionPopover({
    required this.title,
    this.message,
    required this.actions,
  });

  final String title;
  final String? message;
  final List<SheetAction> actions;

  @override
  Widget build(BuildContext context) {
    final text = CupertinoTheme.of(context).textTheme.textStyle;
    final label = CupertinoColors.label.resolveFrom(context);
    final secondary = CupertinoColors.secondaryLabel.resolveFrom(context);
    final separator = CupertinoColors.separator.resolveFrom(context);
    final message = this.message;
    return Semantics(
      scopesRoute: true,
      namesRoute: true,
      explicitChildNodes: true,
      label: title,
      child: DecoratedBox(
        decoration: BoxDecoration(
          color: CupertinoColors.secondarySystemGroupedBackground.resolveFrom(
            context,
          ),
          borderRadius: BorderRadius.circular(13),
          boxShadow: const [
            BoxShadow(
              color: Color(0x33000000),
              blurRadius: 30,
              offset: Offset(0, 10),
            ),
          ],
        ),
        child: ClipRRect(
          borderRadius: BorderRadius.circular(13),
          child: SingleChildScrollView(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Padding(
                  padding: const EdgeInsets.fromLTRB(16, 12, 16, 10),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Semantics(
                        header: true,
                        child: Text(
                          title,
                          style: text.copyWith(
                            fontSize: 13,
                            fontWeight: FontWeight.w600,
                            color: secondary,
                          ),
                        ),
                      ),
                      if (message != null && message.isNotEmpty)
                        Text(
                          message,
                          style: text.copyWith(fontSize: 13, color: secondary),
                        ),
                    ],
                  ),
                ),
                for (final a in actions) ...[
                  ColoredBox(
                    color: separator,
                    child: const SizedBox(height: 0.5),
                  ),
                  CupertinoButton(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 16,
                      vertical: 11,
                    ),
                    minimumSize: const Size(44, 44),
                    onPressed: () {
                      Navigator.of(context).pop();
                      a.onPressed();
                    },
                    child: Row(
                      children: [
                        if (a.selected) ...[
                          Icon(
                            CupertinoIcons.checkmark,
                            size: 17,
                            color: label,
                          ),
                          const SizedBox(width: 8),
                        ],
                        Expanded(
                          child: Text(
                            a.label,
                            style: text.copyWith(fontSize: 17, color: label),
                          ),
                        ),
                        if (a.cupertinoIcon != null) ...[
                          const SizedBox(width: 12),
                          Icon(a.cupertinoIcon, size: 20, color: label),
                        ],
                      ],
                    ),
                  ),
                ],
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// Actions on an item: `CupertinoActionSheet` with Cancel on an iPhone, a
/// popover beside what was tapped on an iPad, M3 modal bottom sheet with
/// list items on Android.
Future<void> showActionSheet(
  BuildContext context, {
  required String title,
  String? message,
  required List<SheetAction> actions,
}) {
  if (isApple(context)) {
    // An iPad: a popover beside what was tapped (Apple HIG: action sheets
    // on iPad are popovers, without Cancel).
    if (_regularWidth(context)) {
      return Navigator.of(context, rootNavigator: true).push(
        _PopoverRoute(
          anchor: PointerSpot.recent,
          label: title,
          builder: (ctx) =>
              _ActionPopover(title: title, message: message, actions: actions),
        ),
      );
    }
    return showCupertinoModalPopup<void>(
      context: context,
      builder: (ctx) => CupertinoActionSheet(
        title: Text(title),
        message: message == null ? null : Text(message),
        actions: [
          for (final a in actions)
            CupertinoActionSheetAction(
              onPressed: () {
                Navigator.of(ctx).pop();
                a.onPressed();
              },
              child: a.selected
                  ? Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        const Icon(CupertinoIcons.checkmark, size: 18),
                        const SizedBox(width: 8),
                        Flexible(child: Text(a.label)),
                      ],
                    )
                  : Text(a.label),
            ),
        ],
        cancelButton: CupertinoActionSheetAction(
          isDefaultAction: true,
          onPressed: () => Navigator.of(ctx).pop(),
          child: const Text('Cancel'),
        ),
      ),
    );
  }
  return showModalBottomSheet<void>(
    context: context,
    // Over the whole app, not only the pane a page sits in.
    useRootNavigator: true,
    showDragHandle: true,
    useSafeArea: true,
    // As tall as its actions need, and scrolling past that: large text, a
    // phone on its side.
    isScrollControlled: true,
    builder: (ctx) {
      final theme = Theme.of(ctx);
      return SafeArea(
        child: SingleChildScrollView(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Padding(
                padding: const EdgeInsets.fromLTRB(24, 0, 24, 8),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(title, style: theme.textTheme.titleLarge),
                    if (message != null)
                      Text(
                        message,
                        style: theme.textTheme.bodyMedium?.copyWith(
                          color: theme.colorScheme.onSurfaceVariant,
                        ),
                      ),
                  ],
                ),
              ),
              for (final a in actions)
                ListTile(
                  contentPadding: const EdgeInsets.symmetric(horizontal: 24),
                  leading: a.icon == null ? null : Icon(a.icon),
                  title: Text(a.label),
                  selected: a.selected,
                  trailing: a.selected ? const Icon(Icons.check) : null,
                  onTap: () {
                    Navigator.of(ctx).pop();
                    a.onPressed();
                  },
                ),
              const SizedBox(height: 8),
            ],
          ),
        ),
      );
    },
  );
}

/// A short confirmation ("Copied"): M3 SnackBar on Android; on iOS a brief
/// HUD-style label with a success haptic (iOS has no snackbars). With
/// [error], a failure ("Could not share") instead.
void showNotice(BuildContext context, String text, {bool error = false}) {
  if (!isApple(context)) {
    ScaffoldMessenger.of(context)
      ..hideCurrentSnackBar()
      ..showSnackBar(SnackBar(content: Text(text)));
    return;
  }
  error
      ? HapticFeedback.errorNotification()
      : HapticFeedback.successNotification();
  final overlay = Overlay.of(context);
  late final OverlayEntry entry;
  entry = OverlayEntry(
    builder: (ctx) => Positioned.fill(
      child: IgnorePointer(
        child: Center(
          child: Container(
            margin: const EdgeInsets.symmetric(horizontal: 32),
            padding: const EdgeInsets.symmetric(horizontal: 20, vertical: 14),
            decoration: BoxDecoration(
              color: CupertinoColors.systemGrey6
                  .resolveFrom(ctx)
                  .withValues(alpha: 0.95),
              borderRadius: BorderRadius.circular(14),
            ),
            child: DefaultTextStyle(
              style: TextStyle(
                fontFamily: 'CupertinoSystemText',
                fontSize: 15,
                color: CupertinoColors.label.resolveFrom(ctx),
              ),
              child: Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Icon(
                    error
                        ? CupertinoIcons.exclamationmark_circle_fill
                        : CupertinoIcons.check_mark_circled_solid,
                    size: 20,
                    color:
                        (error
                                ? CupertinoColors.systemRed
                                : CupertinoColors.systemGreen)
                            .resolveFrom(ctx),
                  ),
                  const SizedBox(width: 8),
                  Flexible(child: Text(text)),
                ],
              ),
            ),
          ),
        ),
      ),
    ),
  );
  overlay.insert(entry);
  Future<void>.delayed(const Duration(milliseconds: 1400), () {
    if (entry.mounted) entry.remove();
  });
}

/// Something that happened elsewhere, with a way to go there (a
/// measurement left with Back has ended): a snackbar with an action on
/// Android, a banner from the top on iOS, as iOS shows notifications, that
/// opens it when tapped and goes away when swiped up. Read out by screen
/// readers.
void showBanner(
  BuildContext context, {
  required String title,
  required String body,
  required String action,
  required VoidCallback onOpen,
}) {
  if (!isApple(context)) {
    ScaffoldMessenger.of(context)
      ..hideCurrentSnackBar()
      ..showSnackBar(
        SnackBar(
          content: Text('$title\n$body'),
          duration: const Duration(seconds: 6),
          persist: false,
          action: SnackBarAction(label: action, onPressed: onOpen),
        ),
      );
    return;
  }
  HapticFeedback.successNotification();
  final overlay = Overlay.of(context);
  late final OverlayEntry entry;
  // Inserted is enough: a busy frame may not have built it yet.
  var open = true;
  void close() {
    if (!open) return;
    open = false;
    entry.remove();
  }

  entry = OverlayEntry(
    builder: (_) => _Banner(
      title: title,
      body: body,
      onTap: () {
        close();
        onOpen();
      },
      onDismiss: close,
    ),
  );
  overlay.insert(entry);
  SemanticsService.sendAnnouncement(
    View.of(context),
    '$title. $body',
    Directionality.of(context),
  );
  Future<void>.delayed(const Duration(seconds: 5), close);
}

class _Banner extends StatelessWidget {
  const _Banner({
    required this.title,
    required this.body,
    required this.onTap,
    required this.onDismiss,
  });

  final String title;
  final String body;
  final VoidCallback onTap;
  final VoidCallback onDismiss;

  @override
  Widget build(BuildContext context) {
    final label = CupertinoColors.label.resolveFrom(context);
    return Positioned(
      top: 0,
      left: 0,
      right: 0,
      child: SafeArea(
        bottom: false,
        child: TweenAnimationBuilder<double>(
          tween: Tween(begin: -1, end: 0),
          duration: const Duration(milliseconds: 250),
          curve: Curves.easeOut,
          builder: (_, dy, child) =>
              FractionalTranslation(translation: Offset(0, dy), child: child),
          child: Padding(
            padding: const EdgeInsets.fromLTRB(8, 4, 8, 0),
            child: Semantics(
              button: true,
              label: '$title. $body',
              excludeSemantics: true,
              child: GestureDetector(
                onTap: onTap,
                onVerticalDragEnd: (d) {
                  if ((d.primaryVelocity ?? 0) < 0) onDismiss();
                },
                child: Container(
                  padding: const EdgeInsets.fromLTRB(14, 12, 14, 12),
                  decoration: BoxDecoration(
                    color: CupertinoColors.secondarySystemGroupedBackground
                        .resolveFrom(context)
                        .withValues(alpha: 0.97),
                    borderRadius: BorderRadius.circular(18),
                    boxShadow: const [
                      BoxShadow(
                        color: Color(0x33000000),
                        blurRadius: 16,
                        offset: Offset(0, 4),
                      ),
                    ],
                  ),
                  child: DefaultTextStyle(
                    style: TextStyle(
                      fontFamily: 'CupertinoSystemText',
                      fontSize: 15,
                      color: label,
                    ),
                    child: Row(
                      children: [
                        Icon(
                          CupertinoIcons.check_mark_circled_solid,
                          size: 24,
                          color: CupertinoColors.systemGreen.resolveFrom(
                            context,
                          ),
                        ),
                        const SizedBox(width: 12),
                        Expanded(
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            mainAxisSize: MainAxisSize.min,
                            children: [
                              Text(
                                title,
                                style: const TextStyle(
                                  fontWeight: FontWeight.w600,
                                ),
                              ),
                              Text(body),
                            ],
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// Copies [text] and confirms it the platform way.
void copyWithNotice(BuildContext context, String text, {String? notice}) {
  Clipboard.setData(ClipboardData(text: text));
  showNotice(context, notice ?? 'Copied');
}

/// One-line status above results, with an activity indicator while busy.
class StatusLine extends StatelessWidget {
  const StatusLine({super.key, required this.text, this.busy = false});

  final String text;
  final bool busy;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    // The result in a line: full label colour on iOS, where secondaryLabel
    // on the grouped background stays under 4.5:1 contrast.
    final color = isApple(context)
        ? CupertinoColors.label.resolveFrom(context)
        : theme.colorScheme.onSurfaceVariant;
    return Padding(
      padding: const EdgeInsets.fromLTRB(4, 0, 4, 12),
      child: Row(
        children: [
          if (busy) ...[
            const AdaptiveSpinner(size: 14),
            const SizedBox(width: 8),
          ],
          Expanded(
            child: Text(
              text,
              style: theme.textTheme.bodyMedium?.copyWith(color: color),
            ),
          ),
        ],
      ),
    );
  }
}
