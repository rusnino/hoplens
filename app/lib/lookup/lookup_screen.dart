import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoIcons;
import 'package:material_ui/material_ui.dart';

import 'dart:async';

import '../net/local_network.dart';
import '../net/net_engine.dart';
import '../ui/adaptive.dart';
import 'dns_settings.dart';

enum LookupMode { dns, asn, whois }

/// Where a DNS record leads with one tap: an address to its origin AS, a
/// name (NS, MX, CNAME, PTR, SRV, SOA) to its addresses. `null` when there
/// is nothing to follow, such as TXT or a null MX.
({String query, LookupMode mode})? dnsPivot(DnsRecord r) {
  final data = r.data.trim();
  if (r.rtype == 'A' || r.rtype == 'AAAA') {
    return data.isEmpty ? null : (query: data, mode: LookupMode.asn);
  }
  final parts = data.split(RegExp(r'\s+'));
  final raw = switch (r.rtype) {
    'NS' || 'CNAME' || 'PTR' || 'DNAME' => data,
    'MX' || 'SRV' => parts.length > 1 ? parts.last : '',
    'SOA' => parts.first,
    _ => '',
  };
  final host = raw.endsWith('.') ? raw.substring(0, raw.length - 1) : raw;
  if (host.isEmpty || host.contains(' ')) return null;
  return (query: host, mode: LookupMode.dns);
}

/// Shown instead of a query when the chosen DNS server cannot be used.
class _ServerChoiceError implements Exception {
  const _ServerChoiceError(this.message);

