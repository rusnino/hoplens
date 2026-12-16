import 'dart:async';
import 'dart:math' as math;

import 'package:cupertino_ui/cupertino_ui.dart'
    show CupertinoButton, CupertinoColors, CupertinoIcons;
import 'package:material_ui/material_ui.dart';

import '../net/local_network.dart';
import '../net/run_network.dart';
import '../net/net_engine.dart';
import '../history/history_store.dart';
import '../share/report.dart';
import '../share/share_report.dart';
import '../target/ip_version.dart';
import '../ui/live.dart';
import '../ui/chart_axis.dart';
import '../ui/numbers.dart';
import '../ui/chart_semantics.dart';
import '../ui/adaptive.dart';
import '../ui/keep_awake.dart';
import 'nearby_servers.dart';
import 'public_server_picker.dart';
import 'saved_servers.dart';
import 'public_servers.dart';

/// Throughput test against a self-hosted xfr server (TCP / UDP / QUIC) or an
/// iperf3 server, such as one of the bundled public ones (TCP / UDP).
class BandwidthScreen extends StatefulWidget {
  const BandwidthScreen({
    super.key,
    required this.engine,
    this.initialServer = '',
    this.initialKind = BwServer.xfr,
    this.initialSamples,
    this.initialResult,
    this.loadServers = loadPublicServers,
  });

  final NetEngine engine;
  final String initialServer;
  final BwServer initialKind;

  /// The public iperf3 servers (the bundled snapshot).
  final Future<PublicServerList> Function() loadServers;

  /// Pre-filled state (used for screenshots).
  final List<BwProgress>? initialSamples;
  final BwSummary? initialResult;

  @override
  State<BandwidthScreen> createState() => _BandwidthScreenState();
}

