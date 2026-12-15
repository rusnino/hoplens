import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoIcons;
import 'package:material_ui/material_ui.dart';

import '../net/net_engine.dart';
import '../net/network_verdict.dart';
import '../net/path_verdict.dart';
import '../target/target_screen.dart';
import '../ui/numbers.dart';
import '../ui/adaptive.dart';
import '../ui/verdict_card.dart';

/// A verdict on the connection (NAT, CGNAT, IPv6), public IPv4/IPv6 with
/// ASN, the first-hop router and local interfaces.
class NetworkInfoScreen extends StatefulWidget {
  const NetworkInfoScreen({super.key, required this.engine});

  final NetEngine engine;

  @override
  State<NetworkInfoScreen> createState() => _NetworkInfoScreenState();
}

/// A value that is loading, loaded, or failed.
class _Load<T> {
  const _Load.loading() : data = null, error = null, loading = true;
  const _Load.data(this.data) : error = null, loading = false;
  const _Load.error(this.error) : data = null, loading = false;

  final T? data;
  final String? error;
  final bool loading;
}

/// The router, and the address of the hop past it (for the NAT verdict).
typedef _FirstHop = ({TraceHop hop, HopInfo? info, String? next});

class _NetworkInfoScreenState extends State<NetworkInfoScreen> {
  _Load<PublicIp> _v4 = const _Load.loading();
  _Load<PublicIp> _v6 = const _Load.loading();
  _Load<_FirstHop> _hop = const _Load.loading();
  _Load<List<NetInterface>> _ifaces = const _Load.loading();
  int _run = 0;

  @override
  void initState() {
    super.initState();
    _refresh();
  }

  @override
  void dispose() {
    _run++;
    super.dispose();
  }

  /// Loads everything again; completes when all of it has answered (pull
  /// to refresh waits for that).
  Future<void> _refresh() async {
    final run = ++_run;
    setState(() {
      _v4 = const _Load.loading();
      _v6 = const _Load.loading();
      _hop = const _Load.loading();
      _ifaces = const _Load.loading();
    });

    Future<void> track<T>(Future<T> f, void Function(_Load<T>) set) => f
        .then(
          (v) => _Load<T>.data(v),
          onError: (Object e) => _Load<T>.error(errorText(e)),
        )
        .then((v) {
          if (mounted && run == _run) setState(() => set(v));
        });

    final e = widget.engine;
    await Future.wait([
      track(e.publicIp(ipv6: false), (v) => _v4 = v),
      track(e.publicIp(ipv6: true), (v) => _v6 = v),
      track(e.interfaces(), (v) => _ifaces = v),
      track(_firstHop(), (v) => _hop = v),
    ]);
    if (!mounted || run != _run) return;
    final v = _judge();
    verdictHaptic(context, [v.ipv4.severity, v.ipv6.severity]);
  }

  ({PathVerdict ipv4, PathVerdict ipv6}) _judge() => judgeNetwork(
    v4: _v4.data,
    v6: _v6.data,
    interfaces: _ifaces.data ?? const [],
    hop1: _hop.data?.hop.responders.firstOrNull,
    hop2: _hop.data?.next,
  );

  Future<_FirstHop> _firstHop() async {
    final e = widget.engine;
    final hop = await probeFirstHop(e);
    final ip = hop.responders.firstOrNull;
    // TTL 2 over IPv4: a carrier NAT address there means CGNAT behind the
    // router. Only when the router answered over IPv4.
    final next = ip != null && !ip.contains(':')
        ? e
              .traceHop('1.1.1.1', ttl: 2, firstSeq: 0xf010)
              .then<String?>(
                (h) => h.responders.firstOrNull,
                onError: (Object _) => null,
              )
        : Future<String?>.value();
    final info = ip == null ? null : await e.hopInfo(ip);
    return (hop: hop, info: info, next: await next);
  }

