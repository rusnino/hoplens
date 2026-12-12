import '../src/rust/api/lookup.dart' as lookup;
import '../src/rust/api/netinfo.dart' as netinfo;
import '../src/rust/api/probe.dart' as probe;

export '../src/rust/api/lookup.dart'
    show AsnResult, DnsRecord, DnsResult, HopInfo, WhoisPart;
export '../src/rust/api/netinfo.dart' show IfAddress, NetInterface, PublicIp;
export '../src/rust/api/probe.dart'
    show PingSummary, ProbeKind, ProbeResult, TraceHop;

/// Networking backend used by the UI. The real one calls the Rust core;
/// tests and screenshots use a fake so they run without the native library.
abstract class NetEngine {
  /// Host name or IPv4 literal → IPv4 address string.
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

  /// DNS record types offered in the UI ("A", "AAAA", "MX", …).
  List<String> get dnsRecordTypes;

  /// [server] is an IP ("9.9.9.9") or `null` for 1.1.1.1 → 8.8.8.8.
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
}

class RustNetEngine implements NetEngine {
  const RustNetEngine();

  @override
  Future<String> resolve(String host) => probe.resolveIpv4(host: host);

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
}

/// Text of an error thrown across the bridge, without the wrapper.
String errorText(Object e) {
  final s = e.toString();
  return s.startsWith('AnyhowException(') ? s.substring(16, s.length - 1) : s;
}
