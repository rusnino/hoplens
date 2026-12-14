import 'package:cupertino_ui/cupertino_ui.dart';
import 'package:material_ui/material_ui.dart';

import '../ui/adaptive.dart';
import 'saved_targets.dart';

/// Edit favourites: drag to reorder, tap to rename, remove. Changes apply
/// at once, like a settings list (no Save step to forget). Screen readers
/// get Move up / Move down on each row from [ReorderableListView].
class FavouritesScreen extends StatelessWidget {
  const FavouritesScreen({super.key});

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: SavedTargets.instance,
    builder: (context, _) {
      final favourites = SavedTargets.instance.favourites;
      final secondary = isApple(context)
          ? CupertinoColors.secondaryLabel.resolveFrom(context)
          : Theme.of(context).colorScheme.onSurfaceVariant;
      final note = isApple(context)
          ? const TextStyle(fontSize: 13)
          : Theme.of(context).textTheme.bodySmall;
      return AdaptivePage(
        title: 'Favourites',
        children: [
          if (favourites.isEmpty)
            Padding(
              padding: const EdgeInsets.symmetric(vertical: 24),
              child: Text(
                'No favourites. Tap ☆ next to a recent target on Overview '
                'to keep it here.',
                textAlign: TextAlign.center,
                style: TextStyle(color: secondary),
              ),
            )
          else ...[
            _FavouriteList(targets: favourites),
            Padding(
              padding: const EdgeInsets.fromLTRB(4, 8, 4, 0),
              child: Text(
                'Drag a row by its handle to change the order on Overview. '
                'Tap a favourite to name it; names stay on this phone.',
                style: note?.copyWith(color: secondary),
              ),
            ),
          ],
        ],
      );
    },
  );
}

/// Asks for a favourite's name; an empty one shows the target again.
Future<void> renameFavourite(BuildContext context, String target) async {
  final saved = SavedTargets.instance;
  final name = await showTextPrompt(
    context,
    title: 'Name this favourite',
    message:
        'Shown on Overview instead of $target. Leave empty to show the '
        'address.',
    initial: saved.nameOf(target) ?? '',
    placeholder: target,
    maxLength: SavedTargets.maxName,
    destructive: (
      label: 'Remove from favourites',
      onPressed: () => saved.toggleFavourite(target),
    ),
  );
  if (name != null) await saved.rename(target, name);
}

class _FavouriteList extends StatelessWidget {
  const _FavouriteList({required this.targets});

  final List<String> targets;

  @override
  Widget build(BuildContext context) {
    final apple = isApple(context);
    final list = ReorderableListView.builder(
      shrinkWrap: true,
      physics: const NeverScrollableScrollPhysics(),
      buildDefaultDragHandles: false,
      padding: EdgeInsets.zero,
      itemCount: targets.length,
      onReorderItem: SavedTargets.instance.moveFavourite,
      proxyDecorator: (child, _, animation) =>
          _Lifted(animation: animation, apple: apple, child: child),
      itemBuilder: (context, i) => _FavouriteRow(
        key: ValueKey(targets[i]),
        index: i,
        target: targets[i],
        last: i == targets.length - 1,
      ),
    );
    if (apple) {
      return ClipRRect(
        borderRadius: BorderRadius.circular(10),
        child: ColoredBox(
          color: CupertinoColors.secondarySystemGroupedBackground.resolveFrom(
            context,
          ),
          child: list,
        ),
      );
    }
    return Card.filled(
      margin: EdgeInsets.zero,
      clipBehavior: Clip.antiAlias,
      color: Theme.of(context).colorScheme.surfaceContainerLow,
      child: list,
    );
  }
}

/// The row being dragged: raised a little above the list.
class _Lifted extends StatelessWidget {
  const _Lifted({
    required this.animation,
    required this.apple,
    required this.child,
  });

  final Animation<double> animation;
  final bool apple;
  final Widget child;