  /// Both verdicts once everything they rest on has loaded.
  List<Widget> _verdict() {
    final loads = [_v4.loading, _v6.loading, _hop.loading, _ifaces.loading];
    if (loads.any((l) => l)) return const [_Spinner()];
    final v = _judge();
    return [VerdictCard(v.ipv4), VerdictCard(v.ipv6)];
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return AdaptivePage(
      title: 'Network info',
      onRefresh: _refresh,
      actions: [
        AdaptiveAction(
          label: 'Refresh',
          icon: Icons.refresh,
          cupertinoIcon: CupertinoIcons.arrow_clockwise,
          onPressed: _refresh,
        ),
      ],
      children: [
        const _Header('Connection'),
        ..._verdict(),
        const _Header('Public address'),
        _PublicIpTile(label: 'IPv4', load: _v4),
        _PublicIpTile(label: 'IPv6', load: _v6),
        const _Header('First hop'),
        _FirstHopTile(load: _hop, engine: widget.engine),
        const _Header('Interfaces'),
        ..._interfaces(theme),
        const SizedBox(height: 16),
        Text(
          'The public address is detected over DNS (Google, OpenDNS). '
          'The first hop is found with a TTL 1 probe, the hop past it with '
          'TTL 2; NAT is judged from those and the interfaces.',
          style: theme.textTheme.bodySmall?.copyWith(
            color: theme.colorScheme.onSurfaceVariant,
          ),
        ),
      ],
    );
  }

  List<Widget> _interfaces(ThemeData theme) {
    final l = _ifaces;
    if (l.loading) return const [_Spinner()];
    if (l.error != null) return [_ErrorText(l.error!)];
    final list = l.data!;
    if (list.isEmpty) return [const Text('No interfaces with an IP address')];
    return [for (final i in list) _InterfaceCard(iface: i)];
  }
}

class _Header extends StatelessWidget {
  const _Header(this.text);

  final String text;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Padding(
      padding: const EdgeInsets.fromLTRB(4, 16, 4, 8),
      child: Text(
        text,
        style: theme.textTheme.titleSmall?.copyWith(
          color: theme.colorScheme.primary,
        ),
      ),
    );
  }
}

class _Spinner extends StatelessWidget {
  const _Spinner();

  @override
  Widget build(BuildContext context) => const Padding(
    padding: EdgeInsets.all(12),
    child: Center(child: AdaptiveSpinner(size: 20)),
  );
}

class _ErrorText extends StatelessWidget {
  const _ErrorText(this.text);

  final String text;

  @override
  Widget build(BuildContext context) =>
      Text(text, style: TextStyle(color: Theme.of(context).colorScheme.error));
}

class _ScopeChip extends StatelessWidget {
  const _ScopeChip(this.scope);

  final String scope;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final (bg, fg) = switch (scope) {
      'global' => (scheme.primaryContainer, scheme.onPrimaryContainer),
      'carrier NAT' => (scheme.tertiaryContainer, scheme.onTertiaryContainer),
      _ => (scheme.surfaceContainerHighest, scheme.onSurfaceVariant),
    };
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
      decoration: BoxDecoration(
        color: bg,
        borderRadius: BorderRadius.circular(6),
      ),
      child: Text(
        scope,
        style: Theme.of(context).textTheme.labelSmall?.copyWith(color: fg),
      ),
    );
  }
}

class _PublicIpTile extends StatelessWidget {
  const _PublicIpTile({required this.label, required this.load});

  final String label;
  final _Load<PublicIp> load;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final p = load.data;
    final asn = p?.asn;

