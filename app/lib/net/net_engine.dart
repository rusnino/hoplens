import 'dart:math';
import 'dart:typed_data';

import 'package:flutter/services.dart';

import '../src/rust/api/app.dart' as app;
import '../src/rust/api/bandwidth.dart' as bw;
import '../src/rust/api/doctor.dart' as dr;
import '../src/rust/api/lookup.dart' as lookup;
import '../src/rust/api/monitor.dart' as monitor;
import '../src/rust/api/netinfo.dart' as netinfo;
import '../src/rust/api/probe.dart' as probe;
import '../src/rust/api/scan.dart' as scan;
import '../src/rust/api/tls.dart' as tls;
import '../src/rust/api/wol.dart' as wol;
import 'nearby.dart';

export '../src/rust/api/bandwidth.dart'
    show BwDirection, BwEvent, BwProgress, BwProtocol, BwServer, BwSummary;
export '../src/rust/api/doctor.dart'
    show
        DoctorChange,
        DoctorEvent,
        DoctorLayer,
        DoctorReport,
        DoctorSaved,
        DoctorStep;
export '../src/rust/api/lookup.dart'
    show AsnResult, DnsRecord, DnsResult, HopInfo, WhoisPart;
export '../src/rust/api/monitor.dart'
    show MonitorEvent, MonitorHop, MonitorSnapshot;
export '../src/rust/api/netinfo.dart' show IfAddress, NetInterface, PublicIp;
export 'nearby.dart';
export '../src/rust/api/scan.dart'
    show
        LanEvent,
        LanHost,
        LanNeighbour6,
        LanNetwork,
        LanPhase,
        OpenPort,
        PortScanEvent,
        PortWeb;
export '../src/rust/api/tls.dart'
    show
        TlsAccepts,
        TlsGroup,
        TlsCert,
        TlsHttp,
        TlsOcsp,
        TlsReport,
        TlsRevocation,
        TlsSct,
        TlsSctCheck,
        TlsTransparency,
        TlsSuite,
        TlsVersionAnswer;
export '../src/rust/api/wol.dart' show WakeResult;
export '../src/rust/api/probe.dart'
    show
        BlackHoleHops,
        IpFamily,
        MtuEvent,
        TraceProtocol,
        MtuHop,
        MtuProbe,
        MtuProbeKind,
        MultipathHop,
        PathMtu,
        PathRouter,
        PingSummary,
        ProbeKind,
        ProbeResult,
        TraceHop;

/// Networking backend used by the UI. The real one calls the Rust core;
/// tests and screenshots use a fake so they run without the native library.
abstract class NetEngine {
  /// Host name or IP literal → the address to probe. Automatic: IPv4
  /// or IPv6 in the system's preference order, NAT64-translated IPv4 on
  /// IPv6-only networks. IPv4 or IPv6: that version only
  /// (IPv6 reaches an IPv4-only host through NAT64), or an error saying why
  /// there is no such address.
  Future<String> resolve(
    String host, {
    probe.IpFamily family = probe.IpFamily.auto,
  });

  /// The first of [count] consecutive Paris flow ids for a trace, none of
  /// them held by an open socket of the app (a path monitor's): sharing an
  /// id would take the other socket's replies.
  int flowBase({int count = 32});

  Future<probe.ProbeResult> ping(
    String ip, {
    required int seq,
    int? ttl,
    Duration timeout = const Duration(seconds: 1),
  });

  probe.PingSummary summarize(List<double?> rttsMs);

  /// Probe one TTL of a traceroute with [probes] parallel Echo Requests
  /// (or UDP datagrams, [protocol]). With [flow] (Paris traceroute) they all
  /// belong to that load-balancing flow, so the same flow at every TTL keeps
  /// the trace on one path.
  Future<probe.TraceHop> traceHop(
    String ip, {
    required int ttl,
    required int firstSeq,
    int probes = 3,
    Duration timeout = const Duration(seconds: 1),
    int? flow,
    probe.TraceProtocol protocol = probe.TraceProtocol.icmp,
  });

  /// One TTL of an "all paths" trace: one probe per flow from [flowBase]
  /// until every router of the hop is found with 95 % confidence. Use the
  /// same [flowBase] at every TTL; it uses `sent` sequence numbers.
  Future<probe.MultipathHop> traceHopMultipath(
    String ip, {
    required int ttl,
    required int firstSeq,
    required int flowBase,
    Duration timeout = const Duration(seconds: 1),
    probe.TraceProtocol protocol = probe.TraceProtocol.icmp,
  });

