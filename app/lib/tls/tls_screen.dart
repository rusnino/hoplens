import 'dart:async';

import 'package:clock/clock.dart';
import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoIcons;
import 'package:material_ui/material_ui.dart';

import '../history/history_store.dart';
import '../net/local_network.dart';
import '../net/net_engine.dart';
import '../net/run_network.dart';
import '../share/report.dart';
import '../share/share_report.dart';
import '../target/ip_version.dart';
import '../ui/adaptive.dart';
import '../ui/numbers.dart';
import '../ui/verdict_card.dart';
import 'tls_text.dart';

/// What a client meets when it opens a TLS connection to a server: the
/// certificate and whether the public web trusts it, interception, the
/// protocol and the time of each step; STARTTLS first on mail, LDAP, FTP
/// and PostgreSQL ports. The Rust core (`hoplens-tls`) does the check, as
/// `hoplens tls` does in a terminal.
class TlsCheckScreen extends StatefulWidget {
  const TlsCheckScreen({
    super.key,
    required this.engine,
    this.initialTarget = 'example.com',
    this.family = IpFamily.auto,
    this.autoStart = false,
  });

  final NetEngine engine;

  /// "host", "host:port" or a URL: `https://`, `smtp://`, `ldaps://`…
  final String initialTarget;

  /// IP version for the target (chosen on its target screen).
  final IpFamily family;

  /// Check at once (from a target's ports, a port scan or the history).
  final bool autoStart;

  @override
  State<TlsCheckScreen> createState() => _TlsCheckScreenState();
}

class _TlsCheckScreenState extends State<TlsCheckScreen> with RecordsNetwork {
  late IpFamily _family = widget.family;
  late final TextEditingController _target = TextEditingController(
    text: widget.initialTarget,
  );

  bool _busy = false;
  String? _error;
  TlsReport? _report;
  int _run = 0;

  /// The target the report is of, for asking its versions.
  String _asked = '';

  /// When the check ended: its history entry's time, kept when the
  /// versions and ciphers are added to it.
  DateTime? _at;

  /// The versions and cipher suites the server accepts, asked on demand:
  /// some 30 to 60 connections.
  TlsAccepts? _accepts;
  bool _asking = false;
  String? _askError;

  /// What the certificate's CA says, and the SCTs checked (those of a TLS
  /// 1.2 handshake too): asked once the check is done.
  TlsRevocation? _revocation;
  TlsTransparency? _transparency;
  bool _askingCa = false;

