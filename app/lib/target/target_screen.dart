import 'dart:async';

import 'package:cupertino_ui/cupertino_ui.dart';
import 'package:material_ui/material_ui.dart';

import '../home/saved_targets.dart';
import '../lookup/lookup_screen.dart';
import '../monitor/path_monitor_screen.dart';
import '../mtu/path_mtu_screen.dart';
import '../net/net_engine.dart';
import '../ping/ping_screen.dart';
import '../scan/port_scan_screen.dart';
import '../trace/traceroute_screen.dart';
import '../ui/adaptive.dart';

/// Tools available for one target, in segment order.
enum TargetTool {
  ping('Ping'),
  trace('Trace'),
  monitor('Monitor'),
  mtu('MTU'),
  ports('Ports');

  const TargetTool(this.label);

  final String label;
}

bool _looksLikeIp(String s) =>
    RegExp(r'^\d{1,3}(\.\d{1,3}){3}$').hasMatch(s) || s.contains(':');

/// DNS records (for a name) or origin AS and WHOIS (for an address) of
/// [host], on a page of its own.
Future<void> openHostInfo(
  BuildContext context, {
  required NetEngine engine,
  required String host,
}) => pushPage(
  context,
  title: host,
  builder: (_) => LookupScreen(
    engine: engine,
    initialQuery: host,
    initialMode: _looksLikeIp(host) ? LookupMode.asn : LookupMode.dns,
    autoRun: true,
  ),
);

/// Opens [host] in the target screen with [tool] selected.
Future<void> openTarget(
  BuildContext context, {
  required NetEngine engine,
  required String host,
  TargetTool tool = TargetTool.trace,
}) {
  unawaited(SavedTargets.instance.addRecent(host));
  return pushPage(
    context,
    title: host,
    builder: (_) => TargetScreen(engine: engine, host: host, initialTool: tool),
  );
}

/// Actions on a hop from a traceroute, the path monitor or the first-hop
/// row: action sheet on iOS, modal bottom sheet on Android.
Future<void> showHopActions(
  BuildContext context, {
  required NetEngine engine,
  int? ttl,
  required String ip,
  HopInfo? info,
  int paths = 1,
}) {
  final asn = info?.asn;
  final detail = [
    if (ttl != null) 'Hop $ttl',
    if (info?.hostname != null) info!.hostname!,
    if (asn != null)
      'AS${asn.asn}${asn.asName == null ? '' : ' ${asn.asName}'}',
    if (paths > 1) '$paths paths',
  ].join(' · ');
  void open(TargetTool t) =>
      openTarget(context, engine: engine, host: ip, tool: t);
  return showActionSheet(
    context,
    title: ip,
    message: detail,
    actions: [
      SheetAction(
        label: 'Ping this hop',
        icon: Icons.network_ping,
        cupertinoIcon: CupertinoIcons.waveform_path,
        onPressed: () => open(TargetTool.ping),
      ),
      SheetAction(
        label: 'Monitor path to this hop',
        icon: Icons.timeline,
        cupertinoIcon: CupertinoIcons.chart_bar_alt_fill,
        onPressed: () => open(TargetTool.monitor),
      ),
      SheetAction(
        label: 'Path MTU to this hop',
        icon: Icons.straighten,
        cupertinoIcon: CupertinoIcons.arrow_left_right,
        onPressed: () => open(TargetTool.mtu),
      ),
      SheetAction(
        label: 'ASN and WHOIS',
        icon: Icons.language,
        cupertinoIcon: CupertinoIcons.globe,
        onPressed: () => openHostInfo(context, engine: engine, host: ip),
      ),
      SheetAction(
        label: 'Copy IP address',
        icon: Icons.copy,
        cupertinoIcon: CupertinoIcons.doc_on_doc,
        onPressed: () => copyWithNotice(context, ip),
      ),
    ],
  );
}

/// One target, several tools: Ping | Trace | Monitor | MTU | Ports, and its
/// DNS / ASN / WHOIS behind the info button. The host is
/// entered once; switching tools keeps each tool's state (a running monitor
/// keeps running while you look at the trace).
class TargetScreen extends StatefulWidget {
  const TargetScreen({
    super.key,
    required this.engine,
    required this.host,
    this.initialTool = TargetTool.trace,
    this.autoStart = true,
  });

  final NetEngine engine;
  final String host;
  final TargetTool initialTool;

  /// Start the selected tool on open (off for screenshots that inject data).
  final bool autoStart;

  @override
  State<TargetScreen> createState() => _TargetScreenState();
}

class _TargetScreenState extends State<TargetScreen> {
  late TargetTool _tool = widget.initialTool;
  late final Set<TargetTool> _opened = {_tool};
  String? _subtitle;