  /// Traces can go over UDP (Android; iOS gives UDP sockets no Time
  /// Exceeded).
  bool get udpTraceSupported;

  /// Path MTU discovery: one event per probe, the last one with the result.
  /// Cancelling the subscription stops the search.
  Stream<probe.MtuEvent> pathMtu(
    String ip, {
    int max = 1500,
    Duration timeout = const Duration(seconds: 1),
  });

  /// IPv4 subnets of Wi-Fi, Ethernet and hotspot interfaces a LAN scan can
  /// cover (a /24 at most around this device).
  Future<List<scan.LanNetwork>> lanNetworks();

  /// Find the devices of a subnet such as "192.168.1.0/24". A device's
  /// address can come again with more details. Cancelling stops the scan.
  Stream<scan.LanEvent> lanScan(String cidr);

  /// The common ports (about 100 services), ascending.
  Future<List<int>> commonPorts();

  /// Parse "22, 80, 8000-8100"; throws with an explanation when invalid.
  Future<List<int>> parsePorts(String spec);

  /// TCP connect scan of [ports] on [ip]. Cancelling stops the scan. The
  /// open web and TLS ports are asked what they are afterwards (`GET /`, a
  /// TLS check), as [host] when the user typed a name.
  Stream<scan.PortScanEvent> scanPorts(
    String ip,
    List<int> ports, {
    String? host,
  });

  /// TLS check of [target]: "host", "host:port", "[v6]:port" or an
  /// `https://` address (port 443 by default). A certificate problem is in
  /// the report's verdict; it throws only when no connection is made.
  Future<tls.TlsReport> tlsCheck(
    String target, {
    probe.IpFamily family = probe.IpFamily.auto,
  });

  /// Which TLS versions (SSL 3.0 to 1.3) and cipher suites the server at
  /// [target] accepts: hand-built ClientHellos, one connection each. Throws
  /// when no connection is made or STARTTLS is refused.
  Future<tls.TlsAccepts> tlsAccepts(
    String target, {
    probe.IpFamily family = probe.IpFamily.auto,
  });

  /// Whether the certificate [chain] (DER, its own first) was revoked, as
  /// its CA says: its OCSP responder, else its CRL. Never throws: no answer
  /// is a status of its own.
  Future<tls.TlsRevocation> tlsRevocation(List<Uint8List> chain);

  /// The SCTs of the certificate [chain] (DER, its own first) and those
  /// the server at [target] sends in a TLS 1.2 handshake, their signatures
  /// checked against the browsers' log list. Never throws.
  Future<tls.TlsTransparency> tlsTransparency(
    String target,
    List<Uint8List> chain, {
    probe.IpFamily family = probe.IpFamily.auto,
  });

  /// The doctor's layers, in the order it checks them.
  List<dr.DoctorLayer> get doctorLayers;

  /// "Why doesn't it work": the network checked layer by layer (and
  /// [target] at the end), an event as each layer starts, then the report.
  /// [time] and [os] go into its JSON ("2026-12-19 10:15 +0500",
  /// "Android 15"), with the phone's proxy settings.
  Stream<dr.DoctorEvent> doctor({
    String? target,
    required String time,
    required String os,
  });

  /// What changed from [baseline], a run saved while the network worked,
  /// to [now] (both `hoplens-doctor/1` JSON); throws for one that is not.
  List<dr.DoctorChange> doctorChanges(String baseline, String now);

  /// A saved `hoplens-doctor/1` run read back for the screen — the phone's,
  /// or one `hoplens doctor --save` wrote on a computer; throws for text
  /// that is not one.
  dr.DoctorSaved doctorOpen(String json);

  /// A MAC address in any common spelling ("00-1A-2B-3C-4D-5E",
  /// "001a.2b3c.4d5e"), as `00:1a:2b:3c:4d:5e`; throws when it is not one.
  String normalizeMac(String mac);

  /// Wake-on-LAN: the magic packet for [mac] to UDP [port], at the
  /// broadcast addresses of the networks the phone is on, or only at [to]
  /// (a host or an IP address) when given.
  Future<wol.WakeResult> wakeOnLan(String mac, {String? to, int port = 9});

  /// The app version, e.g. `0.6.0`.
  String get appVersion;

  /// DNS record types offered in the UI ("A", "AAAA", "MX", …).
  List<String> get dnsRecordTypes;

