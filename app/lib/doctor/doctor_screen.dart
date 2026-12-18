import 'dart:async';
import 'dart:convert';

import 'package:clock/clock.dart';
import 'package:cupertino_ui/cupertino_ui.dart'
    show CupertinoColors, CupertinoIcons;
import 'package:material_ui/material_ui.dart';

import '../about/report_problem.dart' show DeviceInfo, readDevice;
import '../history/history_store.dart';
import '../net/local_network.dart';
import '../net/net_engine.dart';
import '../net/path_verdict.dart';
import '../net/run_network.dart';
import '../share/report.dart';
import '../share/share_report.dart';
import '../ui/adaptive.dart';
import '../ui/numbers.dart';
import '../ui/verdict_card.dart';
import 'doctor_baseline.dart';

/// "Why doesn't it work": the network checked layer by layer — interfaces,
/// gateway, internet, DNS, the web (captive portal, clock, HTTPS
/// interception), IPv6, path MTU and, optionally, one host — with the first
/// layer that breaks named and what to do about it; and what changed since
/// a run saved while it worked. The Rust core (`hoplens-doctor`) runs the
/// checks, as `hoplens doctor` does in a terminal (docs/doctor.md).
class DoctorScreen extends StatefulWidget {
  const DoctorScreen({
    super.key,
    required this.engine,
    this.initialTarget = '',
    this.autoStart = false,
  });

  final NetEngine engine;

  /// A host to check at the end: "example.com", "mail.example.com:993".
  final String initialTarget;

  /// Check at once (Overview, History).
  final bool autoStart;

  @override
  State<DoctorScreen> createState() => _DoctorScreenState();
}

class _DoctorScreenState extends State<DoctorScreen> with RecordsNetwork {
  late final TextEditingController _target = TextEditingController(
    text: widget.initialTarget,
  );
  late final List<DoctorLayer> _layers = widget.engine.doctorLayers;
  final _baseline = DoctorBaseline.instance;

  bool _busy = false;
  String? _running;
  final _done = <String>{};
  String? _error;
  DoctorReport? _report;
  DateTime? _ranAt;
  StreamSubscription<DoctorEvent>? _sub;

