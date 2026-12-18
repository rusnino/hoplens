import 'package:clock/clock.dart';
import 'package:cupertino_ui/cupertino_ui.dart';
import 'package:material_ui/material_ui.dart';

import '../doctor/doctor_screen.dart';
import '../bandwidth/bandwidth_screen.dart';
import '../net/net_engine.dart';
import '../scan/lan_scan_screen.dart';
import '../share/report.dart';
import '../share/report_image.dart';
import '../share/share_report.dart';
import '../target/target_screen.dart';
import '../tls/tls_screen.dart';
import '../ui/adaptive.dart';
import '../ui/list_detail.dart';
import 'compare.dart';
import 'compare_screen.dart';
import 'history_store.dart';

/// Finished runs, newest first, grouped by day, each with the network it
/// ran on: open one to see it again, share it or run it again; show only
/// one network's runs.
class HistoryScreen extends StatefulWidget {
  const HistoryScreen({super.key, required this.engine});

  final NetEngine engine;

  @override
  State<HistoryScreen> createState() => _HistoryScreenState();
}

class _HistoryScreenState extends State<HistoryScreen> {
  /// Only runs on this network (`RunNetwork.short`), or all.
  String? _network;

  NetEngine get engine => widget.engine;

  void _pickNetwork(BuildContext context, List<String> networks) =>
      showActionSheet(
        context,
        title: 'Show runs on',
        actions: [
          SheetAction(
            label: 'All networks',
            onPressed: () => setState(() => _network = null),
          ),
          for (final n in networks)
            SheetAction(
              label: n,
              onPressed: () => setState(() => _network = n),
            ),
        ],
      );

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: HistoryStore.instance,
    builder: (context, _) {
      final store = HistoryStore.instance;
      final all = store.entries;
      final networks = {
        for (final e in all)
          if (e.network != null) e.network!.short,
      }.toList();
      // A filter for a network whose runs are all gone shows everything.
      final network = networks.contains(_network) ? _network : null;
      final entries = network == null
          ? all
          : [
              for (final e in all)
                if (e.network?.short == network) e,
            ];
      final days = <String, List<HistoryEntry>>{};
      for (final e in entries) {
        days.putIfAbsent(_day(e.time), () => []).add(e);
      }
      return AdaptivePage(
        title: 'History',
        largeTitle: true,
        actions: [
          if (networks.length > 1)
            AdaptiveAction(
              label: 'Show runs on one network',
              icon: Icons.filter_list,
              cupertinoIcon: CupertinoIcons.line_horizontal_3_decrease_circle,
              onPressed: () => _pickNetwork(context, networks),
            ),
          AdaptiveAction(
            label: 'Clear history',
            icon: Icons.delete_sweep_outlined,
            cupertinoIcon: CupertinoIcons.trash,
            onPressed: all.isEmpty ? null : () => _clear(context),
          ),
        ],
        children: [
          if (network != null)
            Row(
              children: [
                Expanded(child: StatusLine(text: 'Runs on $network')),
                AdaptiveTextButton(
                  label: 'Show all',
                  onPressed: () => setState(() => _network = null),
                ),
              ],
            ),
          if (all.isEmpty)
            Padding(
              padding: const EdgeInsets.symmetric(vertical: 24),
              child: Text(
                'Finished runs appear here — pings, traceroutes, monitors, '
                'scans and speed tests — to open again, share or repeat. '
                'They stay on this phone.',
                style: Theme.of(context).textTheme.bodyMedium?.copyWith(
                  color: Theme.of(context).colorScheme.onSurfaceVariant,
                ),
              ),
            ),
          for (final MapEntry(key: day, value: list) in days.entries)
            AdaptiveSection(
              header: day,
              children: [for (final e in list) _tile(context, e)],
            ),
          if (entries.isNotEmpty)
            Padding(
              padding: const EdgeInsets.only(top: 4, bottom: 16),
              child: Text(
                'Kept on this phone only, the last ${HistoryStore.limit} '
                'runs. Swipe one away to delete it.',
                style: Theme.of(context).textTheme.bodySmall?.copyWith(
                  color: Theme.of(context).colorScheme.onSurfaceVariant,
                ),
              ),
            ),
        ],
      );
    },
  );

  Widget _tile(BuildContext context, HistoryEntry e) {
    final apple = isApple(context);
    return Dismissible(
      key: ValueKey('history:${e.id}'),
      direction: DismissDirection.endToStart,
      background: Container(
        alignment: Alignment.centerRight,
        padding: const EdgeInsets.symmetric(horizontal: 20),
        color: apple
            ? CupertinoColors.systemRed.resolveFrom(context)
            : Theme.of(context).colorScheme.error,
        child: Text(
          'Delete',
          style: TextStyle(
            color: apple
                ? CupertinoColors.white
                : Theme.of(context).colorScheme.onError,
          ),
        ),
      ),
      onDismissed: (_) {
        closeDetail(context, e.id);
        HistoryStore.instance.delete(e.id);
      },
      child: AdaptiveTile(
        icon: _icon(e.tool),
        title: '${e.title} · ${e.target}',
        // The network before the summary: one line, and the network is
        // what tells two evenings apart (the detail has the full summary).
        subtitle: [_time(e.time), ?e.network?.short, ?e.summary].join(' · '),
        selected: detailShown(context, e.id),
        onTap: () => openDetail(
          context,
          id: e.id,
          title: e.title,
          builder: (_) => HistoryDetail(engine: engine, entry: e),
        ),
      ),
    );
  }

  Future<void> _clear(BuildContext context) async {
    const title = 'Clear history?';
    const body = 'All saved results are deleted from this phone.';
    final bool? ok;
    if (isApple(context)) {
      ok = await showCupertinoDialog<bool>(
        context: context,
        builder: (ctx) => CupertinoAlertDialog(
          title: const Text(title),
          content: const Text(body),
          actions: [
            CupertinoDialogAction(
              onPressed: () => Navigator.of(ctx).pop(false),
              child: const Text('Cancel'),
            ),
            CupertinoDialogAction(
              isDestructiveAction: true,
              onPressed: () => Navigator.of(ctx).pop(true),
              child: const Text('Clear'),
            ),
          ],
        ),
      );
    } else {
      ok = await showDialog<bool>(
        context: context,
        builder: (ctx) => AlertDialog(
          title: const Text(title),
          content: const Text(body),
          actions: [
            TextButton(
              onPressed: () => Navigator.of(ctx).pop(false),
              child: const Text('Cancel'),
            ),
            TextButton(
              onPressed: () => Navigator.of(ctx).pop(true),
              child: const Text('Clear'),
            ),
          ],
        ),
      );
    }
    if (ok != true || !context.mounted) return;
    closeDetail(context);
    HistoryStore.instance.clear();
  }
}

