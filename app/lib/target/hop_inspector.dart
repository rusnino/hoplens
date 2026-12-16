// A hop's details beside the list on a wide page (a tablet, a large
// window): who runs it and what to do with it, where a phone opens a sheet.
// docs/ux/screen-sizes.md, item 3.

import 'package:cupertino_ui/cupertino_ui.dart';
import 'package:material_ui/material_ui.dart';

import '../net/net_engine.dart';
import '../ui/adaptive.dart';
import '../ui/list_detail.dart' show EmptyPane;
import 'target_screen.dart';

/// The hop chosen in a list of hops.
typedef HopChoice = ({int? ttl, String ip, HopInfo? info, int paths});

/// For a screen that lists hops (Traceroute, Path monitor, Path MTU): a
/// tapped hop opens beside the list on a wide page ([besideShown]) and in a
/// sheet otherwise. The screen gives [hopSide] to its page's `side`.
mixin HopInspecting<T extends StatefulWidget> on State<T> {
  HopChoice? _chosen;

  NetEngine get inspectEngine;

  /// The details and actions of a hop: beside the list, or in a sheet.
  void inspectHop({
    int? ttl,
    required String ip,
    HopInfo? info,
    int paths = 1,
  }) {
    if (besideShown(context)) {
      setState(() => _chosen = (ttl: ttl, ip: ip, info: info, paths: paths));
      return;
    }
    showHopActions(
      context,
      engine: inspectEngine,
      ttl: ttl,
      ip: ip,
      info: info,
      paths: paths,
    );
  }

  /// The hop shown beside the list: its row is marked.
  bool inspected(int? ttl, String? ip) {
    final c = _chosen;
    return c != null && c.ttl == ttl && c.ip == ip && besideShown(context);
  }

  /// The panel beside the list; [info] gives the newest details of a hop
  /// (they arrive after the hop does).
  Widget hopSide({HopInfo? Function(String ip)? info}) {
    final c = _chosen;
    return HopSide(
      engine: inspectEngine,
      hop: c == null
          ? null
          : (
              ttl: c.ttl,
              ip: c.ip,
              info: info?.call(c.ip) ?? c.info,
              paths: c.paths,
            ),
    );
  }
}

/// A hop's details and actions, beside the list of hops; a hint until one
/// is chosen.
class HopSide extends StatelessWidget {
  const HopSide({super.key, required this.engine, required this.hop});

  final NetEngine engine;
  final HopChoice? hop;

  @override
  Widget build(BuildContext context) {
    final hop = this.hop;
    if (hop == null) {
      return const EmptyPane(
        icon: AdaptiveIcon(
          Icons.touch_app_outlined,
          CupertinoIcons.hand_point_left,
        ),
        text: 'Tap a hop to see who runs it and what you can do with it.',
      );
    }
    final actions = hopActions(context, engine: engine, ip: hop.ip);
    return ListView(
      padding: const EdgeInsets.fromLTRB(16, 12, 16, 16),
      children: [
        HopPreview(
          // Another hop: its own lookup.
          key: ValueKey(hop.ip),
          engine: engine,
          ttl: hop.ttl,
          ip: hop.ip,
          info: hop.info,
          paths: hop.paths,
          width: null,
        ),
        const SizedBox(height: 16),
        AdaptiveSection(
          header: 'This hop',
          children: [
            for (final a in actions)
              AdaptiveTile(
                icon: a.icon == null
                    ? null
                    : AdaptiveIcon(a.icon!, a.cupertinoIcon ?? a.icon!),
                title: a.label,
                onTap: a.onPressed,
              ),
          ],
        ),
      ],
    );
  }
}