  @override
  Widget build(BuildContext context) => AnimatedBuilder(
    animation: animation,
    builder: (context, child) => Material(
      elevation: 6 * Curves.easeOut.transform(animation.value),
      color: apple
          ? CupertinoColors.secondarySystemGroupedBackground.resolveFrom(
              context,
            )
          : Theme.of(context).colorScheme.surfaceContainerHigh,
      borderRadius: BorderRadius.circular(apple ? 10 : 12),
      child: child,
    ),
    child: child,
  );
}

class _FavouriteRow extends StatelessWidget {
  const _FavouriteRow({
    super.key,
    required this.index,
    required this.target,
    required this.last,
  });

  final int index;
  final String target;
  final bool last;

  @override
  Widget build(BuildContext context) {
    final saved = SavedTargets.instance;
    final name = saved.nameOf(target);
    final label = name ?? target;
    final apple = isApple(context);
    final handle = ReorderableDragStartListener(
      index: index,
      child: ExcludeSemantics(
        child: SizedBox(
          width: 48,
          height: 48,
          child: Icon(
            apple ? CupertinoIcons.line_horizontal_3 : Icons.drag_handle,
            color: apple
                ? CupertinoColors.tertiaryLabel.resolveFrom(context)
                : Theme.of(context).colorScheme.onSurfaceVariant,
          ),
        ),
      ),
    );
    final remove = 'Remove $label from favourites';

    if (!apple) {
      return Semantics(
        onTapHint: 'rename',
        child: ListTile(
          title: Text(label),
          subtitle: name == null ? null : Text(target),
          onTap: () => renameFavourite(context, target),
          contentPadding: const EdgeInsets.only(left: 16, right: 4),
          trailing: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              IconButton(
                tooltip: remove,
                icon: const Icon(Icons.remove_circle_outline),
                onPressed: () => saved.toggleFavourite(target),
              ),
              handle,
            ],
          ),
        ),
      );
    }

    // iOS edit-mode row: red minus, the name, the reorder grip; a hairline
    // between rows, inset past the minus like Settings. For VoiceOver the
    // row is one element: its name, tap to rename, and Move up / Move down
    // from the list. The minus stays out of it (a second element would
    // split the row and strand the moves on an unlabelled parent); the
    // rename dialog offers Remove instead.
    final secondary = CupertinoColors.secondaryLabel.resolveFrom(context);
    final row = Row(
      children: [
        ExcludeSemantics(
          child: CupertinoButton(
            padding: EdgeInsets.zero,
            minimumSize: const Size(44, 44),
            onPressed: () => saved.toggleFavourite(target),
            child: Icon(
              CupertinoIcons.minus_circle_fill,
              color: CupertinoColors.systemRed.resolveFrom(context),
            ),
          ),
        ),
        const SizedBox(width: 4),
        Expanded(
          child: DecoratedBox(
            decoration: BoxDecoration(
              border: last
                  ? null
                  : Border(
                      bottom: BorderSide(
                        color: CupertinoColors.separator.resolveFrom(context),
                        width: 0.5,
                      ),
                    ),
            ),
            child: Row(
              children: [
                Expanded(
                  child: Semantics(
                    button: true,
                    onTapHint: 'rename',
                    child: GestureDetector(
                      behavior: HitTestBehavior.opaque,
                      onTap: () => renameFavourite(context, target),
                      child: Padding(
                        padding: const EdgeInsets.symmetric(vertical: 11),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(label),
                            if (name != null)
                              Text(
                                target,
                                style: TextStyle(
                                  fontSize: 15,
                                  color: secondary,
                                ),
                              ),
                          ],
                        ),
                      ),
                    ),
                  ),
                ),
                handle,
              ],
            ),
          ),
        ),
      ],
    );
    return Padding(
      padding: const EdgeInsets.only(left: 8),
      child: DefaultTextStyle(
        // The list text style of the Cupertino theme (font, size, colour).
        style: CupertinoTheme.of(context).textTheme.textStyle,
        child: row,
      ),
    );
  }
}
