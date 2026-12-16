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
import '../ui/live.dart' show RevealTool;
import 'ip_version.dart';

export 'ip_version.dart' show ipFamilyLabel;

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

/// Opens [host] in the target screen with [tool] selected, over the IP
/// version last chosen for it.
Future<void> openTarget(
  BuildContext context, {
  required NetEngine engine,
  required String host,
  TargetTool tool = TargetTool.trace,
}) async {
  final saved = SavedTargets.instance;
  await saved.load();
  unawaited(saved.addRecent(host));
  if (!context.mounted) return;
  return pushPage(
    context,
    title: host,
    builder: (_) => TargetScreen(
      engine: engine,
      host: host,
      initialTool: tool,
      family: saved.familyOf(host),
    ),
  );
}

/// What can be done with a hop: ping it, monitor or measure the path to it,
/// look it up, copy it.
List<SheetAction> hopActions(
  BuildContext context, {
  required NetEngine engine,
  required String ip,
}) {
  void open(TargetTool t) =>
      openTarget(context, engine: engine, host: ip, tool: t);
  return [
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
  ];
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
  return showActionSheet(
    context,
    title: ip,
    message: detail,
    actions: hopActions(context, engine: engine, ip: ip),
  );
}

/// Long-press on a hop row ([child]). iOS: a context menu lifts the hop
/// into a preview of who runs it (AS number and name, prefix, country,
/// registry) above the hop actions, as iOS apps preview links. Android: the
/// hop actions, as a tap opens them. A silent hop ([ip] null) has none.
class HopMenu extends StatelessWidget {
  const HopMenu({
    super.key,
    required this.engine,
    this.ttl,
    required this.ip,
    this.info,
    this.paths = 1,
    required this.child,
  });

  final NetEngine engine;
  final int? ttl;
  final String? ip;
  final HopInfo? info;
  final int paths;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final ip = this.ip;
    if (ip == null) return child;
    void actions() => showHopActions(
      context,
      engine: engine,
      ttl: ttl,
      ip: ip,
      info: info,
      paths: paths,
    );
    if (!isApple(context)) {
      // The tap already gives screen readers the same actions. A secondary
      // click (a mouse, a trackpad) opens them too.
      return GestureDetector(
        excludeFromSemantics: true,
        onLongPress: actions,
        onSecondaryTap: actions,
        child: child,
      );
    }
    // A secondary click on an iPad (or a Mac) opens the actions as a sheet;
    // touch and hold lifts the row with its menu.
    return GestureDetector(
      excludeFromSemantics: true,
      onSecondaryTap: actions,
      child: _hopContextMenu(context, ip),
    );
  }

  Widget _hopContextMenu(BuildContext context, String ip) {
    return CupertinoContextMenu.builder(
      actions: [
        for (final a in hopActions(context, engine: engine, ip: ip))
          CupertinoContextMenuAction(
            trailingIcon: a.cupertinoIcon,
            onPressed: () {
              Navigator.of(context, rootNavigator: true).pop();
              a.onPressed();
            },
            child: Text(a.label),
          ),
      ],
      // The row while pressed; the preview once the menu is open. The menu
      // first places the preview in the row's frame, so it scales down there
      // and takes its own size when the menu settles.
      builder: (context, animation) =>
          animation.value <= CupertinoContextMenu.animationOpensAt
          // Lifted out of the page, a row with ink (All paths, Path MTU)
          // still needs a Material above it.
          ? Material(type: MaterialType.transparency, child: child)
          : FittedBox(
              fit: BoxFit.scaleDown,
              child: HopPreview(
                ttl: ttl,
                ip: ip,
                info: info,
                paths: paths,
                engine: engine,
              ),
            ),
    );
  }
}

/// The hop as the context menu shows it: address, name, and its AS. A
/// screen that has not looked the hop up (Path MTU) gives [engine], and the
/// preview looks it up as it opens.
class HopPreview extends StatefulWidget {
  const HopPreview({
    super.key,
    this.ttl,
    required this.ip,
    this.info,
    this.paths = 1,
    this.engine,
    this.width = 320,
  });

  final int? ttl;
  final String ip;
  final HopInfo? info;
  final int paths;
  final NetEngine? engine;

