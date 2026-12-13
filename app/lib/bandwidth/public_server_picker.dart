import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoIcons;
import 'package:material_ui/material_ui.dart';

import '../net/net_engine.dart';
import '../ui/adaptive.dart';
import 'public_servers.dart';

/// Pick one of the bundled public iperf3 servers; returns it, or null.
Future<PublicServer?> pickPublicServer(
  BuildContext context, {
  required NetEngine engine,
  Future<PublicServerList> Function() load = loadPublicServers,
}) => pushPage<PublicServer>(
  context,
  title: 'Public servers',
  builder: (_) => PublicServerPicker(engine: engine, load: load),
);

class PublicServerPicker extends StatefulWidget {
  const PublicServerPicker({
    super.key,
    required this.engine,
    this.load = loadPublicServers,
  });

  final NetEngine engine;
  final Future<PublicServerList> Function() load;

  @override
  State<PublicServerPicker> createState() => _PublicServerPickerState();
}

class _PublicServerPickerState extends State<PublicServerPicker> {
  late final Future<PublicServerList> _list = widget.load();
  final _query = TextEditingController();

  /// Ping round-trip times of the servers that answered.
  final Map<PublicServer, double> _rtt = {};
  bool _measuring = false;
  int _measured = 0;
  int _run = 0;

  static const _parallel = 12;
  static const _shown = 5;

  @override
  void initState() {
    super.initState();
    _query.addListener(() => setState(() {}));
  }

  @override
  void dispose() {
    _run++;
    _query.dispose();
    super.dispose();
  }

  /// One ping to every server, a few at a time; the fastest come first.
  Future<void> _findNearest(List<PublicServer> servers) async {
    final run = ++_run;
    setState(() {
      _measuring = true;
      _measured = 0;
      _rtt.clear();
    });
    var next = 0;
    Future<void> worker() async {
      while (mounted && run == _run && next < servers.length) {
        final i = next++;
        final server = servers[i];
        double? ms;
        try {
          final ip = await widget.engine.resolve(server.host);
          final r = await widget.engine.ping(ip, seq: 0xa000 + i);
          if (r.kind == ProbeKind.echoReply) ms = r.rttMs;
        } catch (_) {
          // Unknown name, no route: not a candidate.
        }
        if (!mounted || run != _run) return;
        setState(() {
          _measured++;
          if (ms != null) _rtt[server] = ms;
        });
      }
    }

    await Future.wait([for (var w = 0; w < _parallel; w++) worker()]);
    if (mounted && run == _run) setState(() => _measuring = false);
  }

  Widget _tile(PublicServer s, {String? latency}) => AdaptiveTile(
    icon: const AdaptiveIcon(Icons.dns_outlined, CupertinoIcons.cloud),
    title: [
      '${s.flag} ${s.city}',
      if (s.provider.isNotEmpty) s.provider,
    ].join(' · '),
    subtitle: [
      '${s.host}:${s.portLabel}',
      if (s.speed != null) s.speed!,
      if (s.udp) 'UDP',
      if (s.ipv6) 'IPv6',
      if (!s.reverse) 'upload only',
    ].join(' · '),
    trailing: latency == null
        ? null
        : Text(
            latency,
            style: const TextStyle(
              fontFeatures: [FontFeature.tabularFigures()],
            ),
          ),
    onTap: () => Navigator.of(context).pop(s),
  );

  List<Widget> _nearest(PublicServerList list) {
    final fastest =
        (_rtt.entries.toList()..sort((a, b) => a.value.compareTo(b.value)))
            .take(_shown);
    final total = list.servers.length;
    return [
      AdaptiveSection(
        header: 'Nearest',
        footer: _measuring
            ? 'Pinging $_measured of $total servers…'
            : _rtt.isEmpty && _measured == 0
            ? 'One ping to each listed server, to rank them by round-trip '
                  'time from here.'
            : '${_rtt.length} of $total servers answered the ping. Servers '
                  'that drop pings can still be fast: search for them.',
        children: [
          for (final e in fastest)
            _tile(e.key, latency: '${e.value.toStringAsFixed(0)} ms'),
          if (!_measuring)
            AdaptiveTile(
              icon: const AdaptiveIcon(Icons.speed, CupertinoIcons.speedometer),
              title: _measured == 0 ? 'Find the nearest' : 'Measure again',
              onTap: () => _findNearest(list.servers),
            )
          else
            const AdaptiveTile(
              title: 'Measuring…',
              trailing: AdaptiveSpinner(),
            ),
        ],
      ),
    ];
  }

  String? _latency(PublicServer s) {
    final ms = _rtt[s];
    return ms == null ? null : '${ms.toStringAsFixed(0)} ms';
  }

  @override
  Widget build(BuildContext context) => FutureBuilder(
    future: _list,
    builder: (context, snapshot) {
      final list = snapshot.data;
      final groups = list?.byContinent(_query.text) ?? const {};
      return AdaptivePage(
        title: 'Public servers',
        children: [
          AdaptiveTextField(
            controller: _query,
            label: 'Search city, country or provider',
            textInputAction: TextInputAction.search,
          ),
          const SizedBox(height: 8),
          if (snapshot.hasError)
            const Text('The server list could not be loaded.')
          else if (list == null)
            const Padding(
              padding: EdgeInsets.all(32),
              child: Center(child: AdaptiveSpinner()),
            )
          else ...[
            Text(
              'Run by their providers. Each one tests one client at a time; '
              'HopLens tries the server\'s other ports while one is busy. '
              'A test moves a lot of data — on mobile data it counts '
              'against your plan.',
              style: Theme.of(context).textTheme.bodySmall?.copyWith(
                color: Theme.of(context).colorScheme.onSurfaceVariant,
              ),
            ),
            const SizedBox(height: 8),
            if (_query.text.trim().isEmpty) ..._nearest(list),
            if (groups.isEmpty)
              Padding(
                padding: const EdgeInsets.symmetric(vertical: 24),
                child: Text('No server matches "${_query.text.trim()}".'),
              ),
            for (final MapEntry(key: continent, value: servers)
                in groups.entries)
              AdaptiveSection(
                header: '$continent (${servers.length})',
                children: [
                  for (final s in servers) _tile(s, latency: _latency(s)),
                ],
              ),
            Padding(
              padding: const EdgeInsets.only(top: 8, bottom: 24),
              child: Text(
                'From the Public iPerf3 Serverlist (iperf3serverlist.net, '
                'MIT License): servers are checked every 15 minutes and '
                'removed below 90 % uptime. Snapshot of ${list.fetched}, '
                '${list.servers.length} servers; updated with the app.',
                style: Theme.of(context).textTheme.bodySmall?.copyWith(
                  color: Theme.of(context).colorScheme.onSurfaceVariant,
                ),
              ),
            ),
          ],
        ],
      );
    },
  );
}
