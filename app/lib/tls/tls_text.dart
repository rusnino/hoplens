/// How a TLS check reads, for the TLS check screen and the port scan's
/// rows: the verdict's card, short lines, dates and the shared report's
/// JSON (`hoplens-tls/1`, as `hoplens tls --json`). See docs/tls.md.
library;

import '../net/net_engine.dart';
import '../net/path_verdict.dart';

/// "2027-01-18", as the CLI's JSON writes dates (UTC).
String isoDate(int unix) {
  final d = DateTime.fromMillisecondsSinceEpoch(unix * 1000, isUtc: true);
  String two(int n) => n.toString().padLeft(2, '0');
  return '${d.year.toString().padLeft(4, '0')}-${two(d.month)}-${two(d.day)}';
}

/// "18 Jan 2027" (UTC).
String certDate(int unix) {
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
  final d = DateTime.fromMillisecondsSinceEpoch(unix * 1000, isUtc: true);
  return '${d.day} ${months[d.month - 1]} ${d.year}';
}

/// "31 days left", "1 day left", "expired 8 days ago", "expires today".
String daysLeftText(int days) => switch (days) {
  0 => 'expires today',
  1 => '1 day left',
  -1 => 'expired yesterday',
  > 1 => '$days days left',
  _ => 'expired ${-days} days ago',
};

String _sentence(String s) {
  if (s.isEmpty) return s;
  final first = s[0].toUpperCase() + s.substring(1);
  return first.endsWith('.') ? first : '$first.';
}

/// The verdict as a card: a headline and the core's sentence.
PathVerdict tlsVerdict(TlsReport r) {
  final days = r.daysLeft;
  final (Severity severity, String headline) = switch (r.verdict) {
    'ok' => (Severity.good, 'Valid certificate'),
    'expires_soon' => (
      Severity.warning,
      days == null || days < 1
          ? 'The certificate expires soon'
          : 'The certificate expires in ${days == 1 ? '1 day' : '$days days'}',
    ),
    'intercepted' => (
      Severity.problem,
      'Intercepted by ${r.interceptor ?? 'a proxy'}',
    ),
    'system_only' => (Severity.warning, 'Trusted by this phone only'),
    'untrusted' => (Severity.problem, 'Not trusted'),
    'expired' => (Severity.problem, 'The certificate has expired'),
    'not_yet_valid' => (Severity.problem, 'The certificate is not valid yet'),
    'wrong_name' => (Severity.problem, 'A certificate for another name'),
    'invalid' => (Severity.problem, 'Invalid certificate'),
    'handshake_failed' => (Severity.problem, 'The TLS handshake failed'),
    'revoked' => (Severity.problem, 'The certificate is revoked'),
    'starttls_refused' => (
      Severity.warning,
      '${r.starttls ?? 'The service'} without TLS',
    ),
    'starttls_stripped' => (Severity.problem, 'STARTTLS is stripped'),
    'starttls_failed' => (Severity.problem, 'STARTTLS failed'),
    _ => (Severity.info, r.verdict),
  };
  return PathVerdict(
    severity: severity,
    headline: headline,
    detail: _sentence(r.summary),
  );
}

/// One line for a port's row: "example.com · R11 · 31 days left", or the
/// verdict when there is no certificate to describe.
String tlsLine(TlsReport r) {
  final leaf = r.chain.firstOrNull;
  if (leaf == null) return tlsVerdict(r).headline;
  final days = r.daysLeft;
  return [
    leaf.names.firstOrNull ?? leaf.subject,
    leaf.selfSigned ? 'self-signed' : leaf.issuer,
    if (days != null) daysLeftText(days),
  ].join(' · ');
}

/// Ports that speak TLS from the first byte, as the core asks them
/// (`hoplens_tls::TLS_PORTS` and the HTTPS ports).
bool isTlsPort(int port) => const {
  443,
  465,
  563,
  636,
  853,
  990,
  993,
  995,
  3269,
  4443,
  5001,
  5061,
  6443,
  8443,
  9443,
}.contains(port);

/// The badge of a port's row: nothing when all is well.
String? tlsFlag(TlsReport r) => switch (r.verdict) {
  'ok' => null,
  'expires_soon' => 'Expires soon',
  'intercepted' => 'Intercepted',
  'untrusted' => 'Not trusted',
  'expired' => 'Expired',
  'not_yet_valid' => 'Not valid yet',
  'wrong_name' => 'Another name',
  'handshake_failed' => 'Handshake failed',
  'revoked' => 'Revoked',
  _ => 'Invalid',
};

/// The stapled OCSP answer for a person: "Good, as of 15 Dec 2026, signed
/// by its CA", "Revoked on 1 Dec 2026", "Not stapled"; "…; its signature
/// does not check" when it was not signed by the CA.
String ocspText(TlsOcsp? o) {
  final said = switch (o?.status) {
    null => 'Not stapled',
    'good' => switch (o!.thisUpdate) {
      final t? => 'Good, as of ${certDate(t)}',
      null => 'Good',
    },
    'revoked' => switch (o!.revoked) {
      final t? => 'Revoked on ${certDate(t)}',
      null => 'Revoked',
    },
    'unknown' => 'Unknown to the CA',
    _ => 'Unreadable answer',
  };
  return switch (o?.signed) {
    true => '$said, signed by its CA',
    false => '$said; its signature does not check',
    null => said,
  };
}