class _BandwidthScreenState extends State<BandwidthScreen>
    with KeepsScreenOn, RecordsNetwork, LiveTool {
  late final _server = TextEditingController(text: widget.initialServer);

  /// IP version to reach the server over (docs/probing.md).
  IpFamily _family = IpFamily.auto;
  final _bitrate = TextEditingController(text: '100');
  final _psk = TextEditingController();

  late BwServer _kind = widget.initialKind;

  /// The public server picked, while the field still holds its address.
  PublicServer? _picked;
  BwProtocol _protocol = BwProtocol.tcp;
  BwDirection _direction = BwDirection.download;
  int _streams = 1;
  int _seconds = 10;

  BandwidthRun? _run;
  StreamSubscription<BwEvent>? _sub;
  late final List<BwProgress> _samples = [...?widget.initialSamples];
  late BwSummary? _result = widget.initialResult;
  String? _error;

  /// How long the app spent in the background during the last test.
  Duration? _away;
  bool _leftDuringTest = false;
  late final BackgroundWatch _background = BackgroundWatch(
    onLeave: () => _leftDuringTest = _run != null,
    onReturn: (_, away) {
      if (_leftDuringTest && mounted) {
        setState(() => _away = (_away ?? Duration.zero) + away);
      }
    },
  );

  bool get _running => _run != null;

  @override
  bool get liveRunning => _running;

  @override
  String get liveLabel =>
      '${_kind == BwServer.iperf3 ? 'iperf3' : 'xfr'} · ${_server.text.trim()}';

  /// "4 of 10 s · 94.2 Mbit/s", then the result.
  @override
  String get liveStatus {
    final r = _result;
    if (!_running && r != null) {
      if (r.recvMbps != null || r.sendMbps != null) {
        return [
          if (r.recvMbps != null) '↓ ${_mbps(r.recvMbps!)}',
          if (r.sendMbps != null) '↑ ${_mbps(r.sendMbps!)}',
        ].join(' · ');
      }
      final arrow = switch (_direction) {
        BwDirection.download => '↓ ',
        BwDirection.upload => '↑ ',
        BwDirection.bidir => '',
      };
      return '$arrow${_mbps(r.mbps)}';
    }
    if (!_running && _error != null) return 'Failed';
    final last = _samples.lastOrNull;
    if (last == null) return 'Connecting';
    final s = (last.elapsedMs / 1000).round();
    return '$s of $_seconds s · ${_mbps(last.mbps)}';
  }

  /// Throughput, second by second.
  @override
  List<double?> get liveSeries => [
    for (final s in _samples.skip(
      _samples.length > 60 ? _samples.length - 60 : 0,
    ))
      s.mbps,
  ];

  @override
  String get liveUnit => 'Mbit/s';

  @override
  void liveStop() => _run?.cancel();

  @override
  void initState() {
    super.initState();
    SavedServers.instance
      ..load()
      ..addListener(_changed);
    _background; // starts watching
    // The toolbar's ☆ follows the address as it is typed.
    _server.addListener(() {
      if (_picked != null && _server.text != _picked!.address) _picked = null;
      _changed();
    });
  }

  void _changed() {
    if (mounted) setState(() {});
  }

  void _setKind(BwServer kind) => setState(() {
    _kind = kind;
    _picked = null;
    if (kind == BwServer.iperf3 && _protocol == BwProtocol.quic) {
      _protocol = BwProtocol.tcp;
    }
  });

  Future<void> _pick() async {
    final s = await pickPublicServer(
      context,
      engine: widget.engine,
      load: widget.loadServers,
    );
    if (s == null || !mounted) return;
    setState(() {
      _kind = BwServer.iperf3;
      _server.text = s.address;
      _picked = s;
      if (_protocol == BwProtocol.quic ||
          (_protocol == BwProtocol.udp && !s.udp)) {
        _protocol = BwProtocol.tcp;
      }
      if (!s.reverse) _direction = BwDirection.upload;
    });
  }

  /// An xfr server that announced itself on this network.
  Future<void> _findNearby() async {
    final s = await pickNearbyServer(context, engine: widget.engine);
    if (s == null || !mounted) return;
    setState(() {
      _kind = BwServer.xfr;
      _server.text = s.address;
    });
  }

  /// Public servers (iperf3), servers nearby (xfr) and the saved ones.
  Widget _servers(BuildContext context, {required bool iperf3}) {
    final saved = SavedServers.instance;
    final apple = isApple(context);
    final tiles = [
      if (!iperf3)
        AdaptiveTile(
          icon: const AdaptiveIcon(
            Icons.wifi_find,
            CupertinoIcons.antenna_radiowaves_left_right,
          ),
          title: 'Servers nearby',
          subtitle: 'xfr servers on this network',
          onTap: _running ? null : _findNearby,
        ),
      if (iperf3)
        AdaptiveTile(
          icon: const AdaptiveIcon(Icons.public, CupertinoIcons.globe),
          title: 'Public servers',
          subtitle: _picked == null
              ? 'Free iperf3 servers around the world'
              : [
                  '${_picked!.flag} ${_picked!.city}',
                  if (_picked!.provider.isNotEmpty) _picked!.provider,
                  'ports ${_picked!.portLabel}',
                ].join(' · '),
          onTap: _running ? null : _pick,
        ),
      for (final s in saved.servers) _savedTile(context, s, apple: apple),
    ];
    if (tiles.isEmpty) return const SizedBox.shrink();
    return AdaptiveSection(
      footer: saved.servers.isEmpty
          ? null
          : 'Saved with ☆ above; kept on this phone, without the pre-shared '
                'key. Swipe or tap ★ to remove one.',
      children: tiles,
    );
  }

  Widget _savedTile(
    BuildContext context,
    SavedServer s, {
    required bool apple,
  }) {
    final saved = SavedServers.instance;
    final label = 'Remove ${s.address} from saved servers';
    final star = apple
        ? CupertinoButton(
            padding: EdgeInsets.zero,
            minimumSize: const Size(44, 44),
            onPressed: _running ? null : () => saved.remove(s),
            child: Icon(CupertinoIcons.star_fill, semanticLabel: label),
          )
        : IconButton(
            tooltip: label,
            icon: const Icon(Icons.star),
            onPressed: _running ? null : () => saved.remove(s),
          );
    return Dismissible(
      key: ValueKey('bw:${s.kindName}:${s.address}'),
      direction: _running ? DismissDirection.none : DismissDirection.endToStart,
      background: Container(
        alignment: Alignment.centerRight,
        padding: const EdgeInsets.symmetric(horizontal: 20),
        color: apple
            ? CupertinoColors.systemRed.resolveFrom(context)
            : Theme.of(context).colorScheme.error,
        child: Text(
          'Remove',
          style: TextStyle(
            color: apple
                ? CupertinoColors.white
                : Theme.of(context).colorScheme.onError,
          ),
        ),
      ),
      onDismissed: (_) => saved.remove(s),
      child: AdaptiveTile(
        icon: const AdaptiveIcon(
          Icons.dns_outlined,
          CupertinoIcons.desktopcomputer,
        ),
        title: s.address,
        subtitle: s.kindName,
        trailing: star,
        onTap: _running ? null : () => _use(s),
      ),
    );
  }

  /// ☆ in the toolbar: save the server in the field, or remove it when it
  /// is saved already (★).
  AdaptiveAction _saveAction() {
    final saved = SavedServers.instance;
    final address = _server.text.trim();
    final isSaved = address.isNotEmpty && saved.isSaved(_kind, address);
    return AdaptiveAction(
      label: isSaved ? 'Remove from saved servers' : 'Save server',
      icon: isSaved ? Icons.star : Icons.star_border,
      cupertinoIcon: isSaved ? CupertinoIcons.star_fill : CupertinoIcons.star,
      onPressed: address.isEmpty || _running
          ? null
          : () => isSaved
                ? saved.remove(SavedServer(_kind, address))
                : saved.save(_kind, address),
    );
  }

  /// A saved server fills the field and picks its kind.
  void _use(SavedServer s) {
    _setKind(s.kind);
    _server.text = s.address;
  }

  /// The port of "host:port" or "[v6]:port"; 5201 when none is given.
  static int _serverPort(String server) {
    final s = server.trim();
    final m =
        RegExp(r'^\[[^\]]+\]:(\d+)$').firstMatch(s) ??
        RegExp(r'^[^:]+:(\d+)$').firstMatch(s);
    return int.tryParse(m?.group(1) ?? '') ?? 5201;
  }

  @override
  void dispose() {
    SavedServers.instance.removeListener(_changed);
    _sub?.cancel();
    _run?.cancel();
    _run?.dispose();
    _background.dispose();
    _server.dispose();
    _bitrate.dispose();
    _psk.dispose();
    super.dispose();
  }

  /// The host part of "host", "host:port" or "[v6]:port".
  static String _serverHost(String server) {
    final s = server.trim();
    if (s.startsWith('[')) {
      final end = s.indexOf(']');
      return end > 0 ? s.substring(1, end) : s;
    }
    final colon = s.indexOf(':');
    return colon > 0 && colon == s.lastIndexOf(':') ? s.substring(0, colon) : s;
  }

  Future<void> _start() async {
    noteNetwork(widget.engine);
    FocusManager.instance.primaryFocus?.unfocus();
    final kind = _kind;
    var server = _server.text;
    // A server on the local network: explain iOS's Local Network alert first.
    final family = _family;
    try {
      final ip = await widget.engine.resolve(
        _serverHost(_server.text),
        family: family,
      );
      if (!mounted) return;
      await explainLocalNetworkOnce(context, ip);
      // iperf3, or an IP version chosen: connect to the address found, which
      // on an IPv6-only network is the NAT64 form of an IPv4 server.
      if (kind == BwServer.iperf3 || family != IpFamily.auto) {
        final port = _serverPort(_server.text);
        server = ip.contains(':') ? '[$ip]:$port' : '$ip:$port';
      }
    } catch (e) {
      // With Automatic the test itself reports an unknown host; with a
      // version chosen, a name without such an address is said here.
      if (family != IpFamily.auto) {
        if (mounted) setState(() => _error = errorText(e));
        return;
      }
    }
    if (!mounted) return;
    final BandwidthRun run;
    try {
      run = widget.engine.startBandwidth(
        kind: kind,
        server: server,
        extraPorts: _picked?.extraPorts ?? const [],
        protocol: _protocol,
        direction: _direction,
        streams: _streams,
        duration: Duration(seconds: _seconds),
        bitrateMbps: _protocol == BwProtocol.udp
            ? int.tryParse(_bitrate.text.trim())
            : null,
        psk: kind == BwServer.xfr && _psk.text.isNotEmpty ? _psk.text : null,
      );
    } catch (e) {
      setState(() => _error = _explain(errorText(e)));
      return;
    }
    setState(() {
      _run = run;
      _samples.clear();
      _result = null;
      _error = null;
      _away = null;
    });
    keepScreenOn(true);
    _sub = run.events.listen(
      (e) => setState(() {
        if (e.progress != null) _samples.add(e.progress!);
        if (e.result != null) _result = e.result;
      }),
      onError: (Object e) => setState(() => _error = _explain(errorText(e))),
      onDone: _finish,
    );
  }

  Report _report() {
    final r = _result!;
    final protocol = switch (_protocol) {
      BwProtocol.tcp => 'TCP',
      BwProtocol.udp => 'UDP',
      BwProtocol.quic => 'QUIC',
    };
    final direction = switch (_direction) {
      BwDirection.download => 'download',
      BwDirection.upload => 'upload',
      BwDirection.bidir => 'both ways',
    };
    final speeds = [
      if (r.recvMbps != null) '↓ ${_mbps(r.recvMbps!)}',
      if (r.sendMbps != null) '↑ ${_mbps(r.sendMbps!)}',
    ];
    final samples = List.of(_samples);
    return Report(
      tool: 'bandwidth',
      title: 'Bandwidth',
      target: _server.text.trim(),
      appVersion: widget.engine.appVersion,
      network: runNetwork,
      summary:
          '${speeds.isEmpty ? _mbps(r.mbps) : speeds.join(' · ')} · '
          '$protocol $direction',
      facts: [
        ('Server', _kind == BwServer.iperf3 ? 'iperf3' : 'xfr'),
        if (_picked != null)
          ('Provider', '${_picked!.city} · ${_picked!.provider}'),
        (
          'Test',
          '$protocol $direction, $_streams '
              '${_streams == 1 ? 'stream' : 'streams'}, $_seconds s',
        ),
        if (r.recvMbps != null) ('Download', _mbps(r.recvMbps!)),
        if (r.sendMbps != null) ('Upload', _mbps(r.sendMbps!)),
        if (r.recvMbps == null && r.sendMbps == null)
          ('Throughput', _mbps(r.mbps)),
        ('Transferred', _bytes(r.bytes.toInt())),
        if (r.rttMs != null) ('RTT', '${r.rttMs!.toStringAsFixed(1)} ms'),
        if (r.retransmits != null) ('Retransmits', '${r.retransmits}'),
        if (r.udpLossPct != null)
          ('UDP loss', '${r.udpLossPct!.toStringAsFixed(2)}%'),
        if (r.udpJitterMs != null)
          ('UDP jitter', '${r.udpJitterMs!.toStringAsFixed(2)} ms'),
      ],
      table: ReportTable(
        columns: const [
          ReportColumn('Time, s', numeric: true),
          ReportColumn('Mbit/s', numeric: true),
        ],
        rows: [
          for (final s in samples)
            [
              (s.elapsedMs / 1000).toStringAsFixed(1),
              s.mbps.toStringAsFixed(1),
            ],
        ],
      ),
      imageRows: 0,
      chart: Builder(
        builder: (context) {
          final theme = Theme.of(context);
          return CustomPaint(
            size: Size.infinite,
            painter: _ThroughputChart(
              values: [for (final s in samples) s.mbps],
              line: theme.colorScheme.primary,
              grid: theme.colorScheme.outlineVariant,
              label: chartLabelStyle(context),
            ),
          );
        },
      ),
      notes: [
        if (_away != null)
          'HopLens was in the background for ${awayText(_away!)} during '
              'the test.',
      ],
      json: {
        'server': _kind.name,
        'protocol': _protocol.name,
        'direction': _direction.name,
        'streams': _streams,
        'duration_s': _seconds,
        if (_picked != null)
          'public_server': {
            'host': _picked!.host,
            'city': _picked!.city,
            'country': _picked!.country,
            'provider': _picked!.provider,
          },
        'result': {
          'duration_ms': r.durationMs,
          'bytes': r.bytes.toInt(),
          'mbps': jsonMs(r.mbps),
          'download_mbps': jsonMs(r.recvMbps),
          'upload_mbps': jsonMs(r.sendMbps),
          'rtt_ms': jsonMs(r.rttMs),
          'retransmits': r.retransmits?.toInt(),
          'udp_loss_pct': jsonMs(r.udpLossPct),
          'udp_jitter_ms': jsonMs(r.udpJitterMs),
        },
        'intervals': [
          for (final s in samples)
            {'elapsed_ms': s.elapsedMs, 'mbps': jsonMs(s.mbps)},
        ],
      },
    );
  }

  void _finish() {
    if (!mounted) return;
    keepScreenOn(false);
    if (_result != null) saveToHistory(_report(), engine: widget.engine);
    _run?.dispose();
    setState(() {
      _run = null;
      _sub = null;
    });
  }

  /// Plain-language hints for the errors people actually hit.
  String _explain(String e) {
    final l = e.toLowerCase();
    if (_kind == BwServer.iperf3) {
      if (l.contains('busy')) {
        return '$e\n\nA public iperf3 server runs one test at a time. Try '
            'again in a minute, or pick another server.';
      }
      if (l.contains('not an iperf3 server')) {
        return '$e\n\nThe port answers, but not as iperf3. Is it an xfr '
            'server? Then switch to xfr.';
      }
      if (l.contains('refused') ||
          l.contains('did not answer') ||
          l.contains('timed out')) {
        return '$e\n\nIs an iperf3 server running there (`iperf3 -s`)? '
            'Public servers go offline now and then: pick another one.';
      }
      if (l.contains('udp')) {
        return '$e\n\nThe server or a firewall on the way lets TCP through '
            'but not UDP. Try TCP.';
      }
      return e;
    }
    if (l.contains('refused') ||
        l.contains('timed out') ||
        l.contains('timeout')) {
      return '$e\n\nIs an xfr server running there? Start one with '
          '`xfr serve` or the docker-xfr image, and allow TCP and UDP 5201 '
          'through the firewall.';
    }
    if (l.contains('auth') || l.contains('psk')) {
      return '$e\n\nThe server requires a matching pre-shared key (PSK).';
    }
    return e;
  }

  @override
  Widget build(BuildContext context) {
    final last = _samples.lastOrNull;
    final progress = (last?.elapsedMs ?? 0) / (_seconds * 1000);
    final iperf3 = _kind == BwServer.iperf3;

    return AdaptivePage(
      title: 'Bandwidth',
      actions: [
        ipVersionAction(
          context,
          family: _family,
          onChanged: _running ? null : (f) => setState(() => _family = f),
        ),
        _saveAction(),
        shareAction(
          context,
          enabled: _result != null && !_running,
          report: _report,
        ),
      ],
      primary: _running
          ? PrimaryAction(
              label: 'Stop',
              icon: Icons.stop,
              cupertinoIcon: CupertinoIcons.stop_fill,
              onPressed: () => _run?.cancel(),
              stop: true,
            )
          : PrimaryAction(
              label: 'Start test',
              icon: Icons.speed,
              cupertinoIcon: CupertinoIcons.speedometer,
              onPressed: _start,
            ),
      children: [
        AdaptiveSegmented<BwServer>(
          title: 'Server',
          segments: const {BwServer.xfr: 'xfr', BwServer.iperf3: 'iperf3'},
          selected: _kind,
          onChanged: _running ? null : _setKind,
        ),
        const SizedBox(height: 12),
        AdaptiveTextField(
          controller: _server,
          helper: ipVersionHelper(_family),
          enabled: !_running,
          label: iperf3 ? 'iperf3 server' : 'xfr server',
          hint: iperf3
              ? 'iperf.example.net or 192.168.1.10:5201'
              : 'nas.lan or 192.168.1.10:5201',
        ),
        _servers(context, iperf3: iperf3),
        const SizedBox(height: 12),
        _Choice<BwProtocol>(
          label: 'Protocol',
          value: _protocol,
          enabled: !_running,
          options: {
            BwProtocol.tcp: 'TCP',
            if (_picked?.udp ?? true) BwProtocol.udp: 'UDP',
            if (!iperf3) BwProtocol.quic: 'QUIC',
          },
          onChanged: (v) => setState(() => _protocol = v),
        ),
        _Choice<BwDirection>(
          label: 'Direction',
          value: _direction,
          enabled: !_running,
          options: {
            if (_picked?.reverse ?? true) BwDirection.download: 'Download',
            BwDirection.upload: 'Upload',
            if (_picked?.reverse ?? true) BwDirection.bidir: 'Both',
          },
          onChanged: (v) => setState(() => _direction = v),
        ),
        _Choice<int>(
          label: 'Streams',
          value: _streams,
          enabled: !_running,
          options: const {1: '1', 4: '4', 8: '8'},
          onChanged: (v) => setState(() => _streams = v),
        ),
        _Choice<int>(
          label: 'Duration',
          value: _seconds,
          enabled: !_running,
          options: const {5: '5 s', 10: '10 s', 30: '30 s'},
          onChanged: (v) => setState(() => _seconds = v),
        ),
        if (_protocol == BwProtocol.udp)
          Padding(
            padding: const EdgeInsets.only(top: 8),
            child: AdaptiveTextField(
              controller: _bitrate,
              enabled: !_running,
              keyboardType: TextInputType.number,
              textInputAction: TextInputAction.done,
              label: 'UDP rate',
              suffixText: 'Mbit/s',
            ),
          ),
        if (!iperf3)
          Padding(
            padding: const EdgeInsets.only(top: 8),
            child: AdaptiveTextField(
              controller: _psk,
              enabled: !_running,
              obscureText: true,
              keyboardType: TextInputType.visiblePassword,
              textInputAction: TextInputAction.done,
              label: 'Pre-shared key (optional)',
            ),
          ),
        if (_picked != null)
          Padding(
            padding: const EdgeInsets.only(top: 8),
            child: Text(
              'Run by ${_picked!.provider.isEmpty ? 'others' : _picked!.provider}. '
              'A test can move hundreds of megabytes; on mobile data that '
              'counts against your plan.',
              style: Theme.of(context).textTheme.bodySmall?.copyWith(
                color: Theme.of(context).colorScheme.onSurfaceVariant,
              ),
            ),
          ),
        const SizedBox(height: 16),
        if (_error != null) ErrorNotice(_error!, explain: false),
        if (_running || _samples.isNotEmpty || _result != null)
          _LiveCard(
            samples: _samples,
            result: _result,
            running: _running,
            progress: progress.clamp(0, 1).toDouble(),
          ),
        if (_result != null) _ResultCard(result: _result!),
        if (_away != null)
          Padding(
            padding: const EdgeInsets.only(top: 8),
            child: Text(
              'HopLens was in the background for ${awayText(_away!)} '
              'during this test, so the phone may have paused it: the '
              'result can be lower than the connection.',
              style: Theme.of(context).textTheme.bodySmall?.copyWith(
                color: Theme.of(context).colorScheme.onSurfaceVariant,
                fontStyle: FontStyle.italic,
              ),
            ),
          ),
      ],
    );
  }
}