    return AdaptiveCard(
      margin: const EdgeInsets.only(bottom: 8),
      child: Padding(
        padding: const EdgeInsets.fromLTRB(16, 12, 8, 12),
        child: Row(
          children: [
            SizedBox(
              width: 44,
              child: Text(label, style: theme.textTheme.labelLarge),
            ),
            Expanded(
              child: load.loading
                  ? const Align(
                      alignment: Alignment.centerLeft,
                      child: AdaptiveSpinner(),
                    )
                  : p == null
                  ? Text(
                      load.error ?? 'unavailable',
                      style: theme.textTheme.bodyMedium?.copyWith(
                        color: scheme.onSurfaceVariant,
                      ),
                    )
                  : Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        SelectableText(p.ip, style: theme.textTheme.bodyLarge),
                        if (asn != null)
                          Text(
                            [
                              'AS${asn.asn}',
                              if (asn.asName != null) asn.asName!,
                            ].join(' · '),
                            style: theme.textTheme.bodySmall?.copyWith(
                              color: scheme.secondary,
                            ),
                          ),
                        if (asn != null)
                          Text(
                            '${asn.prefix} · ${asn.country}',
                            style: theme.textTheme.bodySmall,
                          ),
                      ],
                    ),
            ),
            if (p != null)
              IconButton(
                icon: const Icon(Icons.copy, size: 18),
                tooltip: 'Copy',
                onPressed: () => copyWithNotice(context, p.ip),
              ),
          ],
        ),
      ),
    );
  }
}

class _FirstHopTile extends StatelessWidget {
  const _FirstHopTile({required this.load, required this.engine});

  final _Load<_FirstHop> load;
  final NetEngine engine;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    if (load.loading) return const _Spinner();
    if (load.error != null) return _ErrorText(load.error!);
    final (:hop, :info, next: _) = load.data!;
    final ip = hop.responders.firstOrNull;

    return AdaptiveCard(
      margin: const EdgeInsets.only(bottom: 8),
      child: ListTile(
        leading: const Icon(Icons.router_outlined),
        title: Text(ip ?? 'no reply'),
        subtitle: Text(
          ip == null
              ? 'The first router does not answer ICMP probes'
              : [
                  if (info?.hostname != null) info!.hostname!,
                  'Usually your Wi-Fi router or the carrier gateway',
                ].join('\n'),
          style: TextStyle(color: scheme.onSurfaceVariant),
        ),
        isThreeLine: ip != null && info?.hostname != null,
        onTap: ip == null
            ? null
            : () => showHopActions(
                context,
                engine: engine,
                ttl: 1,
                ip: ip,
                info: info,
              ),
        trailing: hop.avgMs == null
            ? null
            : Figure(msText(hop.avgMs), style: theme.textTheme.titleSmall),
      ),
    );
  }
}

class _InterfaceCard extends StatelessWidget {
  const _InterfaceCard({required this.iface});

  final NetInterface iface;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final kind = interfaceKind(iface.name);
    return AdaptiveCard(
      margin: const EdgeInsets.only(bottom: 8),
      child: Padding(
        padding: const EdgeInsets.fromLTRB(16, 12, 16, 12),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Row(
              children: [
                // "Wi-Fi  wlan0": the friendly name, then the system's.
                Flexible(
                  child: Text.rich(
                    TextSpan(
                      text: kind == InterfaceKind.other
                          ? iface.name
                          : kind.label,
                      style: theme.textTheme.titleMedium,
                      children: [
                        if (kind != InterfaceKind.other) ...[
                          const TextSpan(text: '  '),
                          TextSpan(
                            text: iface.name,
                            style: theme.textTheme.bodySmall?.copyWith(
                              color: scheme.onSurfaceVariant,
                            ),
                          ),
                        ],
                      ],
                    ),
                  ),
                ),
                const SizedBox(width: 8),
                Icon(
                  Icons.circle,
                  size: 10,
                  color: iface.up ? Colors.green : scheme.outline,
                ),
                const SizedBox(width: 4),
                Text(
                  iface.up ? 'up' : 'down',
                  style: theme.textTheme.bodySmall,
                ),
              ],
            ),
            const SizedBox(height: 6),
            for (final a in iface.addresses)
              Padding(
                padding: const EdgeInsets.symmetric(vertical: 3),
                child: Row(
                  children: [
                    Expanded(
                      child: SelectableText(
                        '${a.ip}/${a.prefixLen}',
                        style: theme.textTheme.bodyMedium,
                      ),
                    ),
                    const SizedBox(width: 8),
                    _ScopeChip(a.scope),
                  ],
                ),
              ),
          ],
        ),
      ),
    );
  }
}
