import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoIcons;
import 'package:material_ui/material_ui.dart';

import '../ui/adaptive.dart';
import 'public_servers.dart';

/// Pick one of the bundled public iperf3 servers; returns it, or null.
Future<PublicServer?> pickPublicServer(
  BuildContext context, {
  Future<PublicServerList> Function() load = loadPublicServers,
}) => pushPage<PublicServer>(
  context,
  title: 'Public servers',
  builder: (_) => PublicServerPicker(load: load),
);

class PublicServerPicker extends StatefulWidget {
  const PublicServerPicker({super.key, this.load = loadPublicServers});

  final Future<PublicServerList> Function() load;

  @override
  State<PublicServerPicker> createState() => _PublicServerPickerState();
}

class _PublicServerPickerState extends State<PublicServerPicker> {
  late final Future<PublicServerList> _list = widget.load();
  final _query = TextEditingController();

  @override
  void initState() {
    super.initState();
    _query.addListener(() => setState(() {}));
  }

  @override
  void dispose() {
    _query.dispose();
    super.dispose();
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
                  for (final s in servers)
                    AdaptiveTile(
                      icon: const AdaptiveIcon(
                        Icons.dns_outlined,
                        CupertinoIcons.cloud,
                      ),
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
                      onTap: () => Navigator.of(context).pop(s),
                    ),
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