  @override
  void initState() {
    super.initState();
    if (widget.autoStart) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _check();
      });
    }
  }

  @override
  void dispose() {
    _run++;
    _target.dispose();
    super.dispose();
  }

  Future<void> _check() async {
    final asked = _target.text.trim();
    if (asked.isEmpty) return;
    FocusManager.instance.primaryFocus?.unfocus();
    noteNetwork(widget.engine);
    final run = ++_run;
    setState(() {
      _busy = true;
      _error = null;
      _report = null;
      _accepts = null;
      _asking = false;
      _askError = null;
      _revocation = null;
      _transparency = null;
      _askingCa = false;
    });
    try {
      final r = await widget.engine.tlsCheck(asked, family: _family);
      if (!mounted || run != _run) return;
      setState(() {
        _report = r;
        _asked = asked;
        _at = clock.now();
        _busy = false;
      });
      verdictHaptic(context, [tlsVerdict(r).severity]);
      saveToHistory(_shared(r), engine: widget.engine);
      unawaited(_askCa(r, run));
    } catch (e) {
      if (!mounted || run != _run) return;
      setState(() {
        _error = errorText(e);
        _busy = false;
      });
    }
  }

  /// Revocation from the certificate's CA (OCSP, else its CRL) and the
  /// SCTs' signatures (and those a TLS 1.2 handshake carries); added to the
  /// run's history entry.
  Future<void> _askCa(TlsReport r, int run) async {
    final chain = [for (final c in r.chain) c.der];
    if (chain.isEmpty || chain.first.isEmpty) return;
    setState(() => _askingCa = true);
    final revocation = widget.engine
        .tlsRevocation(chain)
        .then<TlsRevocation?>((r) => r, onError: (Object _) => null);
    final scts = widget.engine
        .tlsTransparency(_asked, chain, family: _family)
        .then<TlsTransparency?>((t) => t, onError: (Object _) => null);
    final (ca, checked) = await (revocation, scts).wait;
    if (!mounted || run != _run) return;
    final before = tlsVerdictWith(r, null).severity;
    setState(() {
      _revocation = ca;
      _transparency = checked;
      _askingCa = false;
    });
    final now = tlsVerdictWith(r, ca).severity;
    if (now != before) verdictHaptic(context, [now]);
    saveToHistory(_shared(r), engine: widget.engine);
  }

  /// Which versions and suites the server accepts; added to the run's
  /// history entry.
  Future<void> _ask() async {
    final r = _report;
    if (r == null || _asking) return;
    final run = _run;
    setState(() {
      _asking = true;
      _askError = null;
    });
    try {
      final a = await widget.engine.tlsAccepts(_asked, family: _family);
      if (!mounted || run != _run) return;
      setState(() {
        _accepts = a;
        _asking = false;
      });
      verdictHaptic(context, [acceptsVerdict(a).severity]);
      // The same time: the check's entry, now with them.
      saveToHistory(_shared(r), engine: widget.engine);
    } catch (e) {
      if (!mounted || run != _run) return;
      setState(() {
        _askError = errorText(e);
        _asking = false;
      });
    }
  }

  String get _status {
    final r = _report;
    if (_busy) return 'Checking TLS to ${_target.text.trim()}…';
    if (_error != null) return 'TLS check failed';
    if (r == null) return 'Certificate, trust and interception of a server';
    return [
      _hostPort(r.address, r.port),
      ?r.version,
      if (r.daysLeft case final d?) daysLeftText(d),
    ].join(' · ');
  }

  Report _shared(TlsReport r) {
    final v = tlsVerdictWith(r, _revocation);
    final leaf = r.chain.firstOrNull;
    final accepts = _accepts;
    return Report(
      time: _at,
      tool: 'tls',
      title: 'TLS check',
      target: r.port == 443 ? r.host : _hostPort(r.host, r.port),
      appVersion: widget.engine.appVersion,
      network: runNetwork,
      summary: v.headline,
      facts: [
        ('Verdict', '${v.headline}. ${v.detail ?? ''}'.trim()),
        ('Address', _hostPort(r.address, r.port)),
        if (r.starttls case final s?) ('STARTTLS', s),
        if (r.version case final version?)
          (
            'Connection',
            [version, ?r.cipher, ?r.keyExchange, ?r.alpn].join(' · '),
          ),
        if (r.http case final h?)
          (
            'HTTP',
            [
              '${h.status}',
              if (h.server case final s?) 'server $s',
              if (h.location case final l?) 'to $l',
            ].join(' · '),
          ),
        if (leaf != null) ...[
          (
            'Issued for',
            leaf.names.isEmpty ? leaf.subject : leaf.names.join(', '),
          ),
          (
            'Valid',
            '${isoDate(leaf.notBefore)} to ${isoDate(leaf.notAfter)}'
                '${r.daysLeft == null ? '' : ', ${daysLeftText(r.daysLeft!)}'}',
          ),
          ('Key', leaf.key),
        ],
        ('Public web (Mozilla roots)', _trustText(r)),
        if (r.deviceTrusted != null) ('This phone', _deviceText(r)),
        if (leaf != null) ...[
          if (_revocation case final ca?)
            ('Revocation (its CA)', revocationText(ca)),
          ('Revocation (stapled OCSP)', ocspText(r.ocsp)),
          (
            'Certificate Transparency',
            transparencyText(leaf, checked: _transparency),
          ),
        ],
        if (accepts != null) ...[
          ('Versions and ciphers', acceptsVerdict(accepts).detail ?? ''),
          ('Key exchange (TLS 1.3)', groupsText(accepts)),
          for (final version in accepts.versions)
            if (version.accepted)
              (
                version.name,
                [
                  for (final s in version.suites)
                    s.note == null ? s.name : '${s.name} (${s.note})',
                ].join(', '),
              ),
        ],
        (
          'Times',
          [
            if (r.dnsMs case final ms?) 'DNS ${msText(ms)}',
            'TCP ${msText(r.tcpMs)}',
            if (r.starttlsMs case final ms?) 'STARTTLS ${msText(ms)}',
            if (r.tlsMs case final ms?) 'TLS ${msText(ms)}',
            if (r.firstByteMs case final ms?) 'first byte ${msText(ms)}',
          ].join(' · '),
        ),
      ],
      table: r.chain.isEmpty
          ? null
          : ReportTable(
              columns: const [
                ReportColumn('#', numeric: true),
                ReportColumn('Certificate'),
                ReportColumn('Issuer'),
                ReportColumn('Valid until'),
                ReportColumn('SHA-256', wide: true),
              ],
              rows: [
                for (final (i, c) in r.chain.indexed)
                  [
                    '${i + 1}',
                    c.subject,
                    c.issuer,
                    isoDate(c.notAfter),
                    c.sha256,
                  ],
              ],
            ),
      // Nested: its `version` (TLS) would take the app's place.
      json: {
        'tls': tlsJson(
          r,
          accepts: accepts,
          revocation: _revocation,
          transparency: _transparency,
        ),
      },
    );
  }

  @override
  Widget build(BuildContext context) {
    final r = _report;
    return AdaptivePage(
      title: 'TLS check',
      actions: [
        ipVersionAction(
          context,
          family: _family,
          onChanged: _busy ? null : (f) => setState(() => _family = f),
        ),
        shareAction(
          context,
          enabled: r != null && !_busy,
          report: () => _shared(_report!),
        ),
      ],
      primary: PrimaryAction(
        label: r == null && _error == null ? 'Check' : 'Check again',
        icon: r == null && _error == null ? Icons.verified_user : Icons.refresh,
        cupertinoIcon: r == null && _error == null
            ? CupertinoIcons.lock_shield
            : CupertinoIcons.arrow_clockwise,
        onPressed: _busy ? null : _check,
      ),
      children: [
        AdaptiveTextField(
          controller: _target,
          helper: ipVersionHelper(_family),
          enabled: !_busy,
          label: 'Host, host:port or URL',
          keyboardType: TextInputType.url,
          textInputAction: TextInputAction.go,
          onSubmitted: (_) => _busy ? null : _check(),
        ),
        const SizedBox(height: 12),
        StatusLine(text: _status, busy: _busy),
        if (_error != null) ErrorNotice(_error!),
        if (r != null) ..._results(context, r),
      ],
    );
  }

  List<Widget> _results(BuildContext context, TlsReport r) {
    final leaf = r.chain.firstOrNull;
    return [
      VerdictCard(tlsVerdictWith(r, _revocation)),
      if (leaf != null)
        AdaptiveSection(
          header: 'Certificate',
          children: [
            AdaptiveTile(
              title: 'Issued for',
              subtitle: leaf.names.isEmpty
                  ? leaf.subject
                  : leaf.names.join(', '),
            ),
            if (r.daysLeft == null || largeText(context))
              AdaptiveTile(
                title: 'Valid',
                subtitle: [
                  '${certDate(leaf.notBefore)} – ${certDate(leaf.notAfter)}',
                  if (r.daysLeft case final d?) daysLeftText(d),
                ].join('\n'),
              )
            else
              AdaptiveTile(
                title: 'Valid',
                subtitle:
                    '${certDate(leaf.notBefore)} – ${certDate(leaf.notAfter)}',
                trailing: Text(daysLeftText(r.daysLeft!)),
              ),
            AdaptiveTile(
              title: 'Issued by',
              subtitle: leaf.selfSigned
                  ? '${leaf.issuer} (self-signed)'
                  : [for (final c in r.chain) c.issuer].join(', issued by '),
            ),
            _row(context, 'Key', leaf.key),
          ],
        ),
      if (r.publicTrusted != null)
        AdaptiveSection(
          header: 'Trust',
          footer:
              'Public web: the roots browsers trust (Mozilla’s). This phone: '
              'its own check, as its apps make it — with the CAs a profile, '
              'a device manager or you installed. Its CA: the app asks the '
              'CA’s OCSP responder, else its revocation list, at the '
              'addresses in the certificate, and checks the answer’s '
              'signature; the CA learns which certificate was asked about. '
              'The stapled OCSP answer and the logs’ timestamps (in the '
              'certificate, or a TLS 1.2 handshake) are read as sent; their '
              'signatures are not checked.',
          children: [
            _row(context, 'Public web', _trustText(r)),
            if (r.deviceTrusted != null)
              _row(context, 'This phone', _deviceText(r)),
            if (leaf != null) ...[
              if (_askingCa || _revocation != null)
                AdaptiveTile(
                  title: 'Revocation, from its CA',
                  subtitle: revocationText(_revocation, asking: _askingCa),
                  trailing: _askingCa ? const AdaptiveSpinner() : null,
                ),
              _row(context, 'Stapled OCSP', ocspText(r.ocsp)),
              _transparency == null
                  ? _row(
                      context,
                      'Certificate Transparency',
                      transparencyText(leaf),
                    )
                  : AdaptiveTile(
                      title: 'Certificate Transparency',
                      subtitle: transparencyText(leaf, checked: _transparency),
                    ),
            ],
          ],
        ),
      if (r.starttls != null)
        AdaptiveSection(
          header: 'STARTTLS',
          footer:
              'The plain-text greeting before the upgrade: the server '
              'itself, or a filter in front of it.',
          children: [
            _row(context, 'Protocol', r.starttls!),
            if (r.starttlsBanner != null)
              AdaptiveTile(title: 'Greeting', subtitle: r.starttlsBanner),
          ],
        ),
      AdaptiveSection(
        header: 'Connection',
        children: [
          _row(context, 'Address', _hostPort(r.address, r.port)),
          if (r.sni != r.host) _row(context, 'Name sent (SNI)', r.sni),
          if (r.version != null) _row(context, 'Protocol', r.version!),
          if (r.cipher != null)
            AdaptiveTile(title: 'Cipher', subtitle: r.cipher),
          if (r.keyExchange != null)
            _row(context, 'Key exchange', r.keyExchange!),
          if (r.alpn != null) _row(context, 'ALPN', r.alpn!),
        ],
      ),
      ..._versions(context),
      if (r.http case final h?)
        AdaptiveSection(
          header: 'HTTP',
          children: [
            _row(context, 'Status', '${h.status}'),
            if (h.server != null)
              AdaptiveTile(title: 'Server', subtitle: h.server),
            if (h.location != null)
              AdaptiveTile(title: 'Redirects to', subtitle: h.location),
          ],
        ),
      AdaptiveSection(
        header: 'Times',
        children: [
          if (r.dnsMs != null) _time('Name lookup', r.dnsMs),
          _time('TCP connect', r.tcpMs),
          if (r.starttlsMs != null) _time('STARTTLS', r.starttlsMs),
          if (r.tlsMs != null) _time('TLS handshake', r.tlsMs),
          if (r.firstByteMs != null)
            _time('First byte of the answer', r.firstByteMs),
        ],
      ),
      if (r.chain.isNotEmpty)
        AdaptiveSection(
          header: 'Chain, as the server sent it',
          footer: 'Tap a certificate to copy its SHA-256 fingerprint.',
          children: [
            for (final c in r.chain)
              AdaptiveTile(
                title: c.subject,
                subtitle:
                    'issued by ${c.issuer} · until ${certDate(c.notAfter)}\n'
                    'SHA-256 ${_short(c.sha256)}',
                onTap: () =>
                    copyWithNotice(context, c.sha256, notice: 'SHA-256 copied'),
                chevron: false,
              ),
          ],
        ),
    ];
  }

  /// Versions and ciphers: asked on a tap, then each version's answer.
  List<Widget> _versions(BuildContext context) {
    final a = _accepts;
    if (a == null) {
      return [
        AdaptiveSection(
          header: 'Versions and ciphers',
          footer:
              'Asks the server with each version, SSL 3.0 to TLS 1.3, and '
              'each cipher suite it takes until it refuses, and each TLS 1.3 '
              'key exchange group: some 30 to 60 '
              'connections, each closed after its first answer.',
          children: [
            AdaptiveTile(
              icon: const AdaptiveIcon(Icons.lock_outline, CupertinoIcons.lock),
              title: _asking
                  ? 'Asking with each version…'
                  : 'Check which versions and ciphers it accepts',
              subtitle: _askError,
              trailing: _asking ? const AdaptiveSpinner() : null,
              onTap: _asking ? null : _ask,
              chevron: !_asking,
            ),
          ],
        ),
      ];
    }
    return [
      VerdictCard(acceptsVerdict(a)),
      AdaptiveSection(
        header: 'Versions and ciphers',
        footer:
            'Weak: RC4, DES and 3DES, export grade, no encryption or no '
            'certificate. Without forward secrecy (the RSA key exchange), a '
            'stolen server key decrypts recorded traffic. CBC is safe in '
            'practice; TLS 1.3 dropped it. TLS 1.0 and 1.1 are deprecated '
            '(RFC 8996), SSL 3.0 is broken. Key exchange: a post-quantum '
            'group (ML-KEM) keeps traffic recorded today private from a '
            'quantum computer later. ${a.hellos} connections.',
        children: [
          AdaptiveTile(
            title: 'Key exchange (TLS 1.3)',
            subtitle: groupsText(a),
            trailing: largeText(context) || a.groups.isEmpty
                ? null
                : Text(
                    a.groups.any((g) => g.postQuantum)
                        ? 'Post-quantum'
                        : 'Classic',
                  ),
          ),
          for (final v in a.versions)
            // With large text the answer leaves the title no room beside it.
            largeText(context)
                ? AdaptiveTile(
                    title: '${v.name}: ${versionAnswer(v)}',
                    subtitle: versionText(v),
                  )
                : AdaptiveTile(
                    title: v.name,
                    subtitle: versionText(v),
                    trailing: Text(versionAnswer(v)),
                  ),
        ],
      ),
    ];
  }

  Widget _time(String label, double? ms) =>
      AdaptiveTile(title: label, trailing: Figure(msText(ms)));
}