/// The leaf's embedded Certificate Transparency timestamps: "2 logs",
/// "None in the certificate"; once [checked], what their signatures say
/// ("2 SCTs from 2 operators, signatures check — enough for Chrome."), each
/// log on a line of its own.
String transparencyText(TlsCert leaf, {TlsTransparency? checked}) {
  if (checked == null) {
    return switch (leaf.scts.length) {
      0 => 'None in the certificate',
      1 => '1 log',
      final n => '$n logs',
    };
  }
  return [
    _sentence(checked.summary),
    for (final s in checked.scts) sctLine(s),
  ].join('\n');
}

/// One SCT: "Google Argon2026h2, 14 Mar 2026 — checks", "a log not in the
/// browsers' list — in the handshake".
String sctLine(TlsSctCheck s) {
  final log = s.log ?? 'A log not in the browsers’ list';
  final status = switch (s.status) {
    'valid' => 'signature checks',
    'invalid' => 'signature does not check',
    'unknown_log' => 'not checked',
    _ => 'not checked: ${s.reason ?? 'unknown'}',
  };
  final where = s.source == 'handshake' ? ', in the handshake' : '';
  return '$log, ${certDate(s.logged)}$where — $status';
}

/// The checked SCTs in [tlsJson] (`transparency`).
Map<String, Object?> transparencyJson(TlsTransparency t) => {
  'scts': [
    for (final s in t.scts)
      {
        'log_id': s.logId,
        'log': s.log,
        'operator': s.logOperator,
        'log_state': s.logState,
        'logged': isoDate(s.logged),
        'source': s.source,
        'status': s.status,
        'reason': ?s.reason,
      },
  ],
  'handshake_seen': t.handshakeSeen,
  'required': t.requiredScts,
  'policy_met': t.policyMet,
  'text': t.summary,
  'log_list': t.listTime,
};

/// What the certificate's CA says, asked by the app: "Not revoked (OCSP,
/// 17 Dec 2026)", "Revoked on 1 Dec 2026 (CRL)", "Not known: …".
String revocationText(TlsRevocation? r, {bool asking = false}) {
  if (r == null) return asking ? 'Asking its CA…' : 'Not asked';
  final by = switch (r.source) {
    'ocsp' => 'OCSP',
    'crl' => 'CRL',
    _ => null,
  };
  final unsigned = r.signed ? '' : ', signature not checked';
  final from = switch ((by, r.delta)) {
    ('CRL', _?) => 'CRL and its delta',
    _ => by,
  };
  return switch (r.status) {
    'good' =>
      'Not revoked (${[?from, if (r.thisUpdate case final t?) certDate(t)].join(', ')}$unsigned)',
    'revoked' =>
      'Revoked${r.revoked == null ? '' : ' on ${certDate(r.revoked!)}'} '
          '(${from ?? 'its CA'}$unsigned)',
    'unknown' => 'Unknown to its CA (${by ?? 'OCSP'})',
    _ => _sentence('not known: ${r.reason ?? 'no answer'}'),
  };
}

/// The card, when the certificate's CA says what the check did not: its
/// certificate is revoked (with a signature that checks).
PathVerdict tlsVerdictWith(TlsReport r, TlsRevocation? ca) {
  if (ca != null &&
      ca.status == 'revoked' &&
      ca.signed &&
      r.verdict != 'revoked' &&
      r.chain.isNotEmpty) {
    return PathVerdict(
      severity: Severity.problem,
      headline: 'The certificate is revoked',
      detail: _sentence(ca.summary),
    );
  }
  return tlsVerdict(r);
}

/// The CA's answer in [tlsJson] (`revocation`).
Map<String, Object?> revocationJson(TlsRevocation r) => {
  'source': r.source,
  'url': r.url,
  'status': r.status,
  'revoked': r.revoked == null ? null : isoDate(r.revoked!),
  'this_update': r.thisUpdate == null ? null : isoDate(r.thisUpdate!),
  'next_update': r.nextUpdate == null ? null : isoDate(r.nextUpdate!),
  'signed': r.signed,
  'reason': r.reason,
  'tried': r.tried,
  'delta': ?r.delta,
  'text': r.summary,
};

/// The versions and cipher suites a server accepts, as a card.
PathVerdict acceptsVerdict(TlsAccepts a) {
  final (Severity severity, String headline) = switch (a.grade) {
    'ok' => (Severity.good, 'Current versions and ciphers'),
    'dated' => (Severity.warning, 'Outdated versions or ciphers'),
    'weak' => (Severity.problem, 'Weak versions or ciphers'),
    _ => (Severity.problem, 'No TLS version accepted'),
  };
  return PathVerdict(
    severity: severity,
    headline: headline,
    detail: _sentence(a.summary),
  );
}