  @override
  void initState() {
    super.initState();
    _baseline.addListener(_changed);
    _baseline.load();
    if (widget.autoStart) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _check();
      });
    }
  }

  void _changed() => setState(() {});

  @override
  void dispose() {
    _sub?.cancel();
    _baseline.removeListener(_changed);
    _target.dispose();
    super.dispose();
  }

  Future<void> _check() async {
    FocusManager.instance.primaryFocus?.unfocus();
    noteNetwork(widget.engine);
    unawaited(_sub?.cancel());
    _sub = null;
    final now = clock.now();
    setState(() {
      _busy = true;
      _running = null;
      _done.clear();
      _error = null;
      _report = null;
      _ranAt = now;
    });
    // The system's name for the JSON; never worth waiting for.
    final device = await readDevice()
        .then<DeviceInfo?>((d) => d)
        .timeout(const Duration(milliseconds: 500), onTimeout: () => null);
    if (!mounted) return;
    final target = _target.text.trim();
    _sub = widget.engine
        .doctor(
          target: target.isEmpty ? null : target,
          time: doctorTime(now),
          os: device?.system ?? (isApple(context) ? 'iOS' : 'Android'),
        )
        .listen(
          (e) {
            if (!mounted) return;
            setState(() {
              if (e.layer case final l?) {
                if (_running != null) _done.add(_running!);
                _running = l;
              }
              if (e.report case final r?) {
                _report = r;
                _busy = false;
                _running = null;
              }
            });
            if (e.report case final r?) {
              verdictHaptic(context, [_severity(r.verdictStatus)]);
              saveToHistory(_shared(r), engine: widget.engine);
            }
          },
          onError: (Object e) {
            if (!mounted) return;
            setState(() {
              _error = errorText(e);
              _busy = false;
              _running = null;
            });
          },
          onDone: () {
            if (mounted && _busy) setState(() => _busy = false);
          },
        );
  }

  List<DoctorChange>? _changes(DoctorReport r) {
    final saved = _baseline.json;
    if (saved == null) return null;
    try {
      return widget.engine.doctorChanges(saved, r.json);
    } catch (_) {
      return null;
    }
  }

  String get _status {
    if (_busy) {
      final title = _layers
          .where((l) => l.id == _running)
          .map((l) => l.title.toLowerCase())
          .firstOrNull;
      return title == null ? 'Starting…' : 'Checking $title…';
    }
    if (_error != null) return 'The check failed';
    final r = _report;
    if (r == null) {
      return 'Every layer of the network, and the first that breaks';
    }
    final took = r.steps.fold<double>(0, (t, s) => t + s.elapsedMs);
    return '${r.steps.length} layers checked in ${(took / 1000).toStringAsFixed(1)} s';
  }

  Report _shared(DoctorReport r) {
    final v = doctorVerdict(r);
    final changes = _changes(r);
    Object? json;
    try {
      json = jsonDecode(r.json);
    } on FormatException {
      json = null;
    }
    return Report(
      tool: 'doctor',
      title: 'Network doctor',
      target: _target.text.trim().isEmpty
          ? 'this network'
          : _target.text.trim(),
      appVersion: widget.engine.appVersion,
      network: runNetwork,
      time: _ranAt,
      summary: v.headline,
      facts: [
        ('Verdict', r.verdictText),
        for (final s in r.steps)
          (s.title, '${statusWord(s.status)}: ${s.summary}'),
        if (r.dnsServers.isNotEmpty) ('DNS servers', r.dnsServers.join(', ')),
        if (r.asn case final a?) ('Provider', a),
        if (changes != null && _baseline.time != null)
          (
            'Since ${doctorTime(_baseline.time!)}',
            changes.isEmpty
                ? 'nothing changed'
                : [
                    for (final c in changes)
                      '${c.what}: ${c.before} → ${c.after}',
                  ].join('; '),
          ),
      ],
      json: {
        'doctor': ?json,
        if (changes != null)
          'changes': [
            for (final c in changes)
              {'what': c.what, 'before': c.before, 'after': c.after},
          ],
      },
    );
  }

  @override
  Widget build(BuildContext context) {
    final r = _report;
    return AdaptivePage(
      title: 'Network doctor',
      actions: [
        shareAction(
          context,
          enabled: r != null && !_busy,
          report: () => _shared(_report!),
        ),
      ],
      primary: PrimaryAction(
        label: r == null && _error == null ? 'Check' : 'Check again',
        icon: r == null && _error == null
            ? Icons.health_and_safety_outlined
            : Icons.refresh,
        cupertinoIcon: r == null && _error == null
            ? CupertinoIcons.heart
            : CupertinoIcons.arrow_clockwise,
        onPressed: _busy ? null : _check,
      ),
      children: [
        AdaptiveTextField(
          controller: _target,
          enabled: !_busy,
          label: 'A host to check too (optional)',
          hint: 'example.com, mail.example.com:993',
          keyboardType: TextInputType.url,
          textInputAction: TextInputAction.go,
          onSubmitted: (_) => _busy ? null : _check(),
        ),
        const SizedBox(height: 12),
        StatusLine(text: _status, busy: _busy),
        if (_error != null) ErrorNotice(_error!),
        if (_busy) _progress(context),
        if (r != null && !_busy) ..._results(context, r),
        if (r == null && !_busy && _error == null)
          AdaptiveSection(
            footer:
                'Interfaces, the router, the internet, DNS, the web (a '
                'captive portal, the clock, HTTPS interception), IPv6 and '
                'the path MTU, in that order: the first layer that fails is '
                'the cause, and the ones above it fail with it.',
            children: [
              for (final l in _layers)
                AdaptiveTile(
                  icon: const AdaptiveIcon(
                    Icons.radio_button_unchecked,
                    CupertinoIcons.circle,
                  ),
                  title: l.title,
                ),
            ],
          ),
      ],
    );
  }

  Widget _progress(BuildContext context) => AdaptiveSection(
    children: [
      for (final l in _layers)
        if (l.id != 'target' || _target.text.trim().isNotEmpty)
          AdaptiveTile(
            icon: _done.contains(l.id)
                ? const AdaptiveIcon(Icons.check, CupertinoIcons.checkmark_alt)
                : const AdaptiveIcon(
                    Icons.radio_button_unchecked,
                    CupertinoIcons.circle,
                  ),
            title: l.title,
            trailing: l.id == _running ? const AdaptiveSpinner() : null,
          ),
    ],
  );

  List<Widget> _results(BuildContext context, DoctorReport r) {
    final changes = _changes(r);
    final since = _baseline.time;
    return [
      VerdictCard(doctorVerdict(r)),
      AdaptiveSection(
        header: 'Layers',
        footer: 'Tap a layer for what was seen and what to do.',
        children: [
          for (final s in r.steps)
            Semantics(
              label: statusWord(s.status),
              child: AdaptiveTile(
                icon: _statusIcon(context, s.status),
                title: s.title,
                subtitle: s.summary,
                onTap: () => pushPage(
                  context,
                  title: s.title,
                  builder: (_) => _LayerPage(step: s),
                ),
              ),
            ),
        ],
      ),
      if (changes != null && since != null)
        AdaptiveSection(
          header: 'Since ${doctorTime(since)}',
          footer:
              'Compared with the run saved when the network worked: '
              'addresses, VPN, router, DNS servers, provider, the clock, '
              'and every layer whose result changed.',
          headerAction: SectionAction(
            label: 'Forget',
            semanticLabel: 'Forget the saved run',
            onPressed: _baseline.forget,
          ),
          children: [
            if (changes.isEmpty)
              const AdaptiveTile(title: 'Nothing changed since then')
            else
              for (final c in changes)
                AdaptiveTile(
                  title: c.what,
                  subtitle: 'Then: ${c.before}\nNow: ${c.after}',
                ),
          ],
        ),
      AdaptiveSection(
        footer: since == null
            ? 'Save a run while the network works: a later check then '
                  'says what changed since. Kept on this phone.'
            : 'Kept on this phone; saving replaces the run of '
                  '${doctorTime(since)}.',
        children: [
          AdaptiveTile(
            icon: const AdaptiveIcon(
              Icons.bookmark_add_outlined,
              CupertinoIcons.bookmark,
            ),
            title: 'Save as when it worked',
            onTap: () async {
              await _baseline.save(r.json, _ranAt ?? clock.now());
              if (context.mounted) {
                showNotice(context, 'Saved as when it worked');
              }
            },
            chevron: false,
          ),
        ],
      ),
      AdaptiveSection(
        header: 'This device',
        children: [
          for (final i in r.interfaces)
            AdaptiveTile(title: 'Interface', subtitle: i),
          if (r.vpn.isNotEmpty)
            AdaptiveTile(title: 'VPN', subtitle: r.vpn.join(', ')),
          if (r.gateway case final g?) _row(context, 'Router', g),
          if (r.dnsServers.isNotEmpty)
            AdaptiveTile(
              title: 'DNS servers',
              subtitle: r.dnsServers.join(', '),
            ),
          if (r.publicV4 case final a?) _row(context, 'Public IPv4', a),
          if (r.publicV6 case final a?)
            AdaptiveTile(title: 'Public IPv6', subtitle: a),
          if (r.asn case final a?) AdaptiveTile(title: 'Provider', subtitle: a),
          if (r.clock case final c?) AdaptiveTile(title: 'Clock', subtitle: c),
        ],
      ),
    ];
  }
}

