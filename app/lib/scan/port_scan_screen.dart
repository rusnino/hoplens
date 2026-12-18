import 'dart:async';

import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoIcons;
import 'package:material_ui/material_ui.dart';

import '../history/history_store.dart';
import '../net/local_network.dart';
import '../net/run_network.dart';
import '../net/net_engine.dart';
import '../share/report.dart';
import '../share/share_report.dart';
import '../target/ip_version.dart';
import '../tls/tls_screen.dart';
import '../tls/tls_text.dart';
import '../ui/live.dart';
import '../ui/numbers.dart';
import '../ui/adaptive.dart';
import 'scan_notice.dart';

/// Which ports a scan covers.
enum PortSet {
  common('Common'),
  wellKnown('1–1024'),
  custom('Custom');

  const PortSet(this.label);

  final String label;
}

/// TCP connect scan of one host. The Rust core caps concurrency and rate and
/// reports open ports as it finds them; it never starts on its own.
class PortScanScreen extends StatefulWidget {
  const PortScanScreen({
    super.key,
    required this.engine,
    this.initialHost = '192.168.1.1',
    this.family = IpFamily.auto,
    this.initialSet = PortSet.common,
    this.initialSpec = '22, 80, 443, 8000-8100',
  });

  final NetEngine engine;
  final String initialHost;

  /// IP version to probe [initialHost] over (chosen on the target screen).
  final IpFamily family;
  final PortSet initialSet;
  final String initialSpec;

  @override
  State<PortScanScreen> createState() => _PortScanScreenState();
}

enum _Phase { idle, running, done, stopped, failed }

