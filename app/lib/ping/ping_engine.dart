import '../src/rust/api/probe.dart' as rust;

export '../src/rust/api/probe.dart'
    show PingSummary, ProbeKind, ProbeResult, TraceHop;

/// Networking backend used by the UI. The real one calls the Rust core;
/// tests and screenshots use a fake so they run without the native library.
abstract class PingEngine {
  Future<String> resolve(String host);

  Future<rust.ProbeResult> ping(
    String ip, {
    required int seq,
    int? ttl,
    Duration timeout = const Duration(seconds: 1),
  });

  rust.PingSummary summarize(List<double?> rttsMs);

  /// Probe one TTL of a traceroute with [probes] parallel Echo Requests.
  Future<rust.TraceHop> traceHop(
    String ip, {
    required int ttl,
    required int firstSeq,
    int probes = 3,
    Duration timeout = const Duration(seconds: 1),
  });
}

class RustPingEngine implements PingEngine {
  const RustPingEngine();

  @override
  Future<String> resolve(String host) => rust.resolveIpv4(host: host);

  @override
  Future<rust.ProbeResult> ping(
    String ip, {
    required int seq,
    int? ttl,
    Duration timeout = const Duration(seconds: 1),
  }) => rust.ping(
    target: ip,
    seq: seq,
    ttl: ttl,
    timeoutMs: timeout.inMilliseconds,
  );

  @override
  rust.PingSummary summarize(List<double?> rttsMs) =>
      rust.summarize(rttsMs: rttsMs);

  @override
  Future<rust.TraceHop> traceHop(
    String ip, {
    required int ttl,
    required int firstSeq,
    int probes = 3,
    Duration timeout = const Duration(seconds: 1),
  }) => rust.traceHop(
    target: ip,
    ttl: ttl,
    firstSeq: firstSeq & 0xffff,
    probes: probes,
    timeoutMs: timeout.inMilliseconds,
  );
}