/// A layer's whole result: what was seen and what to do.
class _LayerPage extends StatelessWidget {
  const _LayerPage({required this.step});

  final DoctorStep step;

  @override
  Widget build(BuildContext context) => AdaptivePage(
    title: step.title,
    children: [
      VerdictCard(
        PathVerdict(
          severity: _severity(step.status),
          headline: statusWord(step.status),
          detail: step.summary,
        ),
      ),
      if (step.advice case final a?)
        AdaptiveSection(
          header: 'What to do',
          children: [AdaptiveTile(title: a)],
        ),
      if (step.details.isNotEmpty)
        AdaptiveSection(
          header: 'Also seen',
          children: [for (final d in step.details) AdaptiveTile(title: d)],
        ),
      AdaptiveSection(
        children: [
          AdaptiveTile(title: 'Took', trailing: Figure(msText(step.elapsedMs))),
        ],
      ),
    ],
  );
}

Severity _severity(String status) => switch (status) {
  'ok' => Severity.good,
  'warn' => Severity.warning,
  'fail' => Severity.problem,
  _ => Severity.info,
};

/// "OK", "Warning", "Fails", "Skipped", "Note".
String statusWord(String status) => switch (status) {
  'ok' => 'OK',
  'warn' => 'Warning',
  'fail' => 'Fails',
  'skip' => 'Skipped',
  _ => 'Note',
};