class _Choice<T extends Object> extends StatelessWidget {
  const _Choice({
    required this.label,
    required this.value,
    required this.options,
    required this.onChanged,
    required this.enabled,
  });

  final String label;
  final T value;
  final Map<T, String> options;
  final ValueChanged<T> onChanged;
  final bool enabled;

  @override
  Widget build(BuildContext context) {
    final name = Text(label, style: Theme.of(context).textTheme.bodyMedium);
    // One choice (the server offers nothing else): just say which.
    final control = options.length < 2
        ? Text(
            '${options.values.firstOrNull ?? ''} only',
            style: Theme.of(context).textTheme.bodyMedium,
          )
        : AdaptiveSegmented<T>(
            title: label,
            segments: options,
            selected: value,
            onChanged: enabled ? onChanged : null,
          );
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 4),
      // Large text: the name above its control, which keeps the full width.
      child: largeText(context)
          ? Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [name, const SizedBox(height: 4), control],
            )
          : Row(
              children: [
                SizedBox(width: 84, child: name),
                Expanded(child: control),
              ],
            ),
    );
  }
}

String _mbps(double v) => mbpsText(v);

String _bytes(int b) {
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  var v = b.toDouble();
  var i = 0;
  while (v >= 1000 && i < units.length - 1) {
    v /= 1000;
    i++;
  }
  return '${v.toStringAsFixed(i == 0 ? 0 : 1)} ${units[i]}';
}

