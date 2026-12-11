import '../src/rust/api/probe.dart' as rust;

export '../src/rust/api/probe.dart' show PingSummary, ProbeKind, ProbeResult;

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
}
