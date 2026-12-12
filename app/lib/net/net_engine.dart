import '../src/rust/api/app.dart' as app;
import '../src/rust/api/bandwidth.dart' as bw;
import '../src/rust/api/lookup.dart' as lookup;
import '../src/rust/api/monitor.dart' as monitor;
import '../src/rust/api/netinfo.dart' as netinfo;
import '../src/rust/api/probe.dart' as probe;

export '../src/rust/api/bandwidth.dart'
    show BwDirection, BwEvent, BwProgress, BwProtocol, BwSummary;
export '../src/rust/api/lookup.dart'
    show AsnResult, DnsRecord, DnsResult, HopInfo, WhoisPart;
export '../src/rust/api/monitor.dart'
    show MonitorEvent, MonitorHop, MonitorSnapshot;
export '../src/rust/api/netinfo.dart' show IfAddress, NetInterface, PublicIp;
export '../src/rust/api/probe.dart'
    show PingSummary, ProbeKind, ProbeResult, TraceHop;

/// Networking backend used by the UI. The real one calls the Rust core;
/// tests and screenshots use a fake so they run without the native library.
abstract class NetEngine {
  /// Host name or IP literal → the address to probe (IPv4 or IPv6, in the
  /// system's preference order; NAT64-translated IPv4 on IPv6-only networks).
  Future<String> resolve(String host);

  Future<probe.ProbeResult> ping(
    String ip, {
    required int seq,
    int? ttl,
    Duration timeout = const Duration(seconds: 1),
  });

  probe.PingSummary summarize(List<double?> rttsMs);

  /// Probe one TTL of a traceroute with [probes] parallel Echo Requests.
  Future<probe.TraceHop> traceHop(
    String ip, {
    required int ttl,
    required int firstSeq,
    int probes = 3,
    Duration timeout = const Duration(seconds: 1),
  });

  /// The app version, e.g. `0.6.0`.
  String get appVersion;

  /// DNS record types offered in the UI ("A", "AAAA", "MX", …).
  List<String> get dnsRecordTypes;

  /// [server] is an IP ("9.9.9.9") or `null` for the default public resolvers.
  Future<lookup.DnsResult> dnsQuery(String name, String type, {String? server});

  /// Origin AS of a public IP; `null` for private or unannounced addresses.
  Future<lookup.AsnResult?> asn(String ip);

  /// WHOIS chain from IANA to the most specific server.
  Future<List<lookup.WhoisPart>> whois(String query);

  /// Reverse DNS + ASN for a traceroute hop. Never throws.
  Future<lookup.HopInfo> hopInfo(String ip);

  /// Local interfaces with IP addresses; active non-loopback first.
  Future<List<netinfo.NetInterface>> interfaces();

  /// Public address the internet sees (asked over DNS) plus its ASN.
  /// Throws when there is no connectivity for that family.
  Future<netinfo.PublicIp> publicIp({required bool ipv6});

  /// Start a bandwidth test against an xfr server ("host[:port]").
  /// Throws for an invalid configuration (e.g. a bad address).
  BandwidthRun startBandwidth({
    required String server,
    required bw.BwProtocol protocol,
    required bw.BwDirection direction,
    int streams = 1,
    Duration duration = const Duration(seconds: 10),
    int? bitrateMbps,
    String? psk,
  });

  /// Start a continuous path monitor toward an IPv4 or IPv6 address.
  MonitorSession openMonitor(
    String ip, {
    int maxHops = 30,
    Duration timeout = const Duration(seconds: 1),
  });
}

/// A running bandwidth test: live [events] ending with one carrying the
/// result; errors arrive as stream errors.
abstract class BandwidthRun {
  Stream<bw.BwEvent> get events;

  /// Stop early; the stream then ends with the partial result.
  void cancel();

  void dispose();
}

class _RustBandwidthRun implements BandwidthRun {
  _RustBandwidthRun(this._s) : events = _s.run();

  final bw.BandwidthSession _s;

  @override
  final Stream<bw.BwEvent> events;

  @override
  void cancel() => _s.cancel();

  @override
  void dispose() => _s.dispose();
}