class _LiveCard extends StatelessWidget {
  const _LiveCard({
    required this.samples,
    required this.result,
    required this.running,
    required this.progress,
  });

  final List<BwProgress> samples;
  final BwSummary? result;
  final bool running;
  final double progress;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final headline = result?.mbps ?? samples.lastOrNull?.mbps;
    return AdaptiveCard(
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(
              result != null ? 'Average' : 'Now',
              style: theme.textTheme.labelLarge,
            ),
            Figure(
              headline == null ? '…' : _mbps(headline),
              style: theme.textTheme.displaySmall,
            ),
            const SizedBox(height: 12),
            SizedBox(
              height: 110,
              width: double.infinity,
              child: ChartSemantics(
                label: describeSeries(
                  'Throughput chart',
                  [for (final s in samples) s.mbps],
                  unit: 'Mbit/s',
                  noun: 'interval',
                ),
                child: CustomPaint(
                  painter: _ThroughputChart(
                    values: [for (final s in samples) s.mbps],
                    line: scheme.primary,
                    grid: scheme.outlineVariant,
                    label: chartLabelStyle(context),
                    textScaler: chartTextScaler(context),
                  ),
                ),
              ),
            ),
            if (running) ...[
              const SizedBox(height: 12),
              LinearProgressIndicator(value: progress),
            ],
          ],
        ),
      ),
    );
  }
}

