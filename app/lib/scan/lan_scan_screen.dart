import 'dart:async';

import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoIcons;
import 'package:material_ui/material_ui.dart';

import '../history/history_store.dart';
import '../net/local_network.dart';
import '../net/run_network.dart';
import '../net/net_engine.dart';
import '../target/target_screen.dart';
import '../share/report.dart';
import '../share/share_report.dart';
import '../ui/live.dart';
import '../ui/numbers.dart';
import '../ui/adaptive.dart';
import 'scan_notice.dart';

/// The devices on this device's local IPv4 network: ping sweep, TCP for the
/// devices that ignore ping, a few service ports and names (Rust core,
/// `core/scan`). Tap a device to open it as a target.
class LanScanScreen extends StatefulWidget {
  const LanScanScreen({
    super.key,
    required this.engine,
    this.autoStart = false,
  });

  final NetEngine engine;

  /// Scan as soon as a network is known (screenshots).
  final bool autoStart;

  @override
  State<LanScanScreen> createState() => _LanScanScreenState();
}

enum _Phase { idle, running, done, stopped, failed }

class _LanScanScreenState extends State<LanScanScreen>
    with RecordsNetwork, LiveTool {
  List<LanNetwork>? _networks;
  int _selected = 0;

  /// The wider range of a subnet larger than a /24 (a /22 at most).
  bool _wide = false;
  _Phase _phase = _Phase.idle;

  @override
  bool get liveRunning => _phase == _Phase.running;

  @override
  String get liveLabel => ['LAN scan', ?_cidr].join(' · ');

  @override
  String get liveStatus => _status;

  @override
  void liveStop() => _stop();
  LanEvent? _progress;
  final Map<String, LanHost> _hosts = {};
  String? _router;
  String? _error;
  StreamSubscription<LanEvent>? _sub;
  int _run = 0;

  @override
  void initState() {
    super.initState();
    _load();
  }

  Future<void> _load() async {
    try {
      final list = await widget.engine.lanNetworks();
      if (!mounted) return;
      setState(() => _networks = list);
      if (widget.autoStart && list.isNotEmpty) _start();
    } catch (e) {
      if (!mounted) return;
      setState(() {
        _networks = const [];
        _error = errorText(e);
      });
    }
  }

  @override
  void dispose() {
    _run++;
    _sub?.cancel();
    super.dispose();
  }

  LanNetwork? get _network {
    final list = _networks;
    if (list == null || list.isEmpty) return null;
    return list[_selected.clamp(0, list.length - 1)];
  }

  /// The range a scan covers: the default one or, if chosen, the wider one.
  String? get _cidr {
    final net = _network;
    if (net == null) return null;
    return _wide ? (net.wideCidr ?? net.cidr) : net.cidr;
  }

  /// Addresses in [_cidr].
  int get _count {
    final net = _network;
    if (net == null) return 0;
    return _wide ? (net.wideHosts ?? net.hosts) : net.hosts;
  }

  Future<void> _start() async {
    noteNetwork(widget.engine);
    final net = _network;
    if (net == null) return;
    final run = ++_run;
    await _sub?.cancel();
    _sub = null;
    if (!mounted || !await confirmScanOnce(context)) return;
    if (!mounted) return;
    await explainLocalNetworkOnce(context, net.address);
    if (!mounted || run != _run) return;
    setState(() {
      _hosts.clear();
      _progress = null;
      _router = null;
      _error = null;
      _phase = _Phase.running;
    });
    // The first hop toward the internet is the router.
    probeFirstHop(widget.engine).then((hop) {
      final ip = hop.responders.firstOrNull;
      if (mounted && run == _run && ip != null) setState(() => _router = ip);
    }, onError: (_) {});
    _sub = widget.engine
        .lanScan(_cidr!)
        .listen(
          (e) {
            if (!mounted || run != _run) return;
            setState(() {
              _progress = e;
              if (e.host case final h?) _hosts[h.address] = h;
            });
          },
          onError: (Object e) {
            if (!mounted || run != _run) return;
            setState(() {
              _phase = _Phase.failed;
              _error = errorText(e);
            });
          },
          onDone: () {
            if (mounted && run == _run && _phase == _Phase.running) {
              setState(() => _phase = _Phase.done);
              saveToHistory(_report(), engine: widget.engine);
            }
          },
        );
  }

  void _stop() {
    _run++;
    _sub?.cancel();
    _sub = null;
    setState(() => _phase = _Phase.stopped);
    if (_hosts.isNotEmpty) saveToHistory(_report(), engine: widget.engine);
  }

  void _select(int i) => _reset(() {
    if (i != _selected) _wide = false;
    _selected = i;
  });

  void _setWide(bool wide) => _reset(() => _wide = wide);

  /// A new network or range: what was found belongs to the old one.
  void _reset(VoidCallback change) {
    final before = (_selected, _wide);
    change();
    if ((_selected, _wide) == before) return;
    _run++;
    _sub?.cancel();
    setState(() {
      _hosts.clear();
      _progress = null;
      _phase = _Phase.idle;
    });
  }

  /// What the scan covers of the selected network, under the list.
  String? _rangeNote(LanNetwork net) {
    final vpn = net.kind == 'VPN'
        ? 'A VPN\'s devices outside this range are not found (NetBird and '
              'Tailscale spread them over a /16 or more).'
        : null;
    if (net.prefix >= 24) return vpn;
    final range = _wide
        ? (net.wideCidr ?? '').endsWith('/${net.prefix}')
              ? 'the whole /${net.prefix}, ${_number(_count)} addresses'
              : 'the ${_number(_count)} addresses of the /22 around this '
                    'device'
        : 'the ${_number(_count)} addresses around this device';
    return [
      'Your network is a /${net.prefix}; the scan covers $range'
          '${_wide ? ', in about half a minute' : ''}.',
      ?vpn,
    ].join(' ');
  }

  String _devices(int n) => '$n ${n == 1 ? 'device' : 'devices'}';

  /// 1022 → "1,022".
  static String _number(int n) =>
      n.toString().replaceAllMapped(RegExp(r'\B(?=(\d{3})+$)'), (_) => ',');

  String get _status {
    final net = _network;
    if (_networks == null) return 'Looking for a local network…';
    if (net == null) {
      return 'No Wi-Fi, Ethernet or VPN network to scan. Mobile data and '
          'IPv6-only networks are not scanned.';
    }
    final found = _devices(_hosts.length);
    final p = _progress;
    return switch (_phase) {
      _Phase.idle => 'Find the devices on $_cidr',
      _Phase.running => switch (p?.phase) {
        null ||
        LanPhase.ping => 'Pinging ${_number(_count)} addresses · $found',
        LanPhase.tcp =>
          'Trying TCP on addresses that ignore ping · ${p!.done} of '
              '${p.total} · $found',
        LanPhase.services =>
          'Checking services · ${p!.done} of ${p.total} devices',
        LanPhase.names => 'Looking up names · ${p!.done} of ${p.total}',
      },
      _Phase.done => '$found on $_cidr',
      _Phase.stopped => 'Stopped · $found',
      _Phase.failed => 'LAN scan failed',
    };
  }

  static int _ipValue(String ip) =>
      ip.split('.').fold(0, (v, o) => v * 256 + (int.tryParse(o) ?? 0));

  Report _report() {
    final net = _network;
    final hosts = _hosts.values.toList()
      ..sort((a, b) => _ipValue(a.address).compareTo(_ipValue(b.address)));
    String ports(LanHost h) => [for (final p in h.openPorts) p.port].join(' ');
    return Report(
      tool: 'lan',
      title: 'LAN scan',
      target: net?.cidr ?? '',
      appVersion: widget.engine.appVersion,
      network: runNetwork,
      summary: _status,
      facts: [
        if (net != null) ('Network', '$_cidr on ${net.interface_}'),
        if (_router != null) ('Router', _router!),
        ('Result', _status),
      ],
      table: ReportTable(
        columns: const [
          ReportColumn('Address'),
          ReportColumn('Name', wide: true),
          ReportColumn('Looks like'),
          ReportColumn('Ping, ms', numeric: true),
          ReportColumn('Open ports', wide: true),
        ],
        rows: [
          for (final h in hosts)
            [
              h.isSelf ? '${h.address} (this device)' : h.address,
              _displayName(h) ?? '',
              h.hint ?? '',
              reportMs(h.pingMs),
              ports(h),
            ],
        ],
      ),
      json: {
        'network': _cidr,
        'interface': net?.interface_,
        'router': _router,
        'hosts': [
          for (final h in hosts)
            {
              'address': h.address,
              'name': h.name,
              if (h.netbiosName != null)
                'netbios': {'name': h.netbiosName, 'workgroup': h.workgroup},
              'hint': h.hint,
              'this_device': h.isSelf,
              'ping_ms': jsonMs(h.pingMs),
              'tcp_ms': jsonMs(h.tcpMs),
              'open_ports': [
                for (final p in h.openPorts)
                  {'port': p.port, 'service': p.service, 'banner': p.banner},
              ],
            },
        ],
      },
    );
  }

  @override
  Widget build(BuildContext context) {
    final running = _phase == _Phase.running;
    final net = _network;
    final networks = _networks ?? const <LanNetwork>[];
    final hosts = _hosts.values.toList()
      ..sort((a, b) => _ipValue(a.address).compareTo(_ipValue(b.address)));

    return AdaptivePage(
      title: 'LAN scan',
      actions: [
        shareAction(
          context,
          enabled: _hosts.isNotEmpty && !running,
          report: _report,
        ),
      ],
      primary: net == null
          ? null
          : running
          ? PrimaryAction(
              label: 'Stop',
              icon: Icons.stop,
              cupertinoIcon: CupertinoIcons.stop_fill,
              onPressed: _stop,
              stop: true,
            )
          : PrimaryAction(
              label: _phase == _Phase.idle ? 'Scan' : 'Scan again',
              icon: _phase == _Phase.idle ? Icons.radar : Icons.refresh,
              cupertinoIcon: _phase == _Phase.idle
                  ? CupertinoIcons.scope
                  : CupertinoIcons.arrow_clockwise,
              onPressed: _start,
            ),
      children: [
        if (networks.isNotEmpty)
          AdaptiveSection(
            header: networks.length > 1 ? 'Networks' : 'Network',
            footer: net == null ? null : _rangeNote(net),
            children: [
              for (final (i, n) in networks.indexed)
                AdaptiveTile(
                  icon: AdaptiveIcon(
                    switch (n.kind) {
                      'Ethernet' => Icons.settings_ethernet,
                      'Hotspot' => Icons.wifi_tethering,
                      'VPN' => Icons.vpn_lock,
                      _ => Icons.wifi,
                    },
                    switch (n.kind) {
                      'Hotspot' => CupertinoIcons.personalhotspot,
                      'VPN' => CupertinoIcons.lock_shield,
                      _ => CupertinoIcons.wifi,
                    },
                  ),
                  title: '${n.kind} · ${i == _selected ? _cidr : n.cidr}',
                  subtitle:
                      'This device: ${n.address} · '
                      '${_number(i == _selected ? _count : n.hosts)} addresses',
                  trailing: networks.length > 1 && i == _selected
                      ? const AdaptiveIcon(
                          Icons.check,
                          CupertinoIcons.check_mark,
                        )
                      : null,
                  onTap: networks.length > 1 && !running
                      ? () => _select(i)
                      : null,
                ),
            ],
          ),
        if (net != null && net.wideCidr != null && net.wideHosts != null)
          AdaptiveSegmented<bool>(
            segments: {
              false: '${_number(net.hosts)} addresses',
              true: '${_number(net.wideHosts!)} addresses',
            },
            selected: _wide,
            onChanged: running ? null : _setWide,
          ),
        if (net != null) const ScanReminder(),
        StatusLine(text: _status, busy: running || _networks == null),
        if (_error != null) ErrorNotice(_error!),
        if (hosts.isNotEmpty)
          AdaptiveSection(
            header: 'Devices',
            footer: 'Tap a device to ping it, trace it or scan its ports.',
            children: [
              for (final h in hosts)
                _DeviceTile(
                  host: h,
                  router: h.address == _router,
                  onTap: () => openTarget(
                    context,
                    engine: widget.engine,
                    host: h.address,
                    tool: TargetTool.ping,
                  ),
                ),
            ],
          ),
      ],
    );
  }
}