/// A version's suites, one a line, with why one is not strong; or why the
/// version is not accepted.
String versionText(TlsVersionAnswer v) {
  if (!v.accepted) return _sentence(v.note ?? 'not accepted');
  return [
    for (final s in v.suites) s.note == null ? s.name : '${s.name} — ${s.note}',
    if (v.serverOrder == true) 'In the server’s own order.',
    if (v.note case final n?) _sentence(n),
  ].join('\n');
}

/// TLS 1.3's key exchange groups in a sentence: "X25519MLKEM768
/// (post-quantum, preferred), x25519 and secp256r1."
String groupsText(TlsAccepts a) => _sentence(a.groupsSummary);

/// "Yes", "Yes, deprecated", "No".
String versionAnswer(TlsVersionAnswer v) => switch ((v.accepted, v.outdated)) {
  (false, _) => 'No',
  (true, false) => 'Yes',
  (true, true) => v.id == 'ssl3' ? 'Yes, broken' : 'Yes, deprecated',
};

/// The versions and suites in [tlsJson] (`accepts`).
Map<String, Object?> acceptsJson(TlsAccepts a) => {
  'versions': [
    for (final v in a.versions)
      {
        'version': v.id,
        'accepted': v.accepted,
        'server_order': v.serverOrder,
        'note': v.note,
        'suites': [
          for (final s in v.suites)
            {'name': s.name, 'id': s.code, 'strength': s.strength},
        ],
      },
  ],
  'groups': {
    'accepted': [
      for (final g in a.groups)
        {'name': g.name, 'id': g.code, 'post_quantum': g.postQuantum},
    ],
    'preferred': a.preferredGroup,
    'note': a.groupsNote,
    'text': a.groupsSummary,
  },
  'grade': a.grade,
  'text': a.summary,
  'hellos': a.hellos,
};

/// `hoplens-tls/1`, the CLI's JSON (`hoplens tls --json`); `system` is
/// `null`: phones do not let an app read their trust store. With
/// [accepts], the versions and suites the server accepts; with
/// [revocation], what its CA says; with [transparency], the SCTs checked
/// (and as `handshake_scts`, as v0.78 wrote, those of the handshake).
Map<String, Object?> tlsJson(
  TlsReport r, {
  TlsAccepts? accepts,
  TlsRevocation? revocation,
  TlsTransparency? transparency,
}) => {
  'format': 'hoplens-tls/1',
  'host': r.host,
  'sni': r.sni,
  'address': r.address,
  'port': r.port,
  'timings_ms': {
    'dns': r.dnsMs,
    'tcp': r.tcpMs,
    'tls': r.tlsMs,
    'first_byte': r.firstByteMs,
    'starttls': r.starttlsMs,
  },
  'version': r.version,
  'cipher': r.cipher,
  'key_exchange': r.keyExchange,
  'alpn': r.alpn,
  'http': switch (r.http) {
    final h? => {
      'status': h.status,
      'server': h.server,
      'location': h.location,
    },
    null => null,
  },
  'starttls': r.starttlsId == null
      ? null
      : {'protocol': r.starttlsId, 'banner': r.starttlsBanner},
  'ocsp': switch (r.ocsp) {
    final o? => {
      'status': o.status,
      'revoked': o.revoked == null ? null : isoDate(o.revoked!),
      'produced': o.produced == null ? null : isoDate(o.produced!),
      'this_update': o.thisUpdate == null ? null : isoDate(o.thisUpdate!),
      'next_update': o.nextUpdate == null ? null : isoDate(o.nextUpdate!),
      'signed': ?o.signed,
    },
    null => null,
  },
  'chain': [
    for (final c in r.chain)
      {
        'subject': c.subject,
        'issuer': c.issuer,
        'names': c.names,
        'not_before': isoDate(c.notBefore),
        'not_after': isoDate(c.notAfter),
        'key': c.key,
        'self_signed': c.selfSigned,
        'sha256': c.sha256,
        'scts': [
          for (final t in c.scts)
            {'log_id': t.logId, 'logged': isoDate(t.logged)},
        ],
      },
  ],
  'trust': {
    'public': r.publicTrust,
    'device': switch (r.deviceTrusted) {
      true => 'yes',
      false => r.deviceProblem ?? 'no',
      null => null,
    },
  },
  'verdict': {
    'id': r.verdict,
    'text': r.summary,
    'by': r.verdict == 'intercepted'
        ? r.interceptor
        : (r.verdict == 'untrusted' ? r.rootIssuer : null),
    'days_left': r.daysLeft,
  },
  if (accepts != null) 'accepts': acceptsJson(accepts),
  if (revocation != null) 'revocation': revocationJson(revocation),
  if (transparency != null) ...{
    'transparency': transparencyJson(transparency),
    'handshake_scts': [
      for (final t in transparency.scts)
        if (t.source == 'handshake')
          {'log_id': t.logId, 'logged': isoDate(t.logged)},
    ],
  },
};
