import '../net/figures.dart';
import '../share/report.dart';

/// How the later run's value differs from the earlier one.
enum Change {
  same,

  /// Lower latency or loss, more throughput.
  better,
  worse,

  /// Not better or worse, just different: another router, other settings.
  differs,

  /// Only in the earlier run: a device or port that is gone.
  gone,

  /// Only in the later run.
  added,
}

class CompareRow {
  const CompareRow(this.label, this.earlier, this.later, this.change);

  final String label;
  final String earlier;
  final String later;
  final Change change;
}

class CompareSection {
  const CompareSection(this.title, this.rows, {this.note});

  final String title;
  final List<CompareRow> rows;
  final String? note;
}

/// Two runs of one tool and target side by side, from what History keeps.
class Comparison {
  const Comparison({required this.headline, required this.sections});

  /// One sentence on what changed: "Same path, 6 ms slower to the target."
  final String headline;
  final List<CompareSection> sections;
}

/// Tools whose History entries can be compared.
const comparableTools = {
  'ping',
  'traceroute',
  'monitor',
  'bandwidth',
  'lan',
  'ports',
};

/// Compares [earlier] with [later], two reports of the same tool and target
/// ([Report.json] as each tool stores it). `null` for other tools.
Comparison? compareRuns(Report earlier, Report later) {
  if (earlier.tool != later.tool) return null;
  final a = earlier.json, b = later.json;
  return switch (earlier.tool) {
    'ping' => _ping(a, b),
    'traceroute' || 'monitor' => _path(earlier.tool, a, b),
    'bandwidth' => _bandwidth(a, b),
    'lan' => _lan(a, b),
    'ports' => _ports(a, b),
    _ => null,
  };
}

// Thresholds: below them a difference is noise, not a change. The same
// spirit as the path verdict (lib/net/path_verdict.dart): ICMP loss under
// one point and latency within 20 % or 2 ms are ordinary jitter.
const _lossPoints = 1.0;
const _msShare = 0.2;
const _msFloor = 2.0;
const _mbpsShare = 0.1;

double? _num(Object? v) => (v as num?)?.toDouble();

Change _lowerBetter(double? a, double? b, {bool loss = false}) {
  if (a == null || b == null) return a == b ? Change.same : Change.differs;
  final d = b - a;
  if (loss) {
    return d >= _lossPoints
        ? Change.worse
        : d <= -_lossPoints
        ? Change.better
        : Change.same;
  }
  final big = d.abs() >= _msFloor && d.abs() >= _msShare * a.abs();
  if (!big) return Change.same;
  return d > 0 ? Change.worse : Change.better;
}

Change _higherBetter(double? a, double? b) {
  if (a == null || b == null) return a == b ? Change.same : Change.differs;
  if ((b - a).abs() < _mbpsShare * a.abs()) return Change.same;
  return b > a ? Change.better : Change.worse;
}

CompareRow _ms(String label, Map a, Map b, String key) {
  final x = _num(a[key]), y = _num(b[key]);
  return CompareRow(label, msText(x), msText(y), _lowerBetter(x, y));
}

CompareRow _loss(String label, Map a, Map b, String key) {
  final x = _num(a[key]), y = _num(b[key]);
  return CompareRow(
    label,
    x == null ? '—' : lossText(x),
    y == null ? '—' : lossText(y),
    _lowerBetter(x, y, loss: true),
  );
}

/// "6 ms slower", "2.5% more loss" — the biggest change, for the headline.
String _delta(CompareRow? latency, CompareRow? loss) {
  final parts = <String>[];
  if (loss != null && loss.change != Change.same) {
    parts.add(loss.change == Change.worse ? 'more loss' : 'less loss');
  }
  if (latency != null &&
      (latency.change == Change.worse || latency.change == Change.better)) {
    parts.add(latency.change == Change.worse ? 'slower' : 'faster');
  }
  return parts.join(', ');
}

