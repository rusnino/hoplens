import 'dart:math' as math;

import 'package:hoplens/ping/ping_engine.dart';

/// Deterministic stand-in for the Rust core: no sockets, no native library.
class FakePingEngine implements PingEngine {
  FakePingEngine({this.lossEvery = 0});

  /// Every n-th probe times out (0 = never).
  final int lossEvery;

  @override
  Future<String> resolve(String host) async =>
      host == 'example.com' ? '93.184.215.14' : host;

  @override
  Future<ProbeResult> ping(
    String ip, {
    required int seq,
    int? ttl,
    Duration timeout = const Duration(seconds: 1),
  }) async => sample(ip, seq, lossEvery: lossEvery);

  static ProbeResult sample(String ip, int seq, {int lossEvery = 0}) {
    if (lossEvery > 0 && seq % lossEvery == 0) {
      return ProbeResult(seq: seq, kind: ProbeKind.timeout);
    }
    // Smooth ~24 ms baseline with periodic congestion bumps.
    final rtt =
        24 + 6 * math.sin(seq / 3) + (seq % 17 == 0 ? 35 : 0) + (seq % 5) * 0.7;
    return ProbeResult(
      seq: seq,
      kind: ProbeKind.echoReply,
      from: ip,
      rttMs: rtt,
    );
  }

  @override
  PingSummary summarize(List<double?> rttsMs) {
    final ok = rttsMs.whereType<double>().toList();
    if (ok.isEmpty) {
      return PingSummary(
        sent: BigInt.from(rttsMs.length),
        received: BigInt.zero,
        lossPct: rttsMs.isEmpty ? 0 : 100,
      );
    }
    final avg = ok.reduce((a, b) => a + b) / ok.length;
    final variance = ok.length < 2
        ? null
        : ok.map((v) => (v - avg) * (v - avg)).reduce((a, b) => a + b) /
              (ok.length - 1);
    final sorted = [...ok]..sort();
    var jitter = 0.0;
    for (var i = 1; i < ok.length; i++) {
      jitter += (ok[i] - ok[i - 1]).abs();
    }
    return PingSummary(
      sent: BigInt.from(rttsMs.length),
      received: BigInt.from(ok.length),
      lossPct: (rttsMs.length - ok.length) * 100 / rttsMs.length,
      minMs: sorted.first,
      avgMs: avg,
      maxMs: sorted.last,
      stddevMs: variance == null ? null : math.sqrt(variance),
      jitterMs: ok.length < 2 ? null : jitter / (ok.length - 1),
      p95Ms:
          sorted[((sorted.length * 0.95).ceil() - 1).clamp(
            0,
            sorted.length - 1,
          )],
    );
  }

  /// Simulated path to any target: home router, ISP, a silent hop, an
  /// ECMP pair, a lossy transit hop, then the target itself.
  /// Addresses are from documentation ranges (RFC 1918 / RFC 5737).
  static const _path = <List<String>>[
    ['192.168.1.1'],
    ['10.20.0.1'],
    [], // filters ICMP: no reply
    ['198.51.100.17', '198.51.100.21'], // load-balanced
    ['203.0.113.9'],
    ['203.0.113.130'],
  ];
  static const _baseMs = [1.1, 4.6, 0.0, 11.8, 19.5, 23.9];

  @override
  Future<TraceHop> traceHop(
    String ip, {
    required int ttl,
    required int firstSeq,
    int probes = 3,
    Duration timeout = const Duration(seconds: 1),
  }) async => hop(ip, ttl, firstSeq: firstSeq, probes: probes);

  static TraceHop hop(String ip, int ttl, {int firstSeq = 1, int probes = 3}) {
    final isTarget = ttl > _path.length;
    final responders = isTarget ? [ip] : _path[ttl - 1];
    final base = isTarget ? 24.6 : _baseMs[ttl - 1];
    final results = <ProbeResult>[];
    for (var i = 0; i < probes; i++) {
      final seq = firstSeq + i;
      // Hop 5 drops one probe in three.
      if (responders.isEmpty || (ttl == 5 && i == 1)) {
        results.add(ProbeResult(seq: seq, kind: ProbeKind.timeout));
        continue;
      }
      results.add(
        ProbeResult(
          seq: seq,
          kind: isTarget ? ProbeKind.echoReply : ProbeKind.timeExceeded,
          from: responders[i % responders.length],
          rttMs: base + 0.4 * math.sin(seq * 1.7) + i * 0.3,
        ),
      );
    }
    final rtts = results.map((r) => r.rttMs).whereType<double>().toList();
    return TraceHop(
      ttl: ttl,
      probes: results,
      responders: <String>{
        for (final r in results)
          if (r.from != null) r.from!,
      }.toList(),
      lossPct: (probes - rtts.length) * 100 / probes,
      avgMs: rtts.isEmpty ? null : rtts.reduce((a, b) => a + b) / rtts.length,
      isFinal: isTarget,
    );
  }
}