class _ResultCard extends StatelessWidget {
  const _ResultCard({required this.result});

  final BwSummary result;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final r = result;
    final rows = <(String, String)>[
      if (r.sendMbps != null) ('Upload', _mbps(r.sendMbps!)),
      if (r.recvMbps != null) ('Download', _mbps(r.recvMbps!)),
      ('Transferred', _bytes(r.bytes.toInt())),
      ('Duration', '${(r.durationMs / 1000).toStringAsFixed(1)} s'),
      if (r.rttMs != null) ('RTT', msText(r.rttMs)),
      if (r.retransmits != null) ('Retransmits', '${r.retransmits}'),
      if (r.udpLossPct != null) ('UDP loss', lossText(r.udpLossPct!)),
      if (r.udpJitterMs != null) ('UDP jitter', msText(r.udpJitterMs)),
    ];
    return AdaptiveCard(
      margin: const EdgeInsets.only(top: 12),
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          children: [
            for (final (label, value) in rows)
              Padding(
                padding: const EdgeInsets.symmetric(vertical: 4),
                child: Row(
                  children: [
                    Expanded(
                      child: Text(label, style: theme.textTheme.bodyMedium),
                    ),
                    Figure(value, style: theme.textTheme.titleSmall),
                  ],
                ),
              ),
          ],
        ),
      ),
    );
  }
}