/// A running path monitor: each [round] probes every hop once.
abstract class MonitorSession {
  Future<monitor.MonitorSnapshot> round();

  /// The whole session as JSON (format `hoplens-monitor/1`).
  String exportJson();

  void dispose();
}

class _RustMonitorSession implements MonitorSession {
  _RustMonitorSession(this._m);

  final monitor.PathMonitor _m;

  @override
  Future<monitor.MonitorSnapshot> round() => _m.round();

  @override
  String exportJson() => _m.exportJson();

  @override
  void dispose() => _m.dispose();
}

class RustNetEngine implements NetEngine {
  const RustNetEngine();

  @override
  Future<String> resolve(String host) => probe.resolveHost(host: host);

  @override
  Future<probe.ProbeResult> ping(
    String ip, {
    required int seq,
    int? ttl,
    Duration timeout = const Duration(seconds: 1),
  }) => probe.ping(
    target: ip,
    seq: seq,
    ttl: ttl,
    timeoutMs: timeout.inMilliseconds,
  );

  @override
  probe.PingSummary summarize(List<double?> rttsMs) =>
      probe.summarize(rttsMs: rttsMs);

  @override
  Future<probe.TraceHop> traceHop(
    String ip, {
    required int ttl,
    required int firstSeq,
    int probes = 3,
    Duration timeout = const Duration(seconds: 1),
  }) => probe.traceHop(
    target: ip,
    ttl: ttl,
    firstSeq: firstSeq & 0xffff,
    probes: probes,
    timeoutMs: timeout.inMilliseconds,
  );

  @override
  String get appVersion => app.appVersion();

  @override
  List<String> get dnsRecordTypes => lookup.dnsRecordTypes();

  @override
  Future<lookup.DnsResult> dnsQuery(
    String name,
    String type, {
    String? server,
  }) => lookup.dnsQuery(name: name, rtype: type, server: server);

  @override
  Future<lookup.AsnResult?> asn(String ip) => lookup.asnLookup(ip: ip);

  @override
  Future<List<lookup.WhoisPart>> whois(String query) =>
      lookup.whoisLookup(query: query);

  @override
  Future<lookup.HopInfo> hopInfo(String ip) => lookup.hopInfo(ip: ip);

  @override
  Future<List<netinfo.NetInterface>> interfaces() => netinfo.localInterfaces();

  @override
  Future<netinfo.PublicIp> publicIp({required bool ipv6}) =>
      netinfo.publicIp(ipv6: ipv6);

  @override
  BandwidthRun startBandwidth({
    required String server,
    required bw.BwProtocol protocol,
    required bw.BwDirection direction,
    int streams = 1,
    Duration duration = const Duration(seconds: 10),
    int? bitrateMbps,
    String? psk,
  }) => _RustBandwidthRun(
    bw.BandwidthSession(
      server: server,
      protocol: protocol,
      direction: direction,
      streams: streams,
      durationSecs: duration.inSeconds,
      bitrateMbps: bitrateMbps,
      psk: psk,
    ),
  );

  @override
  MonitorSession openMonitor(
    String ip, {
    int maxHops = 30,
    Duration timeout = const Duration(seconds: 1),
  }) => _RustMonitorSession(
    monitor.PathMonitor(
      target: ip,
      maxHops: maxHops,
      timeoutMs: timeout.inMilliseconds,
    ),
  );
}

/// Text of an error thrown across the bridge, without the wrapper.
/// The router on the first hop: a TTL 1 probe toward a public address, over
/// IPv4 first and IPv6 when the network has no IPv4 (IPv6-only / NAT64).
Future<probe.TraceHop> probeFirstHop(
  NetEngine engine, {
  int firstSeq = 0xf000,
}) async {
  try {
    return await engine.traceHop('1.1.1.1', ttl: 1, firstSeq: firstSeq);
  } catch (_) {
    return engine.traceHop('2606:4700:4700::1111', ttl: 1, firstSeq: firstSeq);
  }
}

String errorText(Object e) {
  final s = e.toString();
  return s.startsWith('AnyhowException(') ? s.substring(16, s.length - 1) : s;
}