  @override
  void initState() {
    super.initState();
    _describe();
  }

  /// Subtitle: the resolved address for a name, the reverse name for an IP.
  Future<void> _describe() async {
    try {
      final host = widget.host.trim();
      if (_looksLikeIp(host)) {
        final info = await widget.engine.hopInfo(host);
        if (mounted) setState(() => _subtitle = info.hostname);
      } else {
        final ip = await widget.engine.resolve(host);
        if (mounted) setState(() => _subtitle = ip);
      }
    } catch (_) {
      // The tool itself shows the error.
    }
  }

  void _select(TargetTool t) => setState(() {
    _tool = t;
    _opened.add(t);
  });

  Widget _toolView(TargetTool t) {
    final e = widget.engine;
    final host = widget.host.trim();
    final auto = widget.autoStart;
    return switch (t) {
      TargetTool.ping => PingScreen(
        engine: e,
        initialHost: host,
        autoStart: auto,
      ),
      TargetTool.trace => TracerouteScreen(
        engine: e,
        initialHost: host,
        autoStart: auto,
      ),
      TargetTool.monitor => PathMonitorScreen(
        engine: e,
        initialHost: host,
        autoStart: auto,
      ),
      TargetTool.mtu => PathMtuScreen(
        engine: e,
        initialHost: host,
        autoStart: auto,
      ),
      // A port scan never starts by itself, unlike the other tools.
      TargetTool.ports => PortScanScreen(engine: e, initialHost: host),
    };
  }

  @override
  Widget build(BuildContext context) {
    final apple = isApple(context);
    final tools = TargetTool.values;
    final body = EmbeddedPage(
      child: IndexedStack(
        index: _tool.index,
        children: [
          for (final t in tools)
            _opened.contains(t)
                ? KeyedSubtree(key: ValueKey(t), child: _toolView(t))
                : const SizedBox.shrink(),
        ],
      ),
    );
    final copy = AdaptiveAction(
      label: 'Copy target',
      icon: Icons.copy,
      cupertinoIcon: CupertinoIcons.doc_on_doc,
      onPressed: () => copyWithNotice(context, widget.host.trim()),
    );
    final info = AdaptiveAction(
      label: 'DNS, ASN and WHOIS',
      icon: Icons.info_outline,
      cupertinoIcon: CupertinoIcons.info_circle,
      onPressed: () => openHostInfo(
        context,
        engine: widget.engine,
        host: widget.host.trim(),
      ),
    );
    final title = _Title(host: widget.host.trim(), subtitle: _subtitle);

    if (apple) {
      return CupertinoPageScaffold(
        backgroundColor: CupertinoColors.systemGroupedBackground,
        navigationBar: CupertinoNavigationBar(
          middle: title,
          trailing: Row(
            mainAxisSize: MainAxisSize.min,
            children: [info.build(context), copy.build(context)],
          ),
        ),
        child: SafeArea(
          bottom: false,
          child: Column(
            children: [
              Padding(
                padding: const EdgeInsets.fromLTRB(16, 8, 16, 4),
                child: AdaptiveSegmented<TargetTool>(
                  segments: {for (final t in tools) t: t.label},
                  selected: _tool,
                  onChanged: _select,
                ),
              ),
              Expanded(child: body),
            ],
          ),
        ),
      );
    }

    return DefaultTabController(
      length: tools.length,
      initialIndex: _tool.index,
      child: Scaffold(
        appBar: AppBar(
          title: title,
          actions: [info.build(context), copy.build(context)],
          bottom: TabBar.secondary(
            // Five fixed tabs: narrower padding keeps "Monitor" whole on a
            // 360 dp wide phone.
            labelPadding: const EdgeInsets.symmetric(horizontal: 8),
            onTap: (i) => _select(tools[i]),
            tabs: [for (final t in tools) Tab(text: t.label)],
          ),
        ),
        body: body,
      ),
    );
  }
}

class _Title extends StatelessWidget {
  const _Title({required this.host, this.subtitle});

  final String host;
  final String? subtitle;

  @override
  Widget build(BuildContext context) {
    final apple = isApple(context);
    final theme = Theme.of(context);
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: apple
          ? CrossAxisAlignment.center
          : CrossAxisAlignment.start,
      children: [
        Text(host, overflow: TextOverflow.ellipsis),
        if (subtitle != null)
          Text(
            subtitle!,
            overflow: TextOverflow.ellipsis,
            style: apple
                ? TextStyle(
                    fontSize: 12,
                    fontWeight: FontWeight.w400,
                    color: CupertinoColors.secondaryLabel.resolveFrom(context),
                  )
                : theme.textTheme.bodySmall?.copyWith(
                    color: theme.colorScheme.onSurfaceVariant,
                  ),
          ),
      ],
    );
  }
}
