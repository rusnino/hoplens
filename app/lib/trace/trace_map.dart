// The map of a trace (docs/trace-map.md): each hop drawn in the country
// its address is registered in, as a hint of where the path goes.

import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../ui/chart_semantics.dart';
import '../ui/adaptive.dart';
import 'geo.dart';

/// One TTL of a trace for the map: the addresses that answered.
typedef MapHop = ({int ttl, Iterable<String> addresses, bool target});

/// A country on the path and the hops placed in it.
class MapStop {
  MapStop(this.country);

  final GeoCountry country;
  final List<int> ttls = [];
  bool target = false;

  /// "4", "4–7", "2, 5–6".
  String get hops {
    final parts = <String>[];
    for (var i = 0; i < ttls.length; i++) {
      var j = i;
      while (j + 1 < ttls.length && ttls[j + 1] == ttls[j] + 1) {
        j++;
      }
      parts.add(i == j ? '${ttls[i]}' : '${ttls[i]}–${ttls[j]}');
      i = j;
    }
    return parts.join(', ');
  }
}

/// A trace placed on the map: its countries in the order the path first
/// reaches them, and the legs between countries of successive hops.
class TracePlaces {
  const TracePlaces(this.stops, this.legs);

  final List<MapStop> stops;
  final List<(MapStop, MapStop)> legs;

  /// "Hops 2–5 in Kazakhstan, hop 6 in Russia and hops 7–9 in Germany
  /// (the host)."
  String get description {
    final parts = [
      for (final s in stops)
        '${s.ttls.length == 1 ? 'hop' : 'hops'} ${s.hops} in '
            '${s.country.inSentence}${s.target ? ' (the host)' : ''}',
    ];
    final last = parts.removeLast();
    final all = parts.isEmpty ? last : '${parts.join(', ')} and $last';
    return '${all[0].toUpperCase()}${all.substring(1)}.';
  }
}

/// Places [hops] (in TTL order) with [geo]; hops on private or unknown
/// addresses are left out.
TracePlaces placeTrace(Geo geo, Iterable<MapHop> hops) {
  final stops = <String, MapStop>{};
  final legs = <(MapStop, MapStop)>[];
  var previous = <MapStop>{};
  for (final hop in hops) {
    final here = <MapStop>{};
    for (final ip in hop.addresses) {
      final c = geo.country(ip);
      if (c == null) continue;
      final stop = stops.putIfAbsent(c.code, () => MapStop(c));
      if (stop.ttls.lastOrNull != hop.ttl) stop.ttls.add(hop.ttl);
      if (hop.target) stop.target = true;
      here.add(stop);
    }
    if (here.isEmpty) continue;
    for (final from in previous) {
      for (final to in here) {
        if (from != to && !legs.any((l) => l.$1 == from && l.$2 == to)) {
          legs.add((from, to));
        }
      }
    }
    previous = here;
  }
  return TracePlaces(stops.values.toList(), legs);
}

/// The card below a trace's hops: the map, its countries and its sources.
class TraceMapCard extends StatelessWidget {
  const TraceMapCard({super.key, required this.geo, required this.places});

  final Geo geo;
  final TracePlaces places;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final small = theme.textTheme.bodySmall?.copyWith(
      color: theme.colorScheme.onSurfaceVariant,
    );
    return AdaptiveCard(
      child: Padding(
        padding: const EdgeInsets.all(12),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text('Map', style: theme.textTheme.titleSmall),
            const SizedBox(height: 8),
            ChartSemantics(
              label: 'Map of the trace. ${places.description}',
              // Half as tall as wide, at most 280 points (a tablet's pane).
              child: LayoutBuilder(
                builder: (context, box) => SizedBox(
                  height: math.min(box.maxWidth / 2, 280),
                  child: ClipRect(
                    child: CustomPaint(
                      painter: TraceMapPainter(
                        world: geo.world,
                        places: places,
                        land: theme.colorScheme.surfaceContainerHighest,
                        border: theme.colorScheme.outlineVariant,
                        path: theme.colorScheme.primary,
                        onPath: theme.colorScheme.onPrimary,
                        label: theme.colorScheme.onSurface,
                        halo: theme.colorScheme.surface,
                        textStyle: theme.textTheme.labelSmall,
                      ),
                    ),
                  ),
                ),
              ),
            ),
            const SizedBox(height: 8),
            Text(places.description, style: theme.textTheme.bodyMedium),
            const SizedBox(height: 4),
            Text(
              'Each hop is drawn in the country its address is registered '
              'in — often not where the router stands, so take it as a hint. '
              'Private addresses are left out. Countries: IP Geolocation by '
              'DB-IP (db-ip.com${geo.date == null ? '' : ', ${geo.date}'}); '
              'map: Natural Earth.',
              style: small,
            ),
          ],
        ),
      ),
    );
  }
}

/// Draws the countries, the trace's countries tinted, the legs between
/// them and a dot with the hop numbers in each, zoomed to the path.
class TraceMapPainter extends CustomPainter {
  TraceMapPainter({
    required this.world,
    required this.places,
    required this.land,
    required this.border,
    required this.path,
    required this.onPath,
    required this.label,
    required this.halo,
    this.textStyle,
  });

  final World world;
  final TracePlaces places;
  final Color land;
  final Color border;
  final Color path;
  final Color onPath;
  final Color label;
  final Color halo;
  final TextStyle? textStyle;

  static final _shapes = Expando<List<(String?, Path)>>();

