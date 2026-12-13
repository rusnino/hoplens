// Thin platform layer: Apple HIG on iOS, Material Design 3 on Android.
//
// Screens build their content once and use these widgets for everything the
// platform guidelines regulate: navigation bars, primary actions, segmented
// controls, text fields, lists, sheets and notices. Charts and other data
// visuals stay shared. The platform comes from `Theme.of(context).platform`
// (not `dart:io`), so widget tests and screenshots can render both.
// See docs/ux/ux-review.md §6.

import 'package:cupertino_ui/cupertino_ui.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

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
          child: CupertinoButton(
            padding: const EdgeInsets.symmetric(horizontal: 8),
            minimumSize: const Size(44, 44),
            onPressed: onPressed,
            child: Icon(cupertinoIcon, size: 24),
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
  });

  final String title;
  final String? subtitle;
  final List<AdaptiveAction> actions;
  final List<Widget> children;
  final PrimaryAction? primary;
  final EdgeInsets padding;

  @override
  Widget build(BuildContext context) {
    final apple = isApple(context);
    final embedded = EmbeddedPage.of(context);
    final fabSpace = !apple && primary != null ? 88.0 : 0.0;

    Widget list = ListView(
      padding: padding.copyWith(bottom: padding.bottom + fabSpace),
      children: [
        if (embedded && actions.isNotEmpty)
          Align(
            alignment: Alignment.centerRight,
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [for (final a in actions) a.build(context)],
            ),
          ),
        ...children,
      ],
    );

    if (apple) {
      list = Material(type: MaterialType.transparency, child: list);
      final body = Column(
        children: [
          Expanded(child: list),
          if (primary != null) _BottomToolbar(action: primary!),
        ],
      );
      if (embedded) return body;
      return CupertinoPageScaffold(
        backgroundColor: CupertinoColors.systemGroupedBackground,
        navigationBar: CupertinoNavigationBar(
          middle: _Title(title: title, subtitle: subtitle),
          trailing: actions.isEmpty
              ? null
              : Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [for (final a in actions) a.build(context)],
                ),
        ),
        child: SafeArea(bottom: false, child: body),
      );
    }

    final fab = primary == null ? null : _Fab(action: primary!);
    if (embedded) {
      return Scaffold(
        backgroundColor: Colors.transparent,
        body: list,
        floatingActionButton: fab,
      );
    }
    return Scaffold(
      appBar: AppBar(
        title: _Title(title: title, subtitle: subtitle),
        actions: [for (final a in actions) a.build(context)],
      ),
      body: list,
      floatingActionButton: fab,
    );
  }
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
        minimum: const EdgeInsets.only(bottom: 8),
        child: Padding(
          padding: const EdgeInsets.fromLTRB(16, 8, 16, 0),
          child: SizedBox(
            width: double.infinity,
            child: action.stop
                ? CupertinoButton.tinted(
                    onPressed: _haptic(action.onPressed),
                    child: label,
                  )
                : CupertinoButton.filled(
                    onPressed: _haptic(action.onPressed),
                    child: label,
                  ),
          ),
        ),
      ),
    );
  }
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
/// Android.
Future<T?> pushPage<T>(
  BuildContext context, {
  required String title,
  required WidgetBuilder builder,
}) {
  final route = isApple(context)
      ? CupertinoPageRoute<T>(title: title, builder: builder)
      : MaterialPageRoute<T>(builder: builder);
  return Navigator.of(context).push(route);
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
  });

  /// Value → short label, in display order.
  final Map<T, String> segments;
  final T selected;

  /// Null disables the control.
  final ValueChanged<T>? onChanged;

  @override
  Widget build(BuildContext context) {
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
        hintText: hint,
        suffixText: suffixText,
        prefixIcon: prefix == null ? null : Icon(prefix!.material),
        border: const OutlineInputBorder(),
      ),
    );
  }
}

/// A group of rows: inset grouped list on iOS, a titled block on Android.
class AdaptiveSection extends StatelessWidget {
  const AdaptiveSection({
    super.key,
    this.header,
    this.footer,
    required this.children,
  });