Comparison _ping(Map<String, Object?> a, Map<String, Object?> b) {
  final sa = (a['summary'] as Map?) ?? const {};
  final sb = (b['summary'] as Map?) ?? const {};
  final avg = _ms('Avg', sa, sb, 'avg_ms');
  final loss = _loss('Loss', sa, sb, 'loss_pct');
  final rows = [
    avg,
    loss,
    _ms('Jitter', sa, sb, 'jitter_ms'),
    _ms('p95', sa, sb, 'p95_ms'),
    _ms('Min', sa, sb, 'min_ms'),
    _ms('Max', sa, sb, 'max_ms'),
    CompareRow(
      'Sent',
      '${sa['sent'] ?? '—'}',
      '${sb['sent'] ?? '—'}',
      Change.same,
    ),
  ];
  final addr = CompareRow(
    'Address',
    '${a['address'] ?? '—'}',
    '${b['address'] ?? '—'}',
    a['address'] == b['address'] ? Change.same : Change.differs,
  );
  final delta = _delta(avg, loss);
  return Comparison(
    headline: delta.isEmpty
        ? 'No real change: within ordinary jitter.'
        : 'Later run: ${delta[0].toUpperCase()}${delta.substring(1)}.',
    sections: [
      CompareSection('Summary', rows),
      if (addr.change != Change.same) CompareSection('Target', [addr]),
    ],
  );
}

/// The routers answering at each TTL, as one cell: "a · b" for several.
Map<int, ({String routers, double? loss, double? avg, bool silent})> _hops(
  String tool,
  Map<String, Object?> json,
) {
  final out =
      <int, ({String routers, double? loss, double? avg, bool silent})>{};
  for (final h in (json['hops'] as List?) ?? const []) {
    final m = h as Map;
    final ttl = (m['ttl'] as num).toInt();
    final List<String> addresses;
    double? loss;
    double? avg;
    if (tool == 'monitor') {
      addresses = [if (m['address'] != null) '${m['address']}'];
      loss = _num(m['loss_pct']);
      avg = _num(m['avg_ms']);
    } else if (m['routers'] != null) {
      // All paths: every router seen at this TTL.
      final routers = (m['routers'] as List).cast<Map>();
      addresses = [for (final r in routers) '${r['address']}'];
      final sent = _num(m['sent']) ?? 0, lost = _num(m['lost']) ?? 0;
      loss = sent > 0 ? lost / sent * 100 : null;
      final ms = routers.map((r) => _num(r['avg_ms'])).whereType<double>();
      avg = ms.isEmpty ? null : ms.reduce((x, y) => x + y) / ms.length;
    } else {
      addresses = [
        for (final r in (m['responders'] as List?) ?? const [])
          '${(r as Map)['address']}',
      ];
      loss = _num(m['loss_pct']);
      avg = _num(m['avg_ms']);
    }
    final sorted = addresses.toSet().toList()..sort();
    out[ttl] = (
      routers: sorted.isEmpty ? '*' : sorted.join(' · '),
      loss: loss,
      avg: avg,
      silent: sorted.isEmpty,
    );
  }
  return out;
}

Comparison _path(String tool, Map<String, Object?> a, Map<String, Object?> b) {
  final ha = _hops(tool, a), hb = _hops(tool, b);
  final ttls = {...ha.keys, ...hb.keys}.toList()..sort();
  int? firstChange;
  final route = <CompareRow>[];
  for (final t in ttls) {
    final x = ha[t], y = hb[t];
    final Change c;
    if (x == null) {
      c = Change.added;
    } else if (y == null) {
      c = Change.gone;
    } else if (x.silent || y.silent || x.routers == y.routers) {
      // A silent hop says nothing about the route: not a change.
      c = Change.same;
    } else {
      c = Change.differs;
    }
    if (c != Change.same) firstChange ??= t;
    route.add(CompareRow('Hop $t', x?.routers ?? '—', y?.routers ?? '—', c));
  }
  // The target is the last hop of each run.
  final ta = ttls.where(ha.containsKey).lastOrNull;
  final tb = ttls.where(hb.containsKey).lastOrNull;
  final xa = ta == null ? null : ha[ta], xb = tb == null ? null : hb[tb];
  final avg = CompareRow(
    'Avg',
    msText(xa?.avg),
    msText(xb?.avg),
    _lowerBetter(xa?.avg, xb?.avg),
  );
  final loss = CompareRow(
    'Loss',
    xa?.loss == null ? '—' : lossText(xa!.loss!),
    xb?.loss == null ? '—' : lossText(xb!.loss!),
    _lowerBetter(xa?.loss, xb?.loss, loss: true),
  );
  final hopsRow = CompareRow(
    'Hops',
    ta == null ? '—' : '$ta',
    tb == null ? '—' : '$tb',
    ta == tb ? Change.same : Change.differs,
  );
  final delta = _delta(avg, loss);
  final path = firstChange == null
      ? 'Same path'
      : 'The path changed at hop $firstChange';
  return Comparison(
    headline: delta.isEmpty
        ? '$path; the target answers as before.'
        : '$path; to the target: $delta.',
    sections: [
      CompareSection('Target', [avg, loss, hopsRow]),
      CompareSection(
        'Route',
        route,
        note:
            'A silent hop (*) is not counted as a change: it only means '
            'that router did not answer.',
      ),
    ],
  );
}

