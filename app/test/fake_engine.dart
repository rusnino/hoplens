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
}