class _DeviceTile extends StatelessWidget {
  const _DeviceTile({
    required this.host,
    required this.router,
    required this.onTap,
  });

  final LanHost host;
  final bool router;
  final VoidCallback onTap;

  (IconData, IconData) get _icon {
    if (router || host.hint == 'Router' || host.hint == 'MikroTik router') {
      return (
        Icons.router_outlined,
        CupertinoIcons.antenna_radiowaves_left_right,
      );
    }
    if (host.isSelf || host.hint == 'iPhone or iPad') {
      return (Icons.smartphone, CupertinoIcons.device_phone_portrait);
    }
    return switch (host.hint) {
      'Printer' => (Icons.print_outlined, CupertinoIcons.printer),
      'Camera or media device' => (
        Icons.videocam_outlined,
        CupertinoIcons.videocam,
      ),
      'Home Assistant' => (Icons.home_outlined, CupertinoIcons.house),
      'AirPlay receiver' ||
      'Google Cast device' => (Icons.tv, CupertinoIcons.tv),
      'Windows computer' || 'Computer or NAS (file sharing)' => (
        Icons.computer,
        CupertinoIcons.desktopcomputer,
      ),
      _ => (Icons.devices_other, CupertinoIcons.device_desktop),
    };
  }

  @override
  Widget build(BuildContext context) {
    final h = host;
    final (icon, cupertino) = _icon;
    final ms = h.pingMs ?? h.tcpMs;
    final name = _displayName(h);
    final subtitle = [
      if (name != null) h.address,
      if (h.name == null && h.workgroup != null) 'workgroup ${h.workgroup}',
      if (h.isSelf) 'This device',
      if (router) 'Router' else if (h.hint != null) h.hint!,
      if (h.openPorts.isNotEmpty)
        'ports ${h.openPorts.map((p) => p.port).join(', ')}',
      if (h.pingMs == null && h.tcpMs != null) 'ignores ping',
    ].join(' · ');
    return AdaptiveTile(
      icon: AdaptiveIcon(icon, cupertino),
      title: name ?? h.address,
      subtitle: subtitle.isEmpty ? null : subtitle,
      trailing: ms == null ? null : Figure(msText(ms)),
      onTap: onTap,
    );
  }
}

/// A device's name: from DNS (or mDNS) when the network knows it, else the
/// NetBIOS name a Windows machine or Samba server gave itself.
String? _displayName(LanHost h) => h.name ?? h.netbiosName;