Comparison _bandwidth(Map<String, Object?> a, Map<String, Object?> b) {
  final ra = (a['result'] as Map?) ?? const {};
  final rb = (b['result'] as Map?) ?? const {};
  CompareRow mbps(String label, String key) {
    final x = _num(ra[key]), y = _num(rb[key]);
    return CompareRow(
      label,
      x == null ? '—' : mbpsText(x),
      y == null ? '—' : mbpsText(y),
      _higherBetter(x, y),
    );
  }

  CompareRow setting(String label, String key) => CompareRow(
    label,
    '${a[key] ?? '—'}',
    '${b[key] ?? '—'}',
    '${a[key]}' == '${b[key]}' ? Change.same : Change.differs,
  );

  final speed = mbps('Throughput', 'mbps');
  final settings = [
    setting('Server', 'server'),
    setting('Protocol', 'protocol'),
    setting('Direction', 'direction'),
    setting('Streams', 'streams'),
  ];
  final retrans = CompareRow(
    'Retransmits',
    '${ra['retransmits'] ?? '—'}',
    '${rb['retransmits'] ?? '—'}',
    _lowerBetter(_num(ra['retransmits']), _num(rb['retransmits'])),
  );
  final same = settings.every((r) => r.change == Change.same);
  return Comparison(
    headline: [
      switch (speed.change) {
        Change.better => 'The later test is faster.',
        Change.worse => 'The later test is slower.',
        _ => 'About the same throughput.',
      },
      if (!same) 'The tests differ in their settings.',
    ].join(' '),
    sections: [
      CompareSection('Result', [
        speed,
        if (ra['download_mbps'] != null || rb['download_mbps'] != null)
          mbps('Download', 'download_mbps'),
        if (ra['upload_mbps'] != null || rb['upload_mbps'] != null)
          mbps('Upload', 'upload_mbps'),
        _ms('RTT', ra, rb, 'rtt_ms'),
        if (ra['retransmits'] != null || rb['retransmits'] != null) retrans,
        if (ra['udp_loss_pct'] != null || rb['udp_loss_pct'] != null)
          _loss('UDP loss', ra, rb, 'udp_loss_pct'),
        if (ra['udp_jitter_ms'] != null || rb['udp_jitter_ms'] != null)
          _ms('UDP jitter', ra, rb, 'udp_jitter_ms'),
      ]),
      CompareSection('Test', settings),
    ],
  );
}

/// Items only in one run, then the count: devices in a LAN scan, open
/// ports in a port scan.
Comparison _sets({
  required String noun,
  required Map<String, String> a,
  required Map<String, String> b,
  required String countLabel,
}) {
  final keys = {...a.keys, ...b.keys}.toList()..sort(_natural);
  final rows = [
    for (final k in keys)
      if (!a.containsKey(k))
        CompareRow(k, '—', b[k]!, Change.added)
      else if (!b.containsKey(k))
        CompareRow(k, a[k]!, '—', Change.gone),
  ];
  final added = rows.where((r) => r.change == Change.added).length;
  final gone = rows.length - added;
  return Comparison(
    headline: rows.isEmpty
        ? 'The same ${noun}s.'
        : '$countLabel: ${[if (added > 0) '$added new', if (gone > 0) '$gone gone'].join(', ')}.',
    sections: [
      CompareSection('Count', [
        CompareRow(
          countLabel,
          '${a.length}',
          '${b.length}',
          a.length == b.length ? Change.same : Change.differs,
        ),
      ]),
      if (rows.isNotEmpty) CompareSection('Changed', rows),
    ],
  );
}

