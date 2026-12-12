import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoIcons;
import 'package:material_ui/material_ui.dart';

import '../net/net_engine.dart';
import '../ui/adaptive.dart';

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

  /// Run the lookup immediately (target screen, screenshots).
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

  void _setMode(LookupMode m) {
    setState(() => _mode = m);
    if (_query.text.trim().isNotEmpty) _lookup();
  }

  void _setType(String t) {
    setState(() => _type = t);
    if (_query.text.trim().isNotEmpty) _lookup();
  }

  Widget _typePicker(BuildContext context) {
    final types = widget.engine.dnsRecordTypes;
    if (isApple(context)) {
      // HIG: a pull-down choice, not a wall of chips.
      return AdaptiveSection(
        children: [
          AdaptiveTile(
            title: 'Record type',
            trailing: Text(_type),
            onTap: () => showActionSheet(
              context,
              title: 'Record type',
              actions: [
                for (final t in types)
                  SheetAction(label: t, onPressed: () => _setType(t)),
              ],
            ),
          ),
        ],
      );
    }
    return Wrap(
      spacing: 6,
      runSpacing: 6,
      children: [
        for (final t in types)
          ChoiceChip(
            label: Text(t),
            selected: _type == t,
            visualDensity: VisualDensity.compact,
            onSelected: (_) => _setType(t),
          ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final embedded = EmbeddedPage.of(context);
    return AdaptivePage(
      title: 'DNS / WHOIS / ASN',
      primary: embedded
          ? null
          : PrimaryAction(
              label: 'Look up',
              icon: Icons.search,
              cupertinoIcon: CupertinoIcons.search,
              onPressed: _busy ? null : _lookup,
            ),
      children: [
        AdaptiveSegmented<LookupMode>(
          segments: const {
            LookupMode.dns: 'DNS',
            LookupMode.asn: 'ASN',
            LookupMode.whois: 'WHOIS',
          },
          selected: _mode,
          onChanged: _setMode,
        ),
        const SizedBox(height: 16),
        if (!embedded)
          AdaptiveTextField(
            controller: _query,
            textInputAction: TextInputAction.search,
            prefix: const AdaptiveIcon(Icons.search, CupertinoIcons.search),
            label: switch (_mode) {
              LookupMode.dns => 'Domain (or IP for PTR)',
              LookupMode.asn => 'IP address or host',
              LookupMode.whois => 'Domain, IP or AS number',
            },
            onSubmitted: (_) => _lookup(),
          ),
        if (_mode == LookupMode.dns) ...[
          const SizedBox(height: 12),
          _typePicker(context),
        ],
        if (_busy)
          const Padding(
            padding: EdgeInsets.all(24),
            child: Center(child: AdaptiveSpinner(size: 24)),
          ),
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
          AdaptiveCard(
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
    return AdaptiveCard(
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
          AdaptiveCard(
            child: ExpansionTile(
              shape: const Border(),
              collapsedShape: const Border(),
              initiallyExpanded: i == parts.length - 1,
              title: Text(p.server),
              subtitle: Text(
                i == parts.length - 1 ? 'most specific' : 'referral',
              ),
              trailing: IconButton(
                icon: const Icon(Icons.copy),
                tooltip: 'Copy',
                onPressed: () => copyWithNotice(context, p.text),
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