/// Throughput per interval as a line with a labelled max.
/// Throughput over the test as a line, with a Y axis in Mbit/s (Gbit/s
/// from 1000).
class _ThroughputChart extends CustomPainter {
  _ThroughputChart({
    required this.values,
    required this.line,
    required this.grid,
    required this.label,
    this.textScaler = TextScaler.noScaling,
  });

  final List<double> values;
  final Color line;
  final Color grid;
  final TextStyle label;
  final TextScaler textScaler;

  @override
  void paint(Canvas canvas, Size size) {
    final top = niceCeiling(values.fold<double>(0, math.max) * 1.05);
    final plot = paintYAxis(
      canvas,
      size,
      top: top,
      unit: 'Mbit/s',
      style: label,
      grid: grid,
      textScaler: textScaler,
    );
    if (values.isEmpty) return;
    final n = math.max(values.length, 2);
    final path = Path();
    for (var i = 0; i < values.length; i++) {
      final x = plot.left + plot.width * i / (n - 1);
      final y = plot.bottom - plot.height * (values[i] / top);
      i == 0 ? path.moveTo(x, y) : path.lineTo(x, y);
    }
    canvas.drawPath(
      path,
      Paint()
        ..color = line
        ..style = PaintingStyle.stroke
        ..strokeWidth = 2.5
        ..strokeJoin = StrokeJoin.round,
    );
  }

  @override
  bool shouldRepaint(_ThroughputChart old) => true;
}