  /// [server] is an IP ("9.9.9.9") or `null` for the default public resolvers.
  Future<lookup.DnsResult> dnsQuery(String name, String type, {String? server});

  /// The DNS servers of the network the phone is on, as the system has
  /// them (link-local addresses left out); empty when unknown.
  Future<List<String>> systemDnsServers();

  /// Servers of DNS-SD service [type] (such as `_xfr._tcp`) that announce
  /// themselves on the local network, looked for during [timeout]:
  /// `NWBrowser` on iOS, `NsdManager` on Android.
  Future<List<NearbyServer>> nearbyServers(
    String type, {
    Duration timeout = const Duration(seconds: 4),
  });

  /// Services of the DNS-SD [types] that devices on the local network
  /// announce, looked for during [timeout], each resolved to an address:
  /// the LAN scan's device names ([localServiceKinds]).
  Future<List<LocalService>> localServices(
    List<String> types, {
    Duration timeout = const Duration(seconds: 5),
  });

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

  /// Start a bandwidth test against a server ("host[:port]").
  /// Throws for an invalid configuration (e.g. a bad address).
  /// [kind]: an xfr server (TCP, UDP, QUIC, PSK) or an iperf3 server (TCP,
  /// UDP), whose [extraPorts] are tried while one is busy.
  BandwidthRun startBandwidth({
    bw.BwServer kind = bw.BwServer.xfr,
    required String server,
    List<int> extraPorts = const [],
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
  int flowBase({int count = 32}) => probe.randomFlowBase(width: count);

  @override
  Future<String> resolve(
    String host, {
    probe.IpFamily family = probe.IpFamily.auto,
  }) => probe.resolveHost(host: host, family: family);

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
    int? flow,
    probe.TraceProtocol protocol = probe.TraceProtocol.icmp,
  }) => probe.traceHop(
    target: ip,
    ttl: ttl,
    firstSeq: firstSeq & 0xffff,
    probes: probes,
    timeoutMs: timeout.inMilliseconds,
    flow: flow,
    protocol: protocol,
  );

  @override
  Future<probe.MultipathHop> traceHopMultipath(
    String ip, {
    required int ttl,
    required int firstSeq,
    required int flowBase,
    Duration timeout = const Duration(seconds: 1),
    probe.TraceProtocol protocol = probe.TraceProtocol.icmp,
  }) => probe.traceHopMultipath(
    target: ip,
    ttl: ttl,
    firstSeq: firstSeq & 0xffff,
    flowBase: flowBase & 0xffff,
    timeoutMs: timeout.inMilliseconds,
    protocol: protocol,
  );

  @override
  bool get udpTraceSupported => probe.udpTraceSupported();

  @override
  Stream<probe.MtuEvent> pathMtu(
    String ip, {
    int max = 1500,
    Duration timeout = const Duration(seconds: 1),
  }) => probe.pathMtu(target: ip, max: max, timeoutMs: timeout.inMilliseconds);

  @override
  Future<List<scan.LanNetwork>> lanNetworks() => scan.lanNetworks();

  @override
  Stream<scan.LanEvent> lanScan(String cidr) => scan.lanScan(cidr: cidr);

  @override
  Future<List<int>> commonPorts() => scan.commonPorts();

  @override
  Future<List<int>> parsePorts(String spec) => scan.parsePorts(spec: spec);

  @override
  Stream<scan.PortScanEvent> scanPorts(
    String ip,
    List<int> ports, {
    String? host,
  }) =>
      scan.scanPorts(target: ip, host: host, ports: Uint16List.fromList(ports));

  @override
  Future<tls.TlsReport> tlsCheck(
    String target, {
    probe.IpFamily family = probe.IpFamily.auto,
  }) => tls.tlsCheck(target: target, family: family);

  @override
  Future<tls.TlsRevocation> tlsRevocation(List<Uint8List> chain) =>
      tls.tlsRevocation(chain: chain);

  @override
  Future<tls.TlsTransparency> tlsTransparency(
    String target,
    List<Uint8List> chain, {
    probe.IpFamily family = probe.IpFamily.auto,
  }) => tls.tlsTransparency(target: target, family: family, chain: chain);

  @override
  Future<tls.TlsAccepts> tlsAccepts(
    String target, {
    probe.IpFamily family = probe.IpFamily.auto,
  }) => tls.tlsAccepts(target: target, family: family);

  @override
  List<dr.DoctorLayer> get doctorLayers => dr.doctorLayers();

