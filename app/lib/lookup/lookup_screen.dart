import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../net/net_engine.dart';

enum LookupMode { dns, asn, whois }

/// DNS records, origin AS and WHOIS for a domain, IP or AS number.
class LookupScreen extends StatefulWidget {
  const LookupScreen({
    super.key,
    required this.engine,
    this.initialQuery = 'cloudflare.com',
    this.initialMode = LookupMode.dns,
    this.initialType = 'A',
    this.autoRun = false,
  });

  final NetEngine engine;
  final String initialQuery;
  final LookupMode initialMode;
  final String initialType;

  /// Run the lookup immediately (used for screenshots).
  final bool autoRun;

  @override
  State<LookupScreen> createState() => _LookupScreenState();
}

class _LookupScreenState extends State<LookupScreen> {
  late final TextEditingController _query = TextEditingController(
    text: widget.initialQuery,
  );
  late LookupMode _mode = widget.initialMode;
  late String _type = widget.initialType;
  bool _busy = false;
  String? _error;
  int _run = 0;

  DnsResult? _dns;
  AsnResult? _asn;
  String? _asnIp;
  bool _asnNone = false;
  List<WhoisPart>? _whois;

  @override
  void initState() {
    super.initState();
    if (widget.autoRun) _lookup();
  }

  @override
  void dispose() {
    _run++;
    _query.dispose();
    super.dispose();
  }

  bool _looksLikeIp(String s) =>
      RegExp(r'^\d{1,3}(\.\d{1,3}){3}$').hasMatch(s) || s.contains(':');

  Future<void> _lookup() async {
    final q = _query.text.trim();
    if (q.isEmpty) return;
    FocusManager.instance.primaryFocus?.unfocus();
    final run = ++_run;
    setState(() {
      _busy = true;
      _error = null;
      _dns = null;
      _asn = null;
      _asnIp = null;
      _asnNone = false;
      _whois = null;
    });
    try {
      switch (_mode) {
        case LookupMode.dns:
          final r = await widget.engine.dnsQuery(q, _type);
          if (run == _run) _dns = r;
        case LookupMode.asn:
          final ip = _looksLikeIp(q) ? q : await widget.engine.resolve(q);
          final r = await widget.engine.asn(ip);
          if (run == _run) {
            _asnIp = ip;
            _asn = r;
            _asnNone = r == null;
          }
        case LookupMode.whois:
          final r = await widget.engine.whois(q);
          if (run == _run) _whois = r;
      }
    } catch (e) {
      if (run == _run) _error = errorText(e);
    }
    if (mounted && run == _run) setState(() => _busy = false);
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Scaffold(
      appBar: AppBar(title: const Text('DNS / WHOIS / ASN')),
      body: ListView(
        padding: const EdgeInsets.all(16),
        children: [
          SegmentedButton<LookupMode>(
            segments: const [
              ButtonSegment(value: LookupMode.dns, label: Text('DNS')),
              ButtonSegment(value: LookupMode.asn, label: Text('ASN')),
              ButtonSegment(value: LookupMode.whois, label: Text('WHOIS')),
            ],
            selected: {_mode},
            showSelectedIcon: false,
            onSelectionChanged: (s) => setState(() => _mode = s.first),
          ),
          const SizedBox(height: 16),
          TextField(
            controller: _query,
            keyboardType: TextInputType.url,
            autocorrect: false,
            textInputAction: TextInputAction.search,
            decoration: InputDecoration(
              labelText: switch (_mode) {
                LookupMode.dns => 'Domain (or IP for PTR)',
                LookupMode.asn => 'IP address or host',
                LookupMode.whois => 'Domain, IP or AS number',
              },
              border: const OutlineInputBorder(),
              suffixIcon: _busy
                  ? const Padding(
                      padding: EdgeInsets.all(14),
                      child: SizedBox.square(
                        dimension: 20,
                        child: CircularProgressIndicator(strokeWidth: 2),
                      ),
                    )
                  : IconButton(
                      icon: const Icon(Icons.search),
                      tooltip: 'Look up',
                      onPressed: _lookup,
                    ),
            ),
            onSubmitted: (_) => _lookup(),
          ),
          if (_mode == LookupMode.dns) ...[
            const SizedBox(height: 12),
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: [
                for (final t in widget.engine.dnsRecordTypes)
                  ChoiceChip(
                    label: Text(t),
                    selected: _type == t,
                    visualDensity: VisualDensity.compact,
                    onSelected: (_) {
                      setState(() => _type = t);
                      if (_query.text.trim().isNotEmpty) _lookup();
                    },
                  ),
              ],
            ),
          ],
          const SizedBox(height: 16),
          if (_error != null)
            Text(_error!, style: TextStyle(color: theme.colorScheme.error)),
          if (_dns != null) _DnsResultView(result: _dns!),
          if (_asn != null) _AsnView(ip: _asnIp!, info: _asn!),
          if (_asnNone)
            Text(
              '$_asnIp is private, reserved or not announced in BGP',
              style: theme.textTheme.bodyMedium,
            ),
          if (_whois != null) _WhoisView(parts: _whois!),
        ],
      ),
    );
  }
}