Comparison _lan(Map<String, Object?> a, Map<String, Object?> b) {
  Map<String, String> devices(Map<String, Object?> j) => {
    for (final h in (j['hosts'] as List?) ?? const [])
      '${(h as Map)['address']}':
          [h['name'], h['hint']].whereType<String>().firstOrNull ?? 'device',
  };
  return _sets(
    noun: 'device',
    a: devices(a),
    b: devices(b),
    countLabel: 'Devices',
  );
}

Comparison _ports(Map<String, Object?> a, Map<String, Object?> b) {
  Map<String, String> open(Map<String, Object?> j) => {
    for (final p in (j['open'] as List?) ?? const [])
      '${(p as Map)['port']}': '${p['service'] ?? 'open'}',
  };
  return _sets(noun: 'open port', a: open(a), b: open(b), countLabel: 'Open');
}

/// "10.0.0.9" before "10.0.0.10", "80" before "443".
int _natural(String x, String y) {
  final px = x.split(RegExp(r'[.:]')), py = y.split(RegExp(r'[.:]'));
  for (var i = 0; i < px.length && i < py.length; i++) {
    final nx = int.tryParse(px[i]), ny = int.tryParse(py[i]);
    final c = nx != null && ny != null ? nx - ny : px[i].compareTo(py[i]);
    if (c != 0) return c;
  }
  return px.length - py.length;
}

/// The word for [c] in a shared comparison (and for screen readers on the
/// Compare screen): empty when nothing changed.
String changeWord(Change c) => switch (c) {
  Change.same => '',
  Change.better => 'better',
  Change.worse => 'worse',
  Change.differs => 'changed',
  Change.added => 'new',
  Change.gone => 'gone',
};

/// [c] as a report to share: the headline and both runs (time, network) as
/// facts, every section as a group of rows with a change word (text and
/// image carry no colour), the section notes at the end. JSON: format
/// `hoplens-compare/1`, with each run's own JSON as it was shared.
Report comparisonReport(
  Report earlier,
  Report later,
  Comparison c, {
  required String appVersion,
  DateTime? time,
}) {
  String run(Report r) => [timeText(r.time), ?r.network?.long].join(' · ');
  final rows = <List<String>>[];
  final headings = <int>{};
  for (final s in c.sections) {
    headings.add(rows.length);
    rows.add([s.title, '', '', '']);
    for (final r in s.rows) {
      rows.add([r.label, r.earlier, r.later, changeWord(r.change)]);
    }
  }
  Map<String, Object?> side(Report r) => {
    'time': isoTime(r.time),
    'network': ?r.network?.toJson(),
    'version': r.appVersion,
    'result': r.json,
  };
  return Report(
    tool: 'compare',
    title: '${earlier.title} comparison',
    target: earlier.target,
    appVersion: appVersion,
    time: time,
    facts: [
      ('Earlier', run(earlier)),
      ('Later', run(later)),
      ('Result', c.headline),
    ],
    table: ReportTable(
      columns: const [
        ReportColumn(''),
        ReportColumn('Earlier', wide: true),
        ReportColumn('Later', wide: true),
        ReportColumn(''),
      ],
      rows: rows,
      headings: headings,
    ),
    // A route compare can be long; the image keeps more rows than a list.
    imageRows: 60,
    notes: [
      for (final s in c.sections)
        if (s.note != null) '${s.title}: ${s.note}',
    ],
    json: {
      'format': 'hoplens-compare/1',
      'compared_tool': earlier.tool,
      'headline': c.headline,
      'earlier': side(earlier),
      'later': side(later),
      'sections': [
        for (final s in c.sections)
          {
            'title': s.title,
            'note': ?s.note,
            'rows': [
              for (final r in s.rows)
                {
                  'label': r.label,
                  'earlier': r.earlier,
                  'later': r.later,
                  'change': r.change.name,
                },
            ],
          },
      ],
    },
  );
}