  /// 320 lifted over a context menu; null fills the panel beside a list.
  final double? width;

  @override
  State<HopPreview> createState() => _HopPreviewState();
}

class _HopPreviewState extends State<HopPreview> {
  HopInfo? _found;

  @override
  void initState() {
    super.initState();
    _look();
  }

  @override
  void didUpdateWidget(HopPreview old) {
    super.didUpdateWidget(old);
    // Beside a list, another hop chosen.
    if (old.ip != widget.ip) {
      _found = null;
      _look();
    }
  }

  void _look() {
    final engine = widget.engine;
    final ip = widget.ip;
    if (widget.info == null && engine != null) {
      engine.hopInfo(ip).then((info) {
        if (mounted && widget.ip == ip) setState(() => _found = info);
      }, onError: (_) {});
    }
  }

  @override
  Widget build(BuildContext context) {
    final ttl = widget.ttl;
    final ip = widget.ip;
    final info = widget.info ?? _found;
    final paths = widget.paths;
    final apple = isApple(context);
    final theme = Theme.of(context);
    final base = apple
        ? CupertinoTheme.of(context).textTheme.textStyle
        : theme.textTheme.bodyLarge!.copyWith(
            color: theme.colorScheme.onSurface,
          );
    final secondary = base.copyWith(
      fontSize: 15,
      color: apple
          ? CupertinoColors.secondaryLabel.resolveFrom(context)
          : theme.colorScheme.onSurfaceVariant,
    );
    final asn = info?.asn;
    final hostname = info?.hostname;
    Widget row(String label, String value) => Padding(
      padding: const EdgeInsets.only(top: 4),
      child: Text.rich(
        TextSpan(
          children: [
            TextSpan(text: '$label  ', style: secondary),
            TextSpan(text: value),
          ],
        ),
      ),
    );
    final where = [
      if (ttl != null) 'Hop $ttl',
      if (paths > 1) '$paths paths',
    ].join(' · ');
    return DefaultTextStyle(
      style: base.copyWith(fontSize: 15),
      child: Container(
        width: widget.width,
        padding: const EdgeInsets.all(16),
        decoration: BoxDecoration(
          color: apple
              ? CupertinoColors.secondarySystemGroupedBackground.resolveFrom(
                  context,
                )
              : theme.colorScheme.surfaceContainerHigh,
          borderRadius: BorderRadius.circular(12),
        ),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            if (where.isNotEmpty) Text(where, style: secondary),
            Text(
              ip,
              style: base.copyWith(fontSize: 20, fontWeight: FontWeight.w600),
            ),
            if (hostname != null) Text(hostname, style: secondary),
            const SizedBox(height: 12),
            if (asn == null)
              Text(
                info == null
                    ? 'Looking up who runs this address…'
                    : 'No AS announces this address (a private or '
                          'local one).',
                style: secondary,
              )
            else ...[
              Text(
                'AS${asn.asn}${asn.asName == null ? '' : ' · ${asn.asName}'}',
                style: base.copyWith(fontSize: 17, fontWeight: FontWeight.w600),
              ),
              if (asn.prefix.isNotEmpty) row('Prefix', asn.prefix),
              if (asn.country.isNotEmpty) row('Country', asn.country),
              if (asn.registry.isNotEmpty) row('Registry', asn.registry),
            ],
          ],
        ),
      ),
    );
  }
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
    this.family = IpFamily.auto,
  });

  final NetEngine engine;
  final String host;
  final TargetTool initialTool;

  /// IP version for a host name (an address has its own).
  final IpFamily family;

  /// Start the selected tool on open (off for screenshots that inject data).
  final bool autoStart;

  @override
  State<TargetScreen> createState() => _TargetScreenState();
}

class _TargetScreenState extends State<TargetScreen> {
  late TargetTool _tool = widget.initialTool;
  late Set<TargetTool> _opened = {_tool};
  late IpFamily _family = _isName ? widget.family : IpFamily.auto;
  String? _subtitle;

  /// A host name (not an IP address or an AS number): only a name has
  /// addresses of both versions to choose from.
  bool get _isName {
    final host = widget.host.trim();
    return !_looksLikeIp(host) &&
        !RegExp(r'^as\d+$', caseSensitive: false).hasMatch(host);
  }