class _DnsResultView extends StatelessWidget {
  const _DnsResultView({required this.result});

  final DnsResult result;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final ok = result.rcode == 'No Error';
    final meta = [
      'via ${result.server}',
      '${result.elapsedMs.toStringAsFixed(result.elapsedMs < 10 ? 1 : 0)} ms',
      if (result.viaTcp) 'TCP',
      result.rcode,
    ].join(' · ');

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          meta,
          style: theme.textTheme.bodySmall?.copyWith(
            color: ok ? scheme.onSurfaceVariant : scheme.error,
          ),
        ),
        const SizedBox(height: 8),
        if (result.records.isEmpty)
          Text(
            ok ? 'No records of this type' : 'No answer',
            style: theme.textTheme.bodyLarge,
          ),
        for (final r in result.records)
          Card.outlined(
            margin: const EdgeInsets.only(bottom: 8),
            child: Padding(
              padding: const EdgeInsets.fromLTRB(12, 10, 12, 10),
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Container(
                    width: 52,
                    padding: const EdgeInsets.symmetric(vertical: 2),
                    decoration: BoxDecoration(
                      color: scheme.secondaryContainer,
                      borderRadius: BorderRadius.circular(6),
                    ),
                    alignment: Alignment.center,
                    child: Text(
                      r.rtype,
                      style: theme.textTheme.labelMedium?.copyWith(
                        color: scheme.onSecondaryContainer,
                      ),
                    ),
                  ),
                  const SizedBox(width: 12),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        SelectableText(
                          r.data,
                          style: theme.textTheme.bodyLarge,
                        ),
                        if (r.name != result.queryName)
                          Text(
                            r.name,
                            style: theme.textTheme.bodySmall?.copyWith(
                              color: scheme.onSurfaceVariant,
                            ),
                          ),
                      ],
                    ),
                  ),
                  const SizedBox(width: 8),
                  Text(
                    'TTL ${r.ttl}',
                    style: theme.textTheme.bodySmall?.copyWith(
                      color: scheme.onSurfaceVariant,
                    ),
                  ),
                ],
              ),
            ),
          ),
      ],
    );
  }
}

class _AsnView extends StatelessWidget {
  const _AsnView({required this.ip, required this.info});

  final String ip;
  final AsnResult info;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final rows = <(String, String)>[
      ('IP', ip),
      ('Prefix', info.prefix),
      ('Country', info.country),
      ('Registry', info.registry.toUpperCase()),
      if (info.origins.length > 1)
        ('Origins', info.origins.map((a) => 'AS$a').join(', ')),
    ];
    return Card.filled(
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text('AS${info.asn}', style: theme.textTheme.headlineSmall),
            if (info.asName != null)
              Text(info.asName!, style: theme.textTheme.titleMedium),
            const SizedBox(height: 12),
            for (final (label, value) in rows)
              Padding(
                padding: const EdgeInsets.symmetric(vertical: 3),
                child: Row(
                  children: [
                    SizedBox(
                      width: 84,
                      child: Text(label, style: theme.textTheme.bodySmall),
                    ),
                    Expanded(
                      child: SelectableText(
                        value,
                        style: theme.textTheme.bodyLarge,
                      ),
                    ),
                  ],
                ),
              ),
            const SizedBox(height: 8),
            Text(
              'Source: Team Cymru IP-to-ASN mapping',
              style: theme.textTheme.bodySmall,
            ),
          ],
        ),
      ),
    );
  }
}

class _WhoisView extends StatelessWidget {
  const _WhoisView({required this.parts});

  final List<WhoisPart> parts;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final mono = theme.textTheme.bodySmall?.copyWith(
      fontFamily: 'monospace',
      fontFamilyFallback: const ['Menlo', 'Roboto Mono', 'Courier'],
      height: 1.35,
    );
    return Column(
      children: [
        for (final (i, p) in parts.indexed)
          Card.outlined(
            margin: const EdgeInsets.only(bottom: 8),
            clipBehavior: Clip.antiAlias,
            child: ExpansionTile(
              initiallyExpanded: i == parts.length - 1,
              title: Text(p.server),
              subtitle: Text(
                i == parts.length - 1 ? 'most specific' : 'referral',
              ),
              trailing: IconButton(
                icon: const Icon(Icons.copy),
                tooltip: 'Copy',
                onPressed: () => Clipboard.setData(ClipboardData(text: p.text)),
              ),
              childrenPadding: const EdgeInsets.fromLTRB(16, 0, 16, 16),
              expandedAlignment: Alignment.topLeft,
              children: [SelectableText(_trim(p.text), style: mono)],
            ),
          ),
      ],
    );
  }

  /// Drop comment banners and blank runs so the useful part is on screen.
  static String _trim(String text) {
    final lines = text
        .split('\n')
        .where((l) => !l.startsWith('%') && !l.startsWith('#'))
        .toList();
    final out = <String>[];
    for (final l in lines) {
      if (l.trim().isEmpty && (out.isEmpty || out.last.trim().isEmpty)) {
        continue;
      }
      out.add(l.trimRight());
    }
    return out.join('\n').trim();
  }
}