/// One saved result: the report as it was shared, with Share and Run again.
class HistoryDetail extends StatelessWidget {
  const HistoryDetail({super.key, required this.engine, required this.entry});

  final NetEngine engine;
  final HistoryEntry entry;

  /// Other runs of the same tool and target, newest first.
  List<HistoryEntry> _others() => [
    for (final e in HistoryStore.instance.entries)
      if (e.id != entry.id && e.tool == entry.tool && e.target == entry.target)
        e,
  ];

  void _compare(BuildContext context, Report report) {
    final others = _others();
    if (others.isEmpty) return;
    void open(HistoryEntry other) {
      final r = HistoryStore.instance.read(other.id);
      if (r == null) return;
      final otherFirst = other.time.isBefore(entry.time);
      pushPage<void>(
        context,
        title: 'Compare',
        builder: (_) => CompareScreen(
          earlier: otherFirst ? r : report,
          later: otherFirst ? report : r,
          appVersion: engine.appVersion,
        ),
      );
    }

    if (others.length == 1) return open(others.single);
    showActionSheet(
      context,
      title: 'Compare with',
      actions: [
        for (final o in others.take(12))
          SheetAction(
            label: [
              _shortTime(o.time),
              ?o.network?.short,
              ?o.summary,
            ].join(' · '),
            onPressed: () => open(o),
          ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final report = HistoryStore.instance.read(entry.id);
    final comparable =
        report != null &&
        comparableTools.contains(entry.tool) &&
        _others().isNotEmpty;
    return AdaptivePage(
      title: entry.title,
      actions: [
        if (report != null)
          shareAction(context, enabled: true, report: () => report),
        if (comparable)
          AdaptiveAction(
            label: 'Compare with another run',
            icon: Icons.compare_arrows,
            cupertinoIcon: CupertinoIcons.arrow_right_arrow_left,
            onPressed: () => _compare(context, report),
          ),
        AdaptiveAction(
          label: 'Delete',
          icon: Icons.delete_outline,
          cupertinoIcon: CupertinoIcons.trash,
          onPressed: () {
            HistoryStore.instance.delete(entry.id);
            Navigator.of(context).pop();
          },
        ),
      ],
      primary: PrimaryAction(
        label: 'Run again',
        icon: Icons.refresh,
        cupertinoIcon: CupertinoIcons.arrow_clockwise,
        onPressed: () => _repeat(context),
      ),
      children: [
        if (report == null)
          const Text('This result could not be read.')
        else
          AdaptiveCard(child: ReportView(report: report)),
      ],
    );
  }

  void _repeat(BuildContext context) {
    final tool = switch (entry.tool) {
      'ping' => TargetTool.ping,
      'traceroute' => TargetTool.trace,
      'monitor' => TargetTool.monitor,
      'ports' => TargetTool.ports,
      _ => null,
    };
    if (tool != null) {
      openTarget(context, engine: engine, host: entry.target, tool: tool);
    } else if (entry.tool == 'tls') {
      pushPage(
        context,
        title: 'TLS check',
        builder: (_) => TlsCheckScreen(
          engine: engine,
          initialTarget: entry.target,
          autoStart: true,
        ),
      );
    } else if (entry.tool == 'doctor') {
      pushPage(
        context,
        title: 'Network doctor',
        builder: (_) => DoctorScreen(
          engine: engine,
          initialTarget: entry.target == 'this network' ? '' : entry.target,
          autoStart: true,
        ),
      );
    } else if (entry.tool == 'lan') {
      pushPage(
        context,
        title: 'LAN scan',
        builder: (_) => LanScanScreen(engine: engine),
      );
    } else if (entry.tool == 'bandwidth') {
      final json = HistoryStore.instance.read(entry.id)?.json ?? const {};
      pushPage(
        context,
        title: 'Bandwidth',
        builder: (_) => BandwidthScreen(
          engine: engine,
          initialServer: entry.target,
          initialKind: json['server'] == 'iperf3'
              ? BwServer.iperf3
              : BwServer.xfr,
        ),
      );
    }
  }
}

/// The same icons as in Tools.
AdaptiveIcon _icon(String tool) => switch (tool) {
  'ping' => const AdaptiveIcon(
    Icons.network_ping,
    CupertinoIcons.waveform_path,
  ),
  'traceroute' => const AdaptiveIcon(
    Icons.alt_route,
    CupertinoIcons.arrow_branch,
  ),
  'monitor' => const AdaptiveIcon(
    Icons.timeline,
    CupertinoIcons.chart_bar_alt_fill,
  ),
  'ports' => const AdaptiveIcon(Icons.radar, CupertinoIcons.scope),
  'tls' => const AdaptiveIcon(Icons.verified_user, CupertinoIcons.lock_shield),
  'doctor' => const AdaptiveIcon(
    Icons.health_and_safety_outlined,
    CupertinoIcons.heart,
  ),
  'lan' => const AdaptiveIcon(Icons.lan_outlined, CupertinoIcons.wifi),
  'bandwidth' => const AdaptiveIcon(Icons.speed, CupertinoIcons.speedometer),
  _ => const AdaptiveIcon(Icons.history, CupertinoIcons.clock),
};

/// "Today", "Yesterday", "Mon 7 Dec 2026".
String _day(DateTime t) {
  final now = clock.now();
  final today = DateTime(now.year, now.month, now.day);
  final day = DateTime(t.year, t.month, t.day);
  final ago = today.difference(day).inDays;
  if (ago == 0) return 'Today';
  if (ago == 1) return 'Yesterday';
  const weekdays = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];
  const months = [
    'Jan',
    'Feb',
    'Mar',
    'Apr',
    'May',
    'Jun',
    'Jul',
    'Aug',
    'Sep',
    'Oct',
    'Nov',
    'Dec',
  ];
  return '${weekdays[t.weekday - 1]} ${t.day} ${months[t.month - 1]} ${t.year}';
}

String _time(DateTime t) =>
    '${t.hour.toString().padLeft(2, '0')}:${t.minute.toString().padLeft(2, '0')}';

/// "8 Dec 09:44" for the list of runs to compare with.
String _shortTime(DateTime t) {
  const months = [
    'Jan',
    'Feb',
    'Mar',
    'Apr',
    'May',
    'Jun',
    'Jul',
    'Aug',
    'Sep',
    'Oct',
    'Nov',
    'Dec',
  ];
  String two(int v) => v.toString().padLeft(2, '0');
  return '${t.day} ${months[t.month - 1]} ${two(t.hour)}:${two(t.minute)}';
}