  @override
  Stream<dr.DoctorEvent> doctor({
    String? target,
    required String time,
    required String os,
  }) async* {
    // Phones have no resolv.conf: the platform names the DNS servers.
    final dns = await systemDnsServers();
    yield* dr.doctorRun(
      target: target,
      dnsServers: dns,
      proxy: await _systemProxy(),
      time: time,
      os: os,
    );
  }

  /// The proxy settings of the network the phone is on ("system HTTP proxy
  /// 10.0.0.1:3128", "system proxy auto-config (PAC) http://…"), worded as
  /// `hoplens doctor` words a desktop's; empty when there is none.
  Future<List<String>> _systemProxy() async {
    try {
      return await const MethodChannel('hoplens/net')
              .invokeListMethod<String>('proxy') ??
          const [];
    } on MissingPluginException {
      return const [];
    } on PlatformException {
      return const [];
    }
  }

  @override
  List<dr.DoctorChange> doctorChanges(String baseline, String now) =>
      dr.doctorChanges(baseline: baseline, now: now);

  @override
  dr.DoctorSaved doctorOpen(String json) => dr.doctorOpen(json: json);

  @override
  String normalizeMac(String mac) => wol.normalizeMac(mac: mac);

  @override
  Future<wol.WakeResult> wakeOnLan(String mac, {String? to, int port = 9}) =>
      wol.wakeOnLan(mac: mac, to: to, port: port);

  @override
  String get appVersion => app.appVersion();

  @override
  List<String> get dnsRecordTypes => lookup.dnsRecordTypes();

  @override
  Future<List<String>> systemDnsServers() async {
    try {
      final servers =
          await const MethodChannel('hoplens/net')
              .invokeListMethod<String>('dnsServers') ??
          const [];
      return usableDnsServers(servers);
    } on MissingPluginException {
      return const [];
    } on PlatformException {
      return const [];
    }
  }

  @override
  Future<List<NearbyServer>> nearbyServers(
    String type, {
    Duration timeout = const Duration(seconds: 4),
  }) async {
    final found = await _browse([type], timeout);
    return {...found.map(NearbyServer.fromMap).nonNulls}.toList();
  }

  @override
  Future<List<LocalService>> localServices(
    List<String> types, {
    Duration timeout = const Duration(seconds: 5),
  }) async {
    final found = await _browse(types, timeout);
    return {...found.map(LocalService.fromMap).nonNulls}.toList();
  }

  /// DNS-SD on the platform: `NWBrowser` on iOS, `NsdManager` on Android.
  static Future<List<Object?>> _browse(
    List<String> types,
    Duration timeout,
  ) async {
    try {
      return await const MethodChannel('hoplens/net').invokeListMethod<Object?>(
            'browse',
            {'types': types, 'timeoutMs': timeout.inMilliseconds},
          ) ??
          const [];
    } on MissingPluginException {
      return const [];
    } on PlatformException catch (e) {
      throw Exception(e.message ?? 'cannot look for services on this network');
    }
  }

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
    bw.BwServer kind = bw.BwServer.xfr,
    required String server,
    List<int> extraPorts = const [],
    required bw.BwProtocol protocol,
    required bw.BwDirection direction,
    int streams = 1,
    Duration duration = const Duration(seconds: 10),
    int? bitrateMbps,
    String? psk,
  }) => _RustBandwidthRun(
    bw.BandwidthSession(
      kind: kind,
      server: server,
      extraPorts: Uint16List.fromList(extraPorts),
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

/// First of [count] consecutive load-balancing flow ids for a new trace,
/// random so that runs differ, inside the usual ephemeral range
/// (32768–60999), where Android lets the app bind ping sockets to them.
int randomFlowBase({int count = 32, Random? random}) =>
    32768 + (random ?? Random()).nextInt(60999 - 32768 - count + 2);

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

/// Text of an error thrown across the bridge, without the wrapper.
String errorText(Object e) {
  var s = e.toString();
  if (s.startsWith('AnyhowException(')) s = s.substring(16, s.length - 1);
  // The bridge keeps backtraces out (app/rust/src/errors.rs); should one
  // slip through, the user still sees only the message.
  final trace = s.indexOf('\n\nStack backtrace:');
  return trace < 0 ? s : s.substring(0, trace);
}

/// Addresses our resolver can use: no link-local (they need a scope).
List<String> usableDnsServers(Iterable<String> servers) => [
  for (final s in servers)
    if (s.trim().isNotEmpty && !s.toLowerCase().startsWith('fe80:')) s.trim(),
];