/// A label and its value: beside it when short, under it when long or with
/// large text, where a value beside the label leaves it no room.
Widget _row(BuildContext context, String title, String value) =>
    largeText(context) || value.length > 16
    ? AdaptiveTile(title: title, subtitle: value)
    : AdaptiveTile(title: title, trailing: Text(value));

/// "Trusted", "No: unknown issuer".
String _trustText(TlsReport r) => switch (r.publicTrusted) {
  true => 'Trusted',
  false => 'No: ${r.publicProblem ?? 'not trusted'}',
  null => 'Not checked',
};

/// "Trusted", "No: unknown issuer", by this phone's own check.
String _deviceText(TlsReport r) => switch (r.deviceTrusted) {
  true => 'Trusted',
  false => 'No: ${r.deviceProblem ?? 'not trusted'}',
  null => 'Not checked',
};

/// "93.184.215.14:443", "[2606:2800::1]:443".
String _hostPort(String host, int port) =>
    host.contains(':') ? '[$host]:$port' : '$host:$port';

/// "6f1c 0e3b … a6f8 b1d3": the ends, for recognising a fingerprint.
String _short(String hex) {
  if (hex.length < 24) return hex;
  String groups(String s) =>
      [for (var i = 0; i < s.length; i += 4) s.substring(i, i + 4)].join(' ');
  return '${groups(hex.substring(0, 8))} … ${groups(hex.substring(hex.length - 8))}';
}
