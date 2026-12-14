import 'dart:typed_data';

import '../src/rust/api/probe.dart' show MultipathHop, PathRouter;

/// A router (or a hop without any reply) in the graph of an "all paths"
/// trace.
class GraphNode {
  const GraphNode({
    required this.level,
    required this.index,
    required this.ttl,
    this.address,
    this.flows = 0,
    this.isTarget = false,
  });

  /// Index of the hop in the trace, and of the node in its hop.
  final int level;
  final int index;
  final int ttl;

  /// Null: no router answered at this hop ("*").
  final String? address;

  /// Flows whose probe this router answered.
  final int flows;
  final bool isTarget;
}

/// Flows that went through [from] and then [to]. [to] is usually on the
/// next hop; it is further down when the flows' probes in between were
/// lost at a hop where other routers answered.
class GraphLink {
  const GraphLink(this.from, this.to, this.flows);

  final GraphNode from;
  final GraphNode to;
  final int flows;
}

/// The load-balanced "diamonds" of an all-paths trace: each hop's routers,
/// linked through the flows they share. Flow ids are the same at every TTL,
/// so a flow answered by router A at hop 3 and by router B at hop 4 went
/// through A, then B.
class PathGraph {
  const PathGraph(this.levels, this.links);

  /// One list per hop, TTL 1 first: its routers in the order they first
  /// answered, or one node without address when none did.
  final List<List<GraphNode>> levels;
  final List<GraphLink> links;

  /// Some hop has several routers: there is a diamond to draw.
  bool get branches => levels.any((l) => l.length > 1);

  /// Most routers at one hop.
  int get width => levels.fold(0, (w, l) => l.length > w ? l.length : w);
}

/// Builds the graph from the hops of an all-paths trace.
///
/// A flow's node at a hop is the router that answered its probe there.
/// When the hop has only one node (one router, or none answering) every
/// flow passed it, probed there or not: the Multipath Detection Algorithm
/// sends 6 probes while one router answers and more only where more
/// routers appear, so the extra flows of a wide hop were never sent to its
/// single-router neighbours. A flow lost at a hop with several routers has
/// no node there; its link skips that hop.
PathGraph buildPathGraph(List<MultipathHop> hops) {
  final levels = <List<GraphNode>>[];
  final flowAt = <Map<int, int>>[]; // per level: flow → node index
  final allFlows = <int>{};
  for (final (level, h) in hops.indexed) {
    if (h.routers.isEmpty) {
      levels.add([GraphNode(level: level, index: 0, ttl: h.ttl)]);
      flowAt.add({});
      continue;
    }
    final nodes = <GraphNode>[];
    final at = <int, int>{};
    for (final (i, r) in h.routers.indexed) {
      nodes.add(
        GraphNode(
          level: level,
          index: i,
          ttl: h.ttl,
          address: r.address,
          flows: r.flows.length,
          isTarget: r.isTarget,
        ),
      );
      for (final f in r.flows) {
        at[f] = i;
        allFlows.add(f);
      }
    }
    levels.add(nodes);
    flowAt.add(at);
  }

  final counts = <(int, int, int, int), int>{};
  for (final f in allFlows) {
    (int, int)? prev;
    for (var level = 0; level < levels.length; level++) {
      final index = flowAt[level][f] ?? (levels[level].length == 1 ? 0 : null);
      if (index == null) continue;
      if (prev != null) {
        final key = (prev.$1, prev.$2, level, index);
        counts[key] = (counts[key] ?? 0) + 1;
      }
      prev = (level, index);
    }
  }
  final links = [
    for (final MapEntry(key: (fl, fi, tl, ti), value: n) in counts.entries)
      GraphLink(levels[fl][fi], levels[tl][ti], n),
  ];
  return PathGraph(levels, links);
}

/// What the graph shows, for screen readers: where the path splits, over
/// which routers, and where the paths meet again.
String describePathGraph(PathGraph g) {
  final parts = <String>['Path graph, ${g.levels.length} hops.'];
  var split = false;
  for (final level in g.levels) {
    final ttl = level.first.ttl;
    if (level.length > 1) {
      final routers = [
        for (final n in level)
          '${n.address}, ${n.flows} ${n.flows == 1 ? 'flow' : 'flows'}',
      ];
      parts.add('Hop $ttl: ${level.length} routers, ${routers.join('; ')}.');
      split = true;
    } else if (split && level.first.address != null) {
      parts.add('The paths meet again at hop $ttl, ${level.first.address}.');
      split = false;
    }
  }
  if (!g.branches) parts.add('One router at every hop: no load balancing.');
  return parts.join(' ');
}

/// The graph of an all-paths trace kept in History, from its JSON (`hops`
/// with `routers` and their `flows`); null for a single-path trace or one
/// without a load-balanced hop.
PathGraph? storedPathGraph(Map<String, Object?> json) {
  if (json['mode'] != 'all_paths') return null;
  final hops = [
    for (final h in (json['hops'] as List? ?? const []).cast<Map>())
      MultipathHop(
        ttl: (h['ttl'] as num).toInt(),
        routers: [
          for (final r in (h['routers'] as List? ?? const []).cast<Map>())
            PathRouter(
              address: r['address'] as String,
              flows: Uint16List.fromList([
                for (final f in r['flows'] as List? ?? const [])
                  (f as num).toInt(),
              ]),
              avgMs: (r['avg_ms'] as num?)?.toDouble() ?? 0,
              isTarget: r['target'] == true,
            ),
        ],
        sent: (h['sent'] as num?)?.toInt() ?? 0,
        lost: (h['lost'] as num?)?.toInt() ?? 0,
        isFinal: h['final'] == true,
      ),
  ];
  final g = buildPathGraph(hops);
  return g.branches ? g : null;
}