  final String? header;
  final String? footer;
  final List<Widget> children;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    if (isApple(context)) {
      final secondary = CupertinoColors.secondaryLabel.resolveFrom(context);
      return CupertinoListSection.insetGrouped(
        margin: const EdgeInsets.only(bottom: 16),
        header: header == null
            ? null
            : Text(
                header!.toUpperCase(),
                style: TextStyle(
                  fontSize: 13,
                  fontWeight: FontWeight.w400,
                  color: secondary,
                ),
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
        if (header != null)
          Padding(
            padding: const EdgeInsets.fromLTRB(4, 8, 4, 8),
            child: Text(
              header!,
              style: theme.textTheme.titleSmall?.copyWith(
                color: theme.colorScheme.primary,
              ),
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
  });

  final AdaptiveIcon? icon;
  final String title;
  final String? subtitle;
  final Widget? trailing;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    if (isApple(context)) {
      return CupertinoListTile(
        leading: icon == null
            ? null
            : Icon(
                icon!.cupertino,
                color: CupertinoTheme.of(context).primaryColor,
              ),
        title: Text(title),
        subtitle: subtitle == null ? null : Text(subtitle!),
        additionalInfo: trailing,
        trailing: onTap == null ? null : const CupertinoListTileChevron(),
        onTap: onTap,
      );
    }
    return ListTile(
      leading: icon == null ? null : Icon(icon!.material),
      title: Text(title),
      subtitle: subtitle == null ? null : Text(subtitle!),
      trailing: trailing,
      onTap: onTap,
    );
  }
}

/// A content card: rounded grouped-background block on iOS, outlined M3
/// card on Android.
class AdaptiveCard extends StatelessWidget {
  const AdaptiveCard({
    super.key,
    required this.child,
    this.highlight = false,
    this.margin = const EdgeInsets.only(bottom: 8),
  });

  final Widget child;

  /// Emphasised card (the target hop, a summary).
  final bool highlight;
  final EdgeInsets margin;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    if (isApple(context)) {
      // A Material, so ListTiles and InkWells inside keep their highlights.
      return Padding(
        padding: margin,
        child: Material(
          color: highlight
              ? scheme.primaryContainer
              : CupertinoColors.secondarySystemGroupedBackground.resolveFrom(
                  context,
                ),
          borderRadius: BorderRadius.circular(10),
          clipBehavior: Clip.antiAlias,
          child: child,
        ),
      );
    }
    return highlight
        ? Card.filled(
            margin: margin,
            color: scheme.primaryContainer,
            child: child,
          )
        : Card.outlined(margin: margin, child: child);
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

/// One action in [showActionSheet].
class SheetAction {
  const SheetAction({
    required this.label,
    this.icon,
    this.cupertinoIcon,
    required this.onPressed,
  });

  final String label;
  final IconData? icon;
  final IconData? cupertinoIcon;
  final VoidCallback onPressed;
}

/// Actions on an item: `CupertinoActionSheet` with Cancel on iOS, M3 modal
/// bottom sheet with list items on Android.
Future<void> showActionSheet(
  BuildContext context, {
  required String title,
  String? message,
  required List<SheetAction> actions,
}) {
  if (isApple(context)) {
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
              child: Text(a.label),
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
    showDragHandle: true,
    useSafeArea: true,
    builder: (ctx) {
      final theme = Theme.of(ctx);
      return SafeArea(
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
                onTap: () {
                  Navigator.of(ctx).pop();
                  a.onPressed();
                },
              ),
            const SizedBox(height: 8),
          ],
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
  error ? HapticFeedback.heavyImpact() : HapticFeedback.mediumImpact();
  final overlay = Overlay.of(context);
  late final OverlayEntry entry;
  entry = OverlayEntry(
    builder: (ctx) => Positioned.fill(
      child: IgnorePointer(
        child: Center(
          child: Container(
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
                  Text(text),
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
