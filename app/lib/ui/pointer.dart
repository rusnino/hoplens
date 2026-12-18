import 'package:cupertino_ui/cupertino_ui.dart';

/// iPadOS's pointer effects for Cupertino controls, which Flutter's
/// Cupertino widgets do not draw: with a trackpad or a mouse, a control
/// under the pointer shows a rounded highlight behind it, or lifts a little
/// when it is a filled button (Apple HIG, "Pointing devices"). Nothing
/// changes with touch. Android's Material widgets have hover states of their
/// own, so these are for iOS only.
class PointerHighlight extends StatefulWidget {
  const PointerHighlight({
    super.key,
    required this.child,
    this.enabled = true,
    this.lift = false,
    this.radius = 10,
  });

  final Widget child;

  /// A disabled control has no effect.
  final bool enabled;

  /// A filled button grows slightly instead of getting a background.
  final bool lift;

  final double radius;

  @override
  State<PointerHighlight> createState() => _PointerHighlightState();
}

class _PointerHighlightState extends State<PointerHighlight> {
  bool _over = false;

  @override
  Widget build(BuildContext context) {
    final on = _over && widget.enabled;
    final child = widget.lift
        ? AnimatedScale(
            scale: on ? 1.02 : 1,
            duration: const Duration(milliseconds: 120),
            child: widget.child,
          )
        : AnimatedContainer(
            duration: const Duration(milliseconds: 120),
            decoration: BoxDecoration(
              color: on
                  ? CupertinoColors.systemFill.resolveFrom(context)
                  : CupertinoColors.systemFill
                        .resolveFrom(context)
                        .withValues(alpha: 0),
              borderRadius: BorderRadius.circular(widget.radius),
            ),
            child: widget.child,
          );
    return MouseRegion(
      cursor: widget.enabled ? SystemMouseCursors.click : MouseCursor.defer,
      onEnter: (_) => setState(() => _over = true),
      onExit: (_) => setState(() => _over = false),
      child: child,
    );
  }
}

/// A row that the pointer highlights while over it (iPad), as a list row
/// in an iPadOS app does: [builder] gets whether the pointer is over it.
class PointerHover extends StatefulWidget {
  const PointerHover({super.key, required this.builder, this.enabled = true});

  final Widget Function(BuildContext context, bool over) builder;
  final bool enabled;

  @override
  State<PointerHover> createState() => _PointerHoverState();
}

class _PointerHoverState extends State<PointerHover> {
  bool _over = false;

  @override
  Widget build(BuildContext context) => MouseRegion(
    cursor: widget.enabled ? SystemMouseCursors.click : MouseCursor.defer,
    onEnter: (_) => setState(() => _over = true),
    onExit: (_) => setState(() => _over = false),
    child: widget.builder(context, _over && widget.enabled),
  );
}