  /// The world's shapes as paths in projected units (built once).
  List<(String?, Path)> _paths() =>
      _shapes[world] ??= [for (final s in world.shapes) (s.code, _shape(s))];

  static Path _shape(GeoShape s) {
    final p = Path()..fillType = PathFillType.evenOdd;
    for (final ring in s.rings) {
      for (var i = 0; i < ring.length; i += 2) {
        final (x, y) = naturalEarth(ring[i], ring[i + 1]);
        if (i == 0) {
          p.moveTo(x, y);
        } else {
          p.lineTo(x, y);
        }
      }
      p.close();
    }
    return p;
  }

  /// The view: the stops' box with a margin, at least 30° wide, fitted to
  /// the canvas; the whole world at most.
  (double scale, Offset origin) _view(Size size) {
    final points = [
      for (final s in places.stops) naturalEarth(s.country.lon, s.country.lat),
    ];
    var minX = points.map((p) => p.$1).reduce(math.min);
    var maxX = points.map((p) => p.$1).reduce(math.max);
    var minY = points.map((p) => p.$2).reduce(math.min);
    var maxY = points.map((p) => p.$2).reduce(math.max);
    const least = 0.5; // about 30° of longitude
    final aspect = size.width / size.height;
    var w = math.max(maxX - minX, least) * 1.3;
    var h = math.max(maxY - minY, least / aspect) * 1.4;
    if (w / h < aspect) {
      w = h * aspect;
    } else {
      h = w / aspect;
    }
    const worldW = 2 * 2.74, worldH = 2 * 1.43;
    if (w > worldW && h > worldH) {
      final s = math.min(w / worldW, h / worldH);
      w /= s;
      h /= s;
    }
    final cx = (minX + maxX) / 2, cy = (minY + maxY) / 2;
    final scale = size.width / w;
    return (scale, Offset(cx - w / 2, cy - h / 2));
  }

  @override
  void paint(Canvas canvas, Size size) {
    if (places.stops.isEmpty || size.isEmpty) return;
    final (scale, origin) = _view(size);
    Offset at(GeoCountry c) {
      final (x, y) = naturalEarth(c.lon, c.lat);
      return Offset((x - origin.dx) * scale, (y - origin.dy) * scale);
    }

    final visited = {for (final s in places.stops) s.country.code};
    canvas.save();
    canvas.scale(scale);
    canvas.translate(-origin.dx, -origin.dy);
    final fill = Paint()..color = land;
    final tint = Paint()..color = path.withValues(alpha: 0.22);
    final edge = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = 0.75 / scale
      ..color = border;
    for (final (code, shape) in _paths()) {
      canvas.drawPath(shape, visited.contains(code) ? tint : fill);
      canvas.drawPath(shape, edge);
    }
    canvas.restore();

    final line = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = 2
      ..strokeCap = StrokeCap.round
      ..color = path;
    for (final (from, to) in places.legs) {
      final a = at(from.country), b = at(to.country);
      final mid = (a + b) / 2;
      final d = b - a;
      final bend = Offset(-d.dy, d.dx) * 0.18;
      canvas.drawPath(
        Path()
          ..moveTo(a.dx, a.dy)
          ..quadraticBezierTo(mid.dx + bend.dx, mid.dy + bend.dy, b.dx, b.dy),
        line,
      );
    }

    final dots = [for (final s in places.stops) (s, at(s.country))];
    // Dots first, then each label where it covers no dot and no label.
    final taken = [
      for (final (_, p) in dots) Rect.fromCircle(center: p, radius: 7),
    ];
    final bounds = Offset.zero & size;
    for (final (s, p) in dots) {
      canvas.drawCircle(p, s.target ? 7 : 5.5, Paint()..color = halo);
      canvas.drawCircle(p, s.target ? 5.5 : 4, Paint()..color = path);
      if (s.target) canvas.drawCircle(p, 2, Paint()..color = onPath);
    }
    for (final (s, p) in dots) {
      final text = TextPainter(
        text: TextSpan(
          text: s.hops,
          style: (textStyle ?? const TextStyle(fontSize: 11)).copyWith(
            color: label,
            fontWeight: FontWeight.w600,
            shadows: [
              for (final o in const [
                Offset(1, 0),
                Offset(-1, 0),
                Offset(0, 1),
                Offset(0, -1),
              ])
                Shadow(color: halo, offset: o),
            ],
          ),
        ),
        textDirection: TextDirection.ltr,
      )..layout();
      final w = text.width, h = text.height;
      final candidates = [
        Offset(9, -h / 2), // right
        Offset(-w - 9, -h / 2), // left
        Offset(-w / 2, -h - 8), // above
        Offset(-w / 2, 8), // below
        Offset(7, -h - 4), // above right
        Offset(7, 4), // below right
        Offset(-w - 7, -h - 4), // above left
        Offset(-w - 7, 4), // below left
      ].map((o) => (p + o) & Size(w, h));
      final inside = candidates.where(
        (r) => bounds.contains(r.topLeft) && bounds.contains(r.bottomRight),
      );
      final free = inside.where((r) => !taken.any(r.overlaps));
      final rect = free.firstOrNull ?? inside.firstOrNull ?? candidates.first;
      taken.add(rect);
      text.paint(canvas, rect.topLeft);
    }
  }

  @override
  bool shouldRepaint(TraceMapPainter old) =>
      old.places != places ||
      old.world != world ||
      old.land != land ||
      old.path != path ||
      old.label != label;
}