  @override
  void initState() {
    super.initState();
    _describe();
  }

  /// Subtitle: the resolved address for a name (with the IP version if the
  /// user chose one), the reverse name for an IP.
  Future<void> _describe() async {
    final family = _family;
    final chosen = family == IpFamily.auto ? null : ipFamilyLabel(family);
    setState(() => _subtitle = chosen);
    try {
      final host = widget.host.trim();
      if (_looksLikeIp(host)) {
        final info = await widget.engine.hopInfo(host);
        if (mounted) setState(() => _subtitle = info.hostname);
      } else {
        final ip = await widget.engine.resolve(host, family: family);
        if (!mounted || family != _family) return;
        setState(() => _subtitle = chosen == null ? ip : '$chosen · $ip');
      }
    } catch (_) {
      // The tool itself shows the error.
    }
  }

  /// Every tool starts over on the new version (a running monitor stops:
  /// mixing versions in one graph would compare different paths).
  void _setFamily(IpFamily f) {
    if (f == _family) return;
    unawaited(SavedTargets.instance.setFamily(widget.host, f));
    setState(() {
      _family = f;
      _opened = {_tool};
    });
    _describe();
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
        family: _family,
        autoStart: auto,
      ),
      TargetTool.trace => TracerouteScreen(
        engine: e,
        initialHost: host,
        family: _family,
        autoStart: auto,
      ),
      TargetTool.monitor => PathMonitorScreen(
        engine: e,
        initialHost: host,
        family: _family,
        autoStart: auto,
      ),
      TargetTool.mtu => PathMtuScreen(
        engine: e,
        initialHost: host,
        family: _family,
        autoStart: auto,
      ),
      // A port scan never starts by itself, unlike the other tools.
      TargetTool.ports => PortScanScreen(
        engine: e,
        initialHost: host,
        family: _family,
      ),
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
                ? KeyedSubtree(
                    key: ValueKey((t, _family)),
                    // Opened from a Measuring list: this tool's tab.
                    child: RevealTool(
                      onReveal: () => _select(t),
                      child: _toolView(t),
                    ),
                  )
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
    final version = ipVersionAction(
      context,
      family: _family,
      onChanged: _setFamily,
    );
    final actions = [if (_isName) version, info, copy];
    final title = _Title(host: widget.host.trim(), subtitle: _subtitle);

    if (apple) {
      return CupertinoPageScaffold(
        backgroundColor: CupertinoColors.systemGroupedBackground,
        navigationBar: CupertinoNavigationBar(
          middle: title,
          trailing: Row(
            mainAxisSize: MainAxisSize.min,
            children: barActions(context, actions),
          ),
        ),
        child: SafeArea(
          bottom: false,
          child: Column(
            children: [
              Padding(
                padding: const EdgeInsets.fromLTRB(16, 8, 16, 4),
                // As wide as the tools' readable column in a large window.
                child: Center(
                  child: ConstrainedBox(
                    constraints: const BoxConstraints(
                      maxWidth: readableWidth - 32,
                    ),
                    child: AdaptiveSegmented<TargetTool>(
                      title: 'Tool',
                      segments: {for (final t in tools) t: t.label},
                      selected: _tool,
                      onChanged: _select,
                    ),
                  ),
                ),
              ),
              Expanded(child: body),
            ],
          ),
        ),
      );
    }

    // Five fixed tabs while they fit (narrower padding keeps "Monitor" whole
    // on a 360 dp phone); scrolling tabs on a smaller one or with large text.
    final fixed = labelsFit(
      context,
      [for (final t in tools) t.label],
      MediaQuery.sizeOf(context).width,
      style: Theme.of(context).textTheme.titleSmall,
      padding: 16,
    );
    return DefaultTabController(
      length: tools.length,
      initialIndex: _tool.index,
      child: Scaffold(
        appBar: AppBar(
          title: title,
          actions: barActions(context, actions),
          bottom: TabBar.secondary(
            isScrollable: !fixed,
            tabAlignment: fixed ? null : TabAlignment.start,
            labelPadding: EdgeInsets.symmetric(horizontal: fixed ? 8 : 16),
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