  final String message;
}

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
  bool _errorExplained = true;
  int _run = 0;

  final _settings = DnsSettings.instance;
  final _server = TextEditingController();

  /// The network's DNS servers as last read; `null` before the first read.
  List<String>? _networkServers;

  DnsResult? _dns;
  AsnResult? _asn;
  String? _asnIp;
  bool _asnNone = false;
  List<WhoisPart>? _whois;

  @override
  void initState() {
    super.initState();
    _settings.addListener(_settingsChanged);
    unawaited(_loadSettings());
    if (widget.autoRun) _lookup();
  }

  @override
  void dispose() {
    _run++;
    _settings.removeListener(_settingsChanged);
    _query.dispose();
    _server.dispose();
    super.dispose();
  }

  Future<void> _loadSettings() async {
    await _settings.load();
    if (!mounted) return;
    if (_server.text.isEmpty) _server.text = _settings.custom;
    if (_settings.mode == DnsServerMode.network) unawaited(_readNetwork());
    setState(() {});
  }

  void _settingsChanged() {
    if (mounted) setState(() {});
  }

  Future<List<String>> _readNetwork() async {
    final servers = await widget.engine.systemDnsServers();
    if (mounted) setState(() => _networkServers = servers);
    return servers;
  }

  /// The `server` argument for the chosen DNS server: `null` for the public
  /// defaults, else one address or a comma-separated list.
  Future<String?> _serverArg() async {
    await _settings.load();
    switch (_settings.mode) {
      case DnsServerMode.public:
        return null;
      case DnsServerMode.network:
        final servers = await _readNetwork();
        if (servers.isEmpty) {
          throw const _ServerChoiceError(
            'This phone did not report its DNS servers. Choose Custom and '
            'enter one, for example your router’s address.',
          );
        }
        return servers.join(',');
      case DnsServerMode.custom:
        final s = _server.text.trim();
        if (s.isEmpty) {
          throw const _ServerChoiceError('Enter the DNS server’s IP address.');
        }
        unawaited(_settings.setCustom(s));
        return s;
    }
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
      _errorExplained = true;
      _dns = null;
      _asn = null;
      _asnIp = null;
      _asnNone = false;
      _whois = null;
    });
    try {
      switch (_mode) {
        case LookupMode.dns:
          final server = await _serverArg();
          final r = await widget.engine.dnsQuery(q, _type, server: server);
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
    } on _ServerChoiceError catch (e) {
      if (run == _run) {
        _error = e.message;
        _errorExplained = false;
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

  void _setServerMode(DnsServerMode m) {
    unawaited(_settings.setMode(m));
    if (m == DnsServerMode.network) unawaited(_readNetwork());
    final ready = m != DnsServerMode.custom || _server.text.trim().isNotEmpty;
    if (ready && _query.text.trim().isNotEmpty) _lookup();
  }

  static String _modeLabel(DnsServerMode m) => switch (m) {
    DnsServerMode.public => 'Public',
    DnsServerMode.network => 'This network',
    DnsServerMode.custom => 'Custom',
  };

  String _serverSummary() => switch (_settings.mode) {
    DnsServerMode.public => '1.1.1.1, then 8.8.8.8',
    DnsServerMode.network => switch (_networkServers) {
      null => 'The servers this network gives',
      [] => 'Not reported by this phone',
      final s => s.join(', '),
    },
    DnsServerMode.custom => 'An address you enter',
  };

  Widget _serverTile(BuildContext context) => AdaptiveTile(
    title: 'DNS server',
    subtitle: _serverSummary(),
    trailing: Text(_modeLabel(_settings.mode)),
    onTap: () => showActionSheet(
      context,
      title: 'DNS server',
      message:
          'Public servers answer the same everywhere. This network’s '
          'servers are what other apps use, and work where public DNS is '
          'blocked.',
      actions: [
        for (final m in DnsServerMode.values)
          SheetAction(label: _modeLabel(m), onPressed: () => _setServerMode(m)),
      ],
    ),
  );

  Widget _dnsOptions(BuildContext context) {
    final types = widget.engine.dnsRecordTypes;
    final custom = _settings.mode == DnsServerMode.custom
        ? [
            const SizedBox(height: 12),
            AdaptiveTextField(
              controller: _server,
              label: 'DNS server IP address',
              hint: '192.168.1.1',
              keyboardType: const TextInputType.numberWithOptions(
                decimal: true,
              ),
              textInputAction: TextInputAction.search,
              onSubmitted: (_) => _lookup(),
            ),
          ]
        : const <Widget>[];
    if (isApple(context)) {
      // HIG: pull-down choices in a grouped list, not a wall of chips.
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          AdaptiveSection(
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
              _serverTile(context),
            ],
          ),
          ...custom,
        ],
      );
    }
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Wrap(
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
        ),
        const SizedBox(height: 12),
        AdaptiveSection(children: [_serverTile(context)]),
        ...custom,
      ],
    );
  }

  /// Opens the next lookup on its own page, so Back returns here.
  void _pivot(String query, LookupMode mode) {
    pushPage<void>(
      context,
      title: 'DNS / WHOIS / ASN',
      builder: (_) => LookupScreen(
        engine: widget.engine,
        initialQuery: query,
        initialMode: mode,
        autoRun: true,
      ),
    );
  }

  bool get _publicDnsSilent =>
      _mode == LookupMode.dns &&
      _settings.mode == DnsServerMode.public &&
      _error != null &&
      _error!.contains(':53') &&
      (_error!.contains('timeout') || _error!.contains('timed out'));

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
          _dnsOptions(context),
        ],
        if (_busy)
          const Padding(
            padding: EdgeInsets.all(24),
            child: Center(child: AdaptiveSpinner(size: 24)),
          ),
        const SizedBox(height: 16),
        if (_error != null) ErrorNotice(_error!, explain: _errorExplained),
        if (_publicDnsSilent)
          Align(
            alignment: Alignment.centerLeft,
            child: AdaptiveTextButton(
              label: 'Use this network’s DNS server',
              onPressed: () => _setServerMode(DnsServerMode.network),
            ),
          ),
        if (_dns != null) _DnsResultView(result: _dns!, onPivot: _pivot),
        if (_asn != null) _AsnView(ip: _asnIp!, info: _asn!, onPivot: _pivot),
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
  const _DnsResultView({required this.result, required this.onPivot});

  final DnsResult result;
  final void Function(String query, LookupMode mode) onPivot;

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
        for (final (r, pivot) in [
          for (final r in result.records) (r, dnsPivot(r)),
        ])
          AdaptiveCard(
            child: Padding(
              padding: EdgeInsets.fromLTRB(12, 10, pivot == null ? 12 : 4, 10),
              child: Row(
                // A pivot button is taller than a line: centre the row on it.
                crossAxisAlignment: pivot == null
                    ? CrossAxisAlignment.start
                    : CrossAxisAlignment.center,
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
                  if (pivot != null)
                    AdaptiveAction(
                      label: pivot.mode == LookupMode.asn
                          ? 'Origin AS of ${pivot.query}'
                          : 'Look up ${pivot.query}',
                      icon: Icons.arrow_forward,
                      cupertinoIcon: CupertinoIcons.arrow_right_circle,
                      onPressed: () => onPivot(pivot.query, pivot.mode),
                    ).build(context),
                ],
              ),
            ),
          ),
      ],
    );
  }
}

class _AsnView extends StatelessWidget {
  const _AsnView({required this.ip, required this.info, required this.onPivot});

  final String ip;
  final AsnResult info;
  final void Function(String query, LookupMode mode) onPivot;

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
            const SizedBox(height: 4),
            Wrap(
              spacing: 8,
              children: [
                AdaptiveTextButton(
                  label: 'WHOIS for AS${info.asn}',
                  onPressed: () => onPivot('AS${info.asn}', LookupMode.whois),
                ),
                AdaptiveTextButton(
                  label: 'WHOIS for $ip',
                  onPressed: () => onPivot(ip, LookupMode.whois),
                ),
              ],
            ),
            const SizedBox(height: 4),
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