AdaptiveIcon _statusIcon(BuildContext context, String status) {
  final apple = isApple(context);
  final theme = Theme.of(context);
  return switch (status) {
    'ok' => AdaptiveIcon(
      Icons.check_circle,
      CupertinoIcons.check_mark_circled_solid,
      color: apple
          ? CupertinoColors.systemGreen.resolveFrom(context)
          : Colors.green.shade700,
    ),
    'warn' => AdaptiveIcon(
      Icons.warning,
      CupertinoIcons.exclamationmark_triangle_fill,
      color: apple
          ? CupertinoColors.systemOrange.resolveFrom(context)
          : Colors.amber.shade800,
    ),
    'fail' => AdaptiveIcon(
      Icons.error,
      CupertinoIcons.exclamationmark_circle_fill,
      color: apple
          ? CupertinoColors.systemRed.resolveFrom(context)
          : theme.colorScheme.error,
    ),
    'skip' => AdaptiveIcon(
      Icons.remove_circle_outline,
      CupertinoIcons.minus_circle,
      color: apple
          ? CupertinoColors.secondaryLabel.resolveFrom(context)
          : theme.colorScheme.onSurfaceVariant,
    ),
    _ => const AdaptiveIcon(Icons.info, CupertinoIcons.info_circle_fill),
  };
}

/// The verdict as a card: the layer that breaks, or that nothing does.
PathVerdict doctorVerdict(DoctorReport r) {
  final layer = r.verdictLayer;
  final headline = switch ((r.verdictStatus, layer)) {
    ('fail', 'interfaces') => 'No network connection',
    ('fail', 'gateway') => 'No way past the router',
    ('fail', 'internet') => 'No internet',
    ('fail', 'dns') => 'DNS fails',
    ('fail', 'web') => 'The web is blocked',
    ('fail', 'target') => 'The host fails',
    ('fail', _) => 'Something fails',
    ('warn', _) => 'Works, with something to look at',
    _ => 'No problem found',
  };
  // The core's sentence starts with what the headline says already: "No
  // problem found: this device…", "DNS: the system's DNS server…".
  var detail = r.verdictText;
  final title = r.steps
      .where((s) => s.layer == layer)
      .map((s) => s.title)
      .firstOrNull;
  for (final lead in ['No problem found: ', if (title != null) '$title: ']) {
    if (detail.startsWith(lead)) {
      detail = detail.substring(lead.length);
      detail = detail.isEmpty
          ? detail
          : detail[0].toUpperCase() + detail.substring(1);
      break;
    }
  }
  return PathVerdict(
    severity: _severity(r.verdictStatus),
    headline: headline,
    detail: detail,
  );
}

/// "2026-12-19 10:15 +0500", as `hoplens doctor` writes the time.
String doctorTime(DateTime t) {
  String two(int v) => v.toString().padLeft(2, '0');
  final o = t.timeZoneOffset;
  final m = o.inMinutes.abs();
  return '${t.year}-${two(t.month)}-${two(t.day)} '
      '${two(t.hour)}:${two(t.minute)} '
      '${o.isNegative ? '-' : '+'}${two(m ~/ 60)}${two(m % 60)}';
}

Widget _row(BuildContext context, String title, String value) =>
    largeText(context) || value.length > 16
    ? AdaptiveTile(title: title, subtitle: value)
    : AdaptiveTile(title: title, trailing: Text(value));