class _PortScanScreenState extends State<PortScanScreen>
    with RecordsNetwork, LiveTool {
  /// IP version for the host typed here (the target screen passes its own).
  late IpFamily _family = widget.family;

  late final TextEditingController _host = TextEditingController(
    text: widget.initialHost,
  );
  late final TextEditingController _spec = TextEditingController(
    text: widget.initialSpec,
  );
  late PortSet _set = widget.initialSet;
  _Phase _phase = _Phase.idle;

  @override
  bool get liveRunning => _phase == _Phase.running;

  @override
  String get liveLabel => 'Port scan · ${_host.text.trim()}';

  @override
  String get liveStatus => _status;

  @override
  void liveStop() => _stop();
  String? _target;
  String? _error;
  int _total = 0;
  PortScanEvent? _last;
  final List<OpenPort> _open = [];

  /// What the open web and TLS ports answered, by port.
  final Map<int, PortWeb> _web = {};
  StreamSubscription<PortScanEvent>? _sub;
  int _run = 0;

  @override
  void dispose() {
    _run++;
    _sub?.cancel();
    _host.dispose();
    _spec.dispose();
    super.dispose();
  }

  Future<void> _start() async {
    noteNetwork(widget.engine);
    FocusScope.of(context).unfocus();
    final run = ++_run;
    await _sub?.cancel();
    _sub = null;
    if (!mounted || !await confirmScanOnce(context)) return;
    if (!mounted || run != _run) return;
    setState(() {
      _open.clear();
      _web.clear();
      _last = null;
      _error = null;
      _target = null;
      _total = 0;
      _phase = _Phase.running;
    });
    try {
      final ports = switch (_set) {
        PortSet.common => await widget.engine.commonPorts(),
        PortSet.wellKnown => [for (var p = 1; p <= 1024; p++) p],
        PortSet.custom => await widget.engine.parsePorts(_spec.text),
      };
      final ip = await widget.engine.resolve(_host.text, family: _family);
      if (!mounted || run != _run) return;
      await explainLocalNetworkOnce(context, ip);
      if (!mounted || run != _run) return;
      setState(() {
        _target = ip;
        _total = ports.length;
      });
      _sub = widget.engine
          .scanPorts(ip, ports, host: _host.text.trim())
          .listen(
            (e) {
              if (!mounted || run != _run) return;
              setState(() {
                _last = e;
                if (e.openPort case final p?) {
                  _open
                    ..add(p)
                    ..sort((a, b) => a.port.compareTo(b.port));
                }
                if (e.web case final w?) _web[w.port] = w;
              });
            },
            onError: (Object e) => _fail(run, e),
            onDone: () {
              if (mounted && run == _run && _phase == _Phase.running) {
                setState(() => _phase = _Phase.done);
                saveToHistory(_report(), engine: widget.engine);
              }
            },
          );
    } catch (e) {
      _fail(run, e);
    }
  }

  void _fail(int run, Object e) {
    if (!mounted || run != _run) return;
    setState(() {
      _phase = _Phase.failed;
      _error = errorText(e);
    });
  }

  void _stop() {
    _run++;
    _sub?.cancel();
    _sub = null;
    setState(() => _phase = _Phase.stopped);
    if (_last != null) saveToHistory(_report(), engine: widget.engine);
  }

  String get _status {
    final target = _target ?? _host.text.trim();
    final e = _last;
    final done = e?.done ?? 0;
    final open = e?.open ?? 0;
    return switch (_phase) {
      _Phase.idle => 'Which TCP ports of the host accept connections',
      _Phase.running when _total == 0 => 'Preparing the scan…',
      _Phase.running when (e?.webPending ?? 0) > 0 =>
        '$open open · asking ${e!.webPending} web and TLS '
            '${e.webPending == 1 ? 'port' : 'ports'} what they are…',
      _Phase.running =>
        'Scanning $target · $done of $_total ports'
            '${open > 0 ? ' · $open open' : ''}',
      _Phase.done => [
        '$open open',
        '${e?.closed ?? 0} closed',
        '${e?.filtered ?? 0} no answer',
        if ((e?.unreachable ?? 0) > 0) '${e!.unreachable} unreachable',
      ].join(' · '),
      _Phase.stopped => 'Stopped after $done of $_total ports',
      _Phase.failed => 'Port scan failed',
    };
  }

  Report _report() {
    final e = _last;
    return Report(
      tool: 'ports',
      title: 'Port scan',
      target: _host.text.trim(),
      appVersion: widget.engine.appVersion,
      network: runNetwork,
      summary: _status,
      facts: [
        if (_target != null) ('Address', _target!),
        (
          'Ports',
          _set == PortSet.custom
              ? '${_spec.text.trim()} ($_total)'
              : '${_set.label} ($_total)',
        ),
        ('Result', _status),
      ],
      table: ReportTable(
        columns: const [
          ReportColumn('Port', numeric: true),
          ReportColumn('Service'),
          ReportColumn('Banner', wide: true),
          ReportColumn('Web and TLS', wide: true),
          ReportColumn('RTT, ms', numeric: true),
        ],
        rows: [
          for (final p in _open)
            [
              '${p.port}',
              p.service ?? '',
              p.banner ?? '',
              _webLines(_web[p.port]).join(' · '),
              reportMs(p.rttMs),
            ],
        ],
      ),
      json: {
        'address': _target,
        'ports_scanned': e?.done ?? 0,
        'ports_planned': _total,
        'closed': e?.closed ?? 0,
        'no_answer': e?.filtered ?? 0,
        'unreachable': e?.unreachable ?? 0,
        'open': [
          for (final p in _open)
            {
              'port': p.port,
              'service': p.service,
              'banner': p.banner,
              'rtt_ms': jsonMs(p.rttMs),
              if (_web[p.port] case final w?) ...{
                if (w.status != null)
                  'http': {
                    'status': w.status,
                    'server': w.server,
                    'location': w.location,
                  },
                if (w.tls case final t?)
                  'tls': {
                    'verdict': t.verdict,
                    'version': t.version,
                    'subject': t.chain.firstOrNull?.subject,
                    'names': t.chain.firstOrNull?.names,
                    'issuer': t.chain.firstOrNull?.issuer,
                    'not_after': switch (t.chain.firstOrNull) {
                      final c? => isoDate(c.notAfter),
                      null => null,
                    },
                    'days_left': t.daysLeft,
                  },
              },
            },
        ],
      },
    );
  }

  /// The TLS check of [target] ("host" or "host:port"), on its own page.
  void _openTls(BuildContext context, String target) => pushPage<void>(
    context,
    title: 'TLS check',
    builder: (_) => TlsCheckScreen(
      engine: widget.engine,
      initialTarget: target,
      family: _family,
      autoStart: true,
    ),
  );

  /// Copy host:port; for a TLS port (or one that answered with a
  /// certificate) also its TLS check.
  void _portActions(BuildContext context, int port) {
    final address = _hostPort(_target ?? _host.text.trim(), port);
    final tls = _web[port]?.tls != null || isTlsPort(port);
    if (!tls) {
      copyWithNotice(context, address);
      return;
    }
    // The name typed, when there was one: it is what the certificate is for.
    final typed = _host.text.trim();
    final target = _hostPort(typed.isEmpty ? (_target ?? '') : typed, port);
    showActionSheet(
      context,
      title: address,
      actions: [
        SheetAction(
          label: 'TLS check',
          icon: Icons.verified_user,
          cupertinoIcon: CupertinoIcons.lock_shield,
          onPressed: () => _openTls(context, target),
        ),
        SheetAction(
          label: 'Copy host:port',
          icon: Icons.copy,
          cupertinoIcon: CupertinoIcons.doc_on_doc,
          onPressed: () => copyWithNotice(context, address),
        ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final running = _phase == _Phase.running;
    final embedded = EmbeddedPage.of(context);
    final e = _last;
    final silent =
        _phase == _Phase.done &&
        e != null &&
        e.open == 0 &&
        e.closed == 0 &&
        e.filtered > 0;

    return AdaptivePage(
      title: 'Port scan',
      actions: [
        if (!embedded)
          ipVersionAction(
            context,
            family: _family,
            onChanged: running ? null : (f) => setState(() => _family = f),
          ),
        shareAction(
          context,
          enabled: _last != null && !running,
          report: _report,
        ),
      ],
      primary: running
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
        // On a target's page: its certificate, without a scan first.
        if (embedded)
          AdaptiveSection(
            children: [
              AdaptiveTile(
                icon: const AdaptiveIcon(
                  Icons.verified_user,
                  CupertinoIcons.lock_shield,
                ),
                title: 'TLS check',
                subtitle: 'Certificate, trust and interception on port 443',
                onTap: () => _openTls(context, _host.text.trim()),
              ),
            ],
          ),
        if (!embedded) ...[
          AdaptiveTextField(
            controller: _host,
            helper: ipVersionHelper(_family),
            enabled: !running,
            label: 'Host or IP address',
            onSubmitted: (_) => running ? null : _start(),
          ),
          const SizedBox(height: 12),
        ],
        AdaptiveSegmented<PortSet>(
          title: 'Ports',
          segments: {for (final s in PortSet.values) s: s.label},
          selected: _set,
          onChanged: running ? null : (s) => setState(() => _set = s),
        ),
        if (_set == PortSet.custom) ...[
          const SizedBox(height: 12),
          AdaptiveTextField(
            controller: _spec,
            enabled: !running,
            label: 'Ports, e.g. 22, 80, 8000-8100',
            onSubmitted: (_) => running ? null : _start(),
          ),
        ],
        const ScanReminder(),
        StatusLine(text: _status, busy: running),
        if (_error != null) ErrorNotice(_error!),
        if (silent)
          const _Note(
            'No port answered: the host is down, or a firewall drops '
            'connection attempts.',
          ),
        if (_open.isNotEmpty)
          AdaptiveSection(
            header: 'Open ports',
            footer:
                'Web and TLS ports are asked what they are once the scan '
                'is done: the server’s name and, over TLS, its '
                'certificate. Tap a port to copy host:port or check its '
                'TLS.',
            children: [
              for (final p in _open)
                AdaptiveTile(
                  icon: const AdaptiveIcon(
                    Icons.lock_open,
                    CupertinoIcons.lock_open,
                  ),
                  title: p.service == null
                      ? '${p.port}'
                      : '${p.port} · ${p.service}',
                  subtitle: switch ([?p.banner, ..._webLines(_web[p.port])]) {
                    [] => null,
                    final lines => lines.join('\n'),
                  },
                  trailing: Figure(msText(p.rttMs)),
                  onTap: () => _portActions(context, p.port),
                ),
            ],
          ),
      ],
    );
  }
}

/// "192.0.2.1:22", "[2001:db8::1]:22".
String _hostPort(String host, int port) =>
    host.contains(':') ? '[$host]:$port' : '$host:$port';

/// A web or TLS port's answer in a line or two: "HTTP 301 to
/// https://example.com/ · nginx", "Not trusted · OpenWrt · self-signed ·
/// 3370 days left".
List<String> _webLines(PortWeb? w) {
  if (w == null) return const [];
  return [
    if (w.status case final status?)
      [
        w.location == null ? 'HTTP $status' : 'HTTP $status to ${w.location}',
        ?w.server,
      ].join(' · '),
    if (w.tls case final t?) [?tlsFlag(t), tlsLine(t)].join(' · '),
  ];
}

class _Note extends StatelessWidget {
  const _Note(this.text);

  final String text;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Padding(
      padding: const EdgeInsets.only(bottom: 12),
      child: Text(
        text,
        style: theme.textTheme.bodyMedium?.copyWith(
          color: theme.colorScheme.onSurfaceVariant,
        ),
      ),
    );
  }
}
