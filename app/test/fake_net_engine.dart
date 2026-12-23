import 'dart:async';
import 'dart:convert';
import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/foundation.dart'
    show TargetPlatform, defaultTargetPlatform;

import 'package:hoplens/net/net_engine.dart';
import 'package:hoplens/net/local_network.dart';

/// Deterministic stand-in for the Rust core: no sockets, no native library.
class FakeNetEngine implements NetEngine {
  @override
  int flowBase({int count = 32}) => randomFlowBase(count: count);

  FakeNetEngine({this.lossEvery = 0});

  /// Every n-th probe times out (0 = never).
  final int lossEvery;

  /// IPv6-only network with NAT64 (like App Review's test network).
  bool noIpv4 = false;

  static const noIpv4Route =
      'This network has no IPv4 route. Try a host name or an IPv6 address.';

  /// example.com's addresses in the fake world (dual-stack).
  static const exampleV4 = '93.184.215.14';
  static const exampleV6 = '2606:2800:21f:cb07:6820:80da:af6b:8b2c';

  /// Every [resolve] call: host and IP version, in order.
  final resolved = <(String, IpFamily)>[];

  @override
  Future<String> resolve(String host, {IpFamily family = IpFamily.auto}) async {
    host = host.trim();
    resolved.add((host, family));
    if (host.endsWith('.invalid')) {
      throw Exception(
        'cannot resolve $host: failed to lookup address '
        'information: Name or service not known',
      );
    }
    const change = '. Choose another IP version for this target.';
    switch (family) {
      case IpFamily.auto:
        final ip = host == 'example.com' ? exampleV4 : host;
        if (noIpv4 && !ip.contains(':')) return nat64(ip);
        return ip;
      case IpFamily.v4:
        if (host.contains(':')) {
          throw Exception('$host is an IPv6 address$change');
        }
        if (noIpv4) throw Exception('This network has no IPv4 route$change');
        return host == 'example.com' ? exampleV4 : host;
      case IpFamily.v6:
        if (host == 'example.com') return exampleV6;
        final v4 = RegExp(r'^\d+\.\d+\.\d+\.\d+$').hasMatch(host);
        return v4 ? nat64(host) : host;
    }
  }

  /// The well-known NAT64 prefix 64:ff9b::/96 in front of [v4].
  static String nat64(String v4) {
    final o = v4.split('.').map(int.parse).toList();
    String h(int a, int b) => ((a << 8) | b).toRadixString(16);
    return '64:ff9b::${h(o[0], o[1])}:${h(o[2], o[3])}';
  }

  /// iOS with Local Network access turned off for the app.
  bool denyLocalNetwork = false;

  void _checkRoute(String ip) {
    if (noIpv4 && !ip.contains(':')) throw Exception(noIpv4Route);
    if (denyLocalNetwork && isLocalAddress(ip)) {
      throw Exception(
        '$localNetworkDenied, so iOS blocks probes to $ip. Turn it on in '
        'Settings › Privacy & Security › Local Network.',
      );
    }
  }

  @override
  Future<ProbeResult> ping(
    String ip, {
    required int seq,
    int? ttl,
    Duration timeout = const Duration(seconds: 1),
  }) async {
    _checkRoute(ip);
    final asleep = asleepFor[ip] ?? 0;
    if (asleep > 0) {
      asleepFor[ip] = asleep - 1;
      return ProbeResult(seq: seq, kind: ProbeKind.timeout);
    }
    return sample(ip, seq, lossEvery: lossEvery);
  }

  /// Hosts that do not answer ping yet: how many pings each still misses
  /// (a computer waking from Wake-on-LAN).
  final asleepFor = <String, int>{};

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
  static const _path6 = <List<String>>[
    ['2001:db8:4a::1'],
    ['2001:db8:100::1'],
    [],
    ['2001:db8:200::17', '2001:db8:200::21'],
    ['2001:db8:300::9'],
    ['2001:db8:300::130'],
  ];
  static const _baseMs = [1.1, 4.6, 0.0, 11.8, 19.5, 23.9];

  /// Android in the fake world unless a test says otherwise.
  bool udp = true;

  @override
  bool get udpTraceSupported => udp;

  /// The protocol of every trace hop asked for, in order.
  final traceProtocols = <TraceProtocol>[];

  @override
  Future<TraceHop> traceHop(
    String ip, {
    required int ttl,
    required int firstSeq,
    int probes = 3,
    Duration timeout = const Duration(seconds: 1),
    int? flow,
    TraceProtocol protocol = TraceProtocol.icmp,
  }) async {
    _checkRoute(ip);
    traceProtocols.add(protocol);
    return hop(
      ip,
      ttl,
      firstSeq: firstSeq,
      probes: probes,
      paris: flow != null,
    );
  }

  /// One TTL of the simulated path. [paris]: all probes are one flow, so a
  /// load-balanced hop shows only its first router (whatever the flow id,
  /// to keep screenshots deterministic).
  static TraceHop hop(
    String ip,
    int ttl, {
    int firstSeq = 1,
    int probes = 3,
    bool paris = false,
  }) {
    final isTarget = ttl > _path.length;
    final path = ip.contains(':') ? _path6 : _path;
    final all = isTarget ? [ip] : path[ttl - 1];
    final responders = paris ? all.take(1).toList() : all;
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

  @override
  Future<MultipathHop> traceHopMultipath(
    String ip, {
    required int ttl,
    required int firstSeq,
    required int flowBase,
    Duration timeout = const Duration(seconds: 1),
    TraceProtocol protocol = TraceProtocol.icmp,
  }) async {
    _checkRoute(ip);
    traceProtocols.add(protocol);
    return multipathHop(ip, ttl, flowBase: flowBase);
  }

  /// One TTL of an "all paths" trace on the simulated path, as the
  /// Multipath Detection Algorithm probes it: 6 flows while one router
  /// answers, 11 once two do; flows alternate over the load-balanced pair;
  /// hop 5 loses one flow in three.
  static MultipathHop multipathHop(String ip, int ttl, {int flowBase = 40000}) {
    final isTarget = ttl > _path.length;
    final path = ip.contains(':') ? _path6 : _path;
    final responders = isTarget ? [ip] : path[ttl - 1];
    final base = isTarget ? 24.6 : _baseMs[ttl - 1];
    final sent = responders.length > 1 ? 11 : 6;
    final flows = <String, List<int>>{};
    var lost = 0;
    for (var i = 0; i < sent; i++) {
      if (responders.isEmpty || (ttl == 5 && i % 3 == 1)) {
        lost++;
        continue;
      }
      flows.putIfAbsent(responders[i % responders.length], () => []).add(i);
    }
    var n = 0;
    return MultipathHop(
      ttl: ttl,
      routers: [
        for (final MapEntry(key: address, value: ids) in flows.entries)
          PathRouter(
            address: address,
            flows: Uint16List.fromList([for (final i in ids) flowBase + i]),
            avgMs: base + 0.3 * n++,
            isTarget: isTarget,
          ),
      ],
      sent: sent,
      lost: lost,
      isFinal: isTarget,
    );
  }

  /// Path MTU scenario: [mtuBlackHole] = a router drops large packets
  /// silently (found by timeouts); otherwise the home router runs PPPoE and
  /// reports 1492.
  bool mtuBlackHole = false;

  /// Jumbo LAN (this device's link takes 9000) for local targets: does the
  /// switch pass 9000-byte frames? Null: an ordinary 1500 link.
  bool? jumboPasses;

  @override
  Stream<MtuEvent> pathMtu(
    String ip, {
    int max = 1500,
    Duration timeout = const Duration(seconds: 1),
  }) async* {
    _checkRoute(ip);
    final jumbo = jumboPasses;
    final result = jumbo != null && isLocalAddress(ip)
        ? jumboResult(passes: jumbo)
        : pathMtuResult(ip, blackHole: mtuBlackHole);
    for (final p in result.probes) {
      yield MtuEvent(probe: p);
    }
    yield MtuEvent(result: result);
  }

  /// A jumbo LAN: 9000 passes, or a switch drops everything above 1500.
  static PathMtu jumboResult({required bool passes}) {
    MtuProbe reply(int size) =>
        MtuProbe(size: size, kind: MtuProbeKind.reply, rttMs: 0.4);
    MtuProbe silent(int size) =>
        MtuProbe(size: size, kind: MtuProbeKind.timeout);
    if (passes) {
      return PathMtu(
        mtu: 9000,
        exact: true,
        tcpMss: 8960,
        blackHole: false,
        localLimit: false,
        linkMtu: 9000,
        largestTried: 9000,
        probes: [reply(44), reply(9000)],
      );
    }
    return PathMtu(
      mtu: 1500,
      exact: true,
      tcpMss: 1460,
      blackHole: true,
      localLimit: false,
      linkMtu: 9000,
      largestTried: 9000,
      probes: [
        reply(44),
        for (final s in [9000, 4470, 4352]) silent(s),
        reply(1500),
        silent(1501),
      ],
      blackHoleTrace: const BlackHoleHops(
        small: 1500,
        large: 1501,
        hops: [
          MtuHop(
            ttl: 1,
            isTarget: true,
            smallAnswered: true,
            largeReached: false,
          ),
        ],
        lostAt: 1,
      ),
    );
  }

  static PathMtu pathMtuResult(String ip, {bool blackHole = false}) {
    final v6 = ip.contains(':');
    final smallest = v6 ? 64 : 44;
    MtuProbe reply(int size) => MtuProbe(
      size: size,
      kind: MtuProbeKind.reply,
      rttMs: 24.1 + size / 1000,
    );
    MtuProbe silent(int size) =>
        MtuProbe(size: size, kind: MtuProbeKind.timeout);
    if (blackHole) {
      // Plateaus down to 1420, then bisection to the byte.
      final probes = [
        reply(smallest),
        for (final s in [1500, 1492, 1480, 1472, 1460, 1440]) silent(s),
        reply(1420),
        silent(1430),
        reply(1425),
        reply(1427),
        reply(1428),
        silent(1429),
      ];
      // Hop by hop: 1429 bytes reach hop 2; hop 3 never answers; hop 4
      // answers small packets only. The drop is between hops 2 and 4.
      final path = v6 ? _path6 : _path;
      MtuHop hop(int ttl, {required bool large}) => MtuHop(
        ttl: ttl,
        router: path[ttl - 1].firstOrNull,
        isTarget: false,
        smallAnswered: path[ttl - 1].isNotEmpty,
        largeReached: large && path[ttl - 1].isNotEmpty,
      );
      return PathMtu(
        mtu: 1428,
        exact: true,
        tcpMss: 1428 - (v6 ? 60 : 40),
        blackHole: true,
        localLimit: false,
        largestTried: 1500,
        probes: probes,
        blackHoleTrace: BlackHoleHops(
          small: 1428,
          large: 1429,
          hops: [
            for (var ttl = 1; ttl <= path.length; ttl++)
              hop(ttl, large: ttl <= 2),
            MtuHop(
              ttl: path.length + 1,
              isTarget: true,
              smallAnswered: true,
              largeReached: false,
            ),
          ],
          reachedTtl: 2,
          reachedBy: path[1].first,
          lostAt: 4,
        ),
      );
    }
    final router = v6 ? _path6.first.first : _path.first.first;
    return PathMtu(
      mtu: 1492,
      exact: true,
      tcpMss: 1492 - (v6 ? 60 : 40),
      reportedBy: router,
      reportedMtu: 1492,
      blackHole: false,
      localLimit: false,
      largestTried: 1500,
      probes: [
        reply(smallest),
        MtuProbe(
          size: 1500,
          kind: MtuProbeKind.tooBig,
          from: router,
          reportedMtu: 1492,
        ),
        reply(1492),
      ],
    );
  }

  /// xfr servers announcing themselves on the fake network.
  List<NearbyServer> nearby = const [
    NearbyServer(name: 'nas', host: '192.168.1.10', port: 5201),
    NearbyServer(name: 'lab-box (2)', host: '192.168.1.60', port: 5202),
  ];

  /// Service types looked for, in order.
  final browsed = <String>[];

  @override
  Future<List<NearbyServer>> nearbyServers(
    String type, {
    Duration timeout = const Duration(seconds: 4),
  }) async {
    browsed.add(type);
    await Future<void>.delayed(const Duration(milliseconds: 300));
    return nearby;
  }

  /// Services the simulated home's devices announce over Bonjour: the
  /// router (no name), the NAS, the iPhone, the printer, Home Assistant,
  /// an Apple TV that neither ping nor TCP finds, and a device outside the
  /// /24 (another link's answer, left out).
  List<LocalService> localServicesFound = const [
    LocalService(
      type: '_smb._tcp',
      name: 'nas',
      host: '192.168.1.10',
      port: 445,
    ),
    LocalService(
      type: '_companion-link._tcp',
      name: "Ruslan's iPhone",
      host: '192.168.1.42',
      port: 49152,
    ),
    LocalService(
      type: '_ipp._tcp',
      name: 'HP LaserJet MFP M28w (1A2B3C)',
      host: '192.168.1.50',
      port: 631,
    ),
    LocalService(
      type: '_home-assistant._tcp',
      name: 'Home',
      host: '192.168.1.64',
      port: 8123,
    ),
    LocalService(
      type: '_airplay._tcp',
      name: 'Living Room',
      host: '192.168.1.70',
      port: 7000,
    ),
    LocalService(
      type: '_companion-link._tcp',
      name: 'Living Room',
      host: '192.168.1.70',
      port: 49153,
    ),
    LocalService(
      type: '_googlecast._tcp',
      name: 'Google-Nest-Mini-0123456789abcdef0123456789abcdef',
      host: '10.0.0.5',
      port: 8009,
      friendlyName: 'Kitchen speaker',
    ),
  ];

  /// Service types the LAN scan looked for, per call.
  final localBrowses = <List<String>>[];

  @override
  Future<List<LocalService>> localServices(
    List<String> types, {
    Duration timeout = const Duration(seconds: 5),
  }) async {
    localBrowses.add(types);
    await Future<void>.delayed(const Duration(milliseconds: 300));
    return [
      for (final s in localServicesFound)
        if (types.contains(s.type)) s,
    ];
  }

  /// No Wi-Fi or Ethernet subnet (mobile data only).
  bool noLan = false;

  /// A /16 Wi-Fi (with a wider /22 range) and a NetBird VPN instead of the
  /// home /24.
  bool bigLan = false;

  /// Ranges [lanScan] was asked for, in order.
  final scannedRanges = <String>[];

  @override
  Future<List<LanNetwork>> lanNetworks() async => noLan
      ? const []
      : bigLan
      ? const [
          LanNetwork(
            interface_: 'wlan0',
            kind: 'Wi-Fi',
            address: '10.20.30.40',
            prefix: 16,
            cidr: '10.20.30.0/24',
            hosts: 254,
            wideCidr: '10.20.28.0/22',
            wideHosts: 1022,
          ),
          LanNetwork(
            interface_: 'utun4',
            kind: 'VPN',
            address: '100.92.10.5',
            prefix: 16,
            cidr: '100.92.10.0/24',
            hosts: 254,
            wideCidr: '100.92.8.0/22',
            wideHosts: 1022,
          ),
        ]
      : const [
          LanNetwork(
            interface_: 'wlan0',
            kind: 'Wi-Fi',
            address: '192.168.1.23',
            prefix: 24,
            cidr: '192.168.1.0/24',
            hosts: 254,
          ),
        ];

  static const _services = {
    22: 'SSH',
    53: 'DNS',
    80: 'HTTP',
    443: 'HTTPS',
    445: 'SMB file sharing',
    631: 'IPP printing',
    8123: 'Home Assistant',
    9100: 'Printer (raw)',
    62078: 'iPhone / iPad sync',
  };

  /// The simulated home network: (address, ping ms, open ports, name, hint).
  /// .23 is this device; .42 (an iPhone) ignores ping and is found by TCP.
  static const _lan = [
    ('192.168.1.1', 1.2, [22, 53, 80, 443], 'openwrt.lan', 'Router'),
    (
      '192.168.1.10',
      0.9,
      [22, 80, 443, 445],
      'nas.lan',
      'Computer or NAS (file sharing)',
    ),
    ('192.168.1.23', 0.1, <int>[], null, null),
    ('192.168.1.42', null, [62078], 'iPhone.lan', 'iPhone or iPad'),
    ('192.168.1.50', 3.4, [80, 631, 9100], 'printer.lan', 'Printer'),
    ('192.168.1.64', 1.8, [22, 8123], 'homeassistant.lan', 'Home Assistant'),
    // A Windows PC: no DNS name the router knows, but it answers NetBIOS.
    ('192.168.1.77', 12.5, <int>[], null, null),
  ];

  /// NetBIOS answers (computer name, workgroup) by address.
  static const _netbios = {'192.168.1.77': ('DESKTOP-4F2K9', 'WORKGROUP')};

  static LanHost lanHost(int i, {bool ports = true, bool name = true}) {
    final (address, ping, open, host, hint) = _lan[i];
    return LanHost(
      address: address,
      pingMs: ping,
      tcpMs: open.isEmpty ? null : (ping ?? 45.0) * 0.8,
      openPorts: [
        if (ports)
          for (final p in open)
            OpenPort(port: p, service: _services[p], rttMs: (ping ?? 45) * 0.8),
      ],
      name: name ? host : null,
      netbiosName: name ? _netbios[address]?.$1 : null,
      workgroup: name ? _netbios[address]?.$2 : null,
      hint: ports
          ? hint ??
                (name && _netbios.containsKey(address)
                    ? 'Windows or Samba (NetBIOS)'
                    : null)
          : null,
      isSelf: address == '192.168.1.23',
    );
  }

  /// Every device of the simulated network, fully known.
  static List<LanHost> get lanHosts => [
    for (var i = 0; i < _lan.length; i++) lanHost(i),
  ];

  @override
  Stream<LanEvent> lanScan(String cidr) async* {
    scannedRanges.add(cidr);
    _checkRoute('192.168.1.1');
    const total = 254;
    final pinged = [
      for (var i = 0; i < _lan.length; i++)
        if (_lan[i].$2 != null) i,
    ];
    yield const LanEvent(
      neighbours6: [],
      phase: LanPhase.ping,
      done: 0,
      total: total,
    );
    for (final i in pinged) {
      yield LanEvent(
        neighbours6: const [],
        phase: LanPhase.ping,
        done: 0,
        total: total,
        host: lanHost(i, ports: false, name: false),
      );
    }
    final silent = total - pinged.length;
    yield LanEvent(
      neighbours6: const [],
      phase: LanPhase.tcp,
      done: 0,
      total: silent,
    );
    yield LanEvent(
      neighbours6: const [],
      phase: LanPhase.tcp,
      done: 120,
      total: silent,
      host: lanHost(3, name: false),
    );
    yield LanEvent(
      neighbours6: const [],
      phase: LanPhase.tcp,
      done: silent,
      total: silent,
    );
    final n = _lan.length;
    for (var i = 0; i < n; i++) {
      yield LanEvent(
        neighbours6: const [],
        phase: LanPhase.services,
        done: i + 1,
        total: n,
        host: lanHost(i, name: false),
      );
    }
    for (var i = 0; i < n; i++) {
      yield LanEvent(
        neighbours6: const [],
        phase: LanPhase.names,
        done: i + 1,
        total: n,
        host: lanHost(i),
      );
    }
    // The all-nodes ping: Android only, as the bridge does it.
    if (defaultTargetPlatform != TargetPlatform.android) return;
    yield const LanEvent(
      phase: LanPhase.ipv6,
      done: 0,
      total: 1,
      neighbours6: [],
      interface6: 'wlan0',
    );
    yield LanEvent(
      phase: LanPhase.ipv6,
      done: 1,
      total: 1,
      neighbours6: lanNeighbours6,
      interface6: 'wlan0',
    );
  }

  /// Who answers the IPv6 all-nodes ping on the simulated network, as the
  /// core groups and sorts them.
  static const lanNeighbours6 = [
    LanNeighbour6(
      addresses: ['2a02:6b8:1:2::1'],
      rttMs: 0.8,
      name: 'openwrt.lan',
      ipv4: '192.168.1.1',
    ),
    LanNeighbour6(
      addresses: [
        'fe80::211:32ff:fe4a:5b6c',
        '2a02:6b8:1:2:211:32ff:fe4a:5b6c',
      ],
      rttMs: 1.1,
      mac: '00:11:32:4a:5b:6c',
      name: 'nas.lan',
      ipv4: '192.168.1.10',
    ),
    LanNeighbour6(addresses: ['2a02:6b8:1:2:9c41:7d2e:a1b3:55f0'], rttMs: 24),
    LanNeighbour6(addresses: ['fe80::1'], rttMs: 0.7),
    LanNeighbour6(
      addresses: ['fe80::3e2a:f4ff:fe10:2030'],
      rttMs: 3.1,
      mac: '3c:2a:f4:10:20:30',
    ),
  ];

  @override
  Future<List<int>> commonPorts() async => const [
    21,
    22,
    23,
    25,
    53,
    80,
    110,
    135,
    139,
    143,
    443,
    445,
    3389,
    8080,
  ];

  @override
  Future<List<int>> parsePorts(String spec) async {
    final out = <int>{};
    for (final t in spec.split(RegExp(r'[,\s]+')).where((t) => t.isNotEmpty)) {
      final parts = t.split('-').map(int.tryParse).toList();
      final lo = parts.first;
      final hi = parts.length == 2 ? parts.last : lo;
      if (parts.length > 2 ||
          lo == null ||
          hi == null ||
          lo < 1 ||
          hi > 65535 ||
          lo > hi) {
        throw Exception('"$t" is not a port (1–65535) or range (8000-8100)');
      }
      for (var p = lo; p <= hi; p++) {
        out.add(p);
      }
    }
    if (out.isEmpty) throw Exception('no ports given');
    return out.toList()..sort();
  }

  @override
  Stream<PortScanEvent> scanPorts(
    String ip,
    List<int> ports, {
    String? host,
  }) async* {
    _checkRoute(ip);
    final banners = ip == '192.168.1.1'
        ? {22: 'SSH-2.0-dropbear_2022.83', 53: null, 80: null, 443: null}
        : {22: 'SSH-2.0-OpenSSH_9.6p1 Debian-3', 80: null, 443: null};
    const filtered = {135, 139, 445};
    var (done, open, closed, quiet) = (0, 0, 0, 0);
    for (final port in ports) {
      done++;
      OpenPort? found;
      if (banners.containsKey(port)) {
        open++;
        found = OpenPort(
          port: port,
          service: _services[port],
          banner: banners[port],
          rttMs: 21.4,
        );
      } else if (filtered.contains(port)) {
        quiet++;
      } else {
        closed++;
      }
      if (found != null || done % 25 == 0 || done == ports.length) {
        yield PortScanEvent(
          done: done,
          total: ports.length,
          open: open,
          closed: closed,
          filtered: quiet,
          unreachable: 0,
          openPort: found,
          webPending: 0,
        );
      }
    }
    // Then the open web and TLS ports, as the core asks them.
    final web = [
      for (final p in ports)
        if (banners.containsKey(p) && (p == 80 || p == 443)) p,
    ];
    if (web.isEmpty) return;
    PortScanEvent counts(int pending, [PortWeb? answer]) => PortScanEvent(
      done: done,
      total: ports.length,
      open: open,
      closed: closed,
      filtered: quiet,
      unreachable: 0,
      webPending: pending,
      web: answer,
    );
    yield counts(web.length);
    final router = ip == '192.168.1.1';
    final name = host ?? ip;
    for (final (i, port) in web.indexed) {
      await Future<void>.delayed(const Duration(milliseconds: 40));
      yield counts(
        web.length - i - 1,
        port == 80
            ? PortWeb(
                port: 80,
                status: router ? 302 : 301,
                server: router ? 'lighttpd/1.4.76' : 'nginx/1.26.2',
                location: router ? '/cgi-bin/luci/' : 'https://$name/',
              )
            : PortWeb(
                port: 443,
                status: router ? 403 : 200,
                server: router ? 'lighttpd/1.4.76' : 'nginx/1.26.2',
                tls: router ? _routerTls(ip) : _exampleTls(name, ip, port: 443),
              ),
      );
    }
    yield counts(0);
  }

  static const _doctorLayers = [
    ('interfaces', 'Interfaces'),
    ('gateway', 'Gateway'),
    ('internet', 'Internet'),
    ('dns', 'DNS'),
    ('web', 'Web'),
    ('ipv6', 'IPv6'),
    ('mtu', 'Path MTU'),
    ('target', 'Host'),
  ];

  @override
  List<DoctorLayer> get doctorLayers => [
    for (final (id, title) in _doctorLayers) DoctorLayer(id: id, title: title),
  ];

  /// What the doctor finds: 'ok', 'dns' (the network's DNS fails) or
  /// 'portal' (a captive portal).
  String doctorScenario = 'ok';

  /// The router the doctor finds; another one reads as a change.
  String doctorGateway = '192.168.1.1';

  /// The phone's proxy settings the doctor reports.
  List<String> doctorProxy = const [];

  /// Every [doctor] call: target, time and system.
  final doctored = <(String?, String, String)>[];

  @override
  Stream<DoctorEvent> doctor({
    String? target,
    required String time,
    required String os,
  }) async* {
    doctored.add((target, time, os));
    final t = target?.trim() ?? '';
    final steps = <DoctorStep>[];
    DoctorStep step(
      String layer,
      String status,
      String summary, {
      List<String> details = const [],
      String? advice,
    }) => DoctorStep(
      layer: layer,
      title: _doctorLayers.firstWhere((l) => l.$1 == layer).$2,
      status: status,
      summary: summary,
      details: details,
      advice: advice,
      elapsedMs: 120,
    );
    final dnsFails = doctorScenario == 'dns';
    final portal = doctorScenario == 'portal';
    for (final (id, _) in _doctorLayers) {
      if (id == 'target' && t.isEmpty) continue;
      yield DoctorEvent(layer: id);
      await Future<void>.delayed(const Duration(milliseconds: 300));
      steps.add(switch (id) {
        'interfaces' => step(
          id,
          'ok',
          'wlan0 192.168.1.23/24, 2a02:6b8:1:2::/64 (2 addresses)',
        ),
        'gateway' => step(id, 'ok', '$doctorGateway: 3/3 replies, 4.1 ms'),
        'internet' => step(
          id,
          'ok',
          'TCP 443 to 1.1.1.1 in 21 ms, 8.8.8.8 in 23 ms; ping 2/2',
        ),
        'dns' when dnsFails => step(
          id,
          'fail',
          'the system\'s DNS server (192.168.1.1) does not resolve names '
              '(timed out); public 1.1.1.1 answers in 9 ms',
          advice:
              'Restart the router, or set the DNS servers to 1.1.1.1 and '
              '8.8.8.8 in its settings.',
        ),
        'dns' => step(
          id,
          'ok',
          'the system resolver (192.168.1.1) answers in 12 ms; public '
              '1.1.1.1 9 ms, 8.8.8.8 11 ms',
        ),
        'web' when dnsFails => step(id, 'skip', 'needs DNS'),
        'web' when portal => step(
          id,
          'fail',
          'a captive portal: HTTP 302 to https://login.example.net/',
          advice: 'Sign in to the network in the browser.',
        ),
        'web' => step(
          id,
          'ok',
          'no captive portal (HTTP 204 in 95 ms); clock in sync (+0.02 s, '
              'NTP time.cloudflare.com)',
          details: [
            'HTTPS to www.google.com: TLS 1.3, a public certificate '
                'from WR2',
          ],
        ),
        'ipv6' => step(id, 'ok', 'TCP 443 to 2606:4700:4700::1111 in 24 ms'),
        'mtu' => step(
          id,
          'info',
          '1492 bytes, reported by 192.168.1.1 '
              '(PPPoE or a tunnel on the way)',
        ),
        _ when t == 'closed.test' => step(
          id,
          'fail',
          'closed.test: port 443 refuses the connection (nothing listens)',
          advice: 'Start the service, or check the port.',
        ),
        _ => step(id, 'ok', '$t: connected to 93.184.215.14:443 in 92 ms'),
      });
    }
    final failed = steps.where((s) => s.status == 'fail').firstOrNull;
    final warned = steps.where((s) => s.status == 'warn').firstOrNull;
    // Worded as the core words it (hoplens_doctor::verdict).
    final reach = 'the internet${t.isEmpty ? '' : ' and $t'}';
    final verdict = failed != null
        ? '${failed.title}: ${failed.summary}. ${failed.advice ?? ''}'.trim()
        : warned != null
        ? 'This device reaches $reach, with warnings: '
              '${warned.title} (${warned.summary}).'
        : 'No problem found: this device reaches $reach.';
    final json = jsonEncode({
      'format': 'hoplens-doctor/1',
      'time': time,
      'host_name': null,
      'os': os,
      'hoplens': appVersion,
      'target': t.isEmpty ? null : t,
      'steps': [
        for (final s in steps)
          {
            'layer': s.layer,
            'status': s.status,
            'summary': s.summary,
            'details': s.details,
            'advice': ?s.advice,
            'elapsed_ms': s.elapsedMs,
          },
      ],
      'facts': {
        'interfaces': [
          {
            'name': 'wlan0',
            'addresses': ['192.168.1.23/24', '2a02:6b8:1:2::23/64'],
          },
        ],
        'vpn': <String>[],
        'gateway': doctorGateway,
        'dns_servers': ['192.168.1.1'],
        'proxy': doctorProxy,
        'public_v4': '203.0.113.7',
        'asn': 'AS21299 KAR-TEL-AS - Kar-Tel LLC',
      },
      'verdict': {
        'layer': failed?.layer ?? warned?.layer,
        'status': failed != null ? 'fail' : (warned != null ? 'warn' : 'ok'),
        'text': verdict,
      },
    });
    yield DoctorEvent(
      report: DoctorReport(
        steps: steps,
        verdictLayer: failed?.layer ?? warned?.layer,
        verdictStatus: failed != null
            ? 'fail'
            : (warned != null ? 'warn' : 'ok'),
        verdictText: verdict,
        interfaces: const ['wlan0 192.168.1.23/24, 2a02:6b8:1:2::/64'],
        vpn: const [],
        gateway: doctorGateway,
        dnsServers: const ['192.168.1.1'],
        publicV4: '203.0.113.7',
        publicV6: '2a02:6b8:1:2::23',
        asn: 'AS21299 KAR-TEL-AS - Kar-Tel LLC',
        clock: '+0.02 s (NTP time.cloudflare.com)',
        proxy: doctorProxy,
        json: json,
      ),
    );
  }

  /// The core's reading of a saved run, in short.
  @override
  DoctorSaved doctorOpen(String json) {
    final Object? j;
    try {
      j = jsonDecode(json);
    } on FormatException catch (e) {
      throw Exception('not JSON (${e.message})');
    }
    if (j is! Map || j['format'] != 'hoplens-doctor/1') {
      throw Exception('not a hoplens doctor report (hoplens-doctor/1)');
    }
    List<String> texts(Object? v) => [
      if (v is List)
        for (final x in v)
          if (x is String) x,
    ];
    final f = j['facts'] is Map ? j['facts'] as Map : const {};
    final v = j['verdict'] is Map ? j['verdict'] as Map : const {};
    return DoctorSaved(
      report: DoctorReport(
        steps: [
          for (final st in (j['steps'] as List? ?? const []).cast<Map>())
            DoctorStep(
              layer: st['layer'] as String,
              title: _doctorLayers
                  .firstWhere(
                    (l) => l.$1 == st['layer'],
                    orElse: () => ('', '${st['layer']}'),
                  )
                  .$2,
              status: st['status'] as String? ?? 'info',
              summary: st['summary'] as String? ?? '',
              details: texts(st['details']),
              advice: st['advice'] as String?,
              elapsedMs: (st['elapsed_ms'] as num?)?.toDouble() ?? 0,
            ),
        ],
        verdictLayer: v['layer'] as String?,
        verdictStatus: v['status'] as String? ?? 'info',
        verdictText: v['text'] as String? ?? '',
        interfaces: [
          for (final i in (f['interfaces'] as List? ?? const []).cast<Map>())
            '${i['name']} ${texts(i['addresses']).join(', ')}',
        ],
        vpn: texts(f['vpn']),
        gateway: f['gateway'] as String?,
        dnsServers: texts(f['dns_servers']),
        publicV4: f['public_v4'] as String?,
        publicV6: f['public_v6'] as String?,
        asn: f['asn'] as String?,
        proxy: texts(f['proxy']),
        json: json,
      ),
      time: j['time'] as String? ?? '',
      hostName: j['host_name'] as String?,
      os: j['os'] as String?,
      target: j['target'] as String?,
    );
  }

  /// The core's comparison, in short: the router and each layer's status.
  @override
  List<DoctorChange> doctorChanges(String baseline, String now) {
    final a = jsonDecode(baseline) as Map<String, Object?>;
    final b = jsonDecode(now) as Map<String, Object?>;
    if (a['format'] != 'hoplens-doctor/1') {
      throw Exception('not a hoplens doctor report (hoplens-doctor/1)');
    }
    final out = <DoctorChange>[];
    final ga = (a['facts'] as Map)['gateway'],
        gb = (b['facts'] as Map)['gateway'];
    if (ga != gb) {
      out.add(DoctorChange(what: 'Gateway', before: '$ga', after: '$gb'));
    }
    Map<String, (String, String)> steps(Map<String, Object?> j) => {
      for (final s in (j['steps'] as List).cast<Map>())
        s['layer'] as String: (s['status'] as String, s['summary'] as String),
    };
    final sa = steps(a), sb = steps(b);
    for (final MapEntry(key: layer, value: (st, sum)) in sb.entries) {
      final was = sa[layer];
      if (was != null && was.$1 != st) {
        final title = _doctorLayers.firstWhere((l) => l.$1 == layer).$2;
        String up(String s) => s == 'warn' || s == 'fail' ? s.toUpperCase() : s;
        out.add(
          DoctorChange(
            what: title,
            before: '${up(was.$1)}: ${was.$2}',
            after: '${up(st)}: $sum',
          ),
        );
      }
    }
    return out;
  }

  /// Every [wakeOnLan] call: MAC, `to` and port, in order.
  final woken = <(String, String?, int)>[];

  /// The wake fails as iOS fails without the multicast entitlement.
  bool wakeFails = false;

  @override
  String normalizeMac(String mac) {
    final t = mac.trim();
    final groups = t.split(RegExp('[:.-]'));
    final hex = RegExp(r'^[0-9a-fA-F]+$');
    final List<String> bytes;
    if (groups.length == 6 &&
        groups.every((g) => g.isNotEmpty && g.length <= 2 && hex.hasMatch(g))) {
      bytes = [for (final g in groups) g.padLeft(2, '0')];
    } else if ((groups.length == 3 || groups.length == 1) &&
        groups.every(
          (g) => g.length == 12 ~/ groups.length && hex.hasMatch(g),
        )) {
      final all = groups.join();
      bytes = [for (var i = 0; i < 12; i += 2) all.substring(i, i + 2)];
    } else {
      throw Exception('"$t" is not a MAC address (like 00:1a:2b:3c:4d:5e)');
    }
    final out = bytes.join(':').toLowerCase();
    if (int.parse(bytes.first, radix: 16).isOdd) {
      throw Exception('$out: a multicast address, not a network adapter\'s');
    }
    return out;
  }

  @override
  Future<WakeResult> wakeOnLan(String mac, {String? to, int port = 9}) async {
    final m = normalizeMac(mac);
    woken.add((m, to, port));
    await Future<void>.delayed(const Duration(milliseconds: 20));
    if (wakeFails) {
      throw Exception(
        'could not send the magic packet: Network is unreachable (os error 101)',
      );
    }
    final t = to?.trim() ?? '';
    return WakeResult(
      mac: m,
      sentTo: t.isEmpty
          ? ['255.255.255.255:$port', '192.168.1.255:$port']
          : ['${t == 'home.example.net' ? '203.0.113.7' : t}:$port'],
    );
  }

  /// Every [tlsCheck] call: target and IP version, in order.
  final tlsChecked = <(String, IpFamily)>[];

  /// What each certificate's CA says, by the fake's DER (the host's
  /// name): ca-revoked.test is revoked, a self-signed one has no CA, the
  /// rest are good by OCSP.
  @override
  Future<TlsRevocation> tlsRevocation(List<Uint8List> chain) async {
    await Future<void>.delayed(const Duration(milliseconds: 80));
    final name = chain.isEmpty ? '' : utf8.decode(chain.first);
    if (name == 'OpenWrt' || name.isEmpty) {
      const why = 'a self-signed certificate: no CA to ask';
      return const TlsRevocation(
        status: 'unavailable',
        signed: false,
        reason: why,
        tried: [],
        summary: 'not known: $why',
      );
    }
    final revoked = name == 'ca-revoked.test';
    return TlsRevocation(
      source: revoked ? 'crl' : 'ocsp',
      url: revoked ? 'http://r11.c.lencr.org/42.crl' : 'http://r11.o.lencr.org',
      status: revoked ? 'revoked' : 'good',
      revoked: revoked ? 1797465600 : null,
      thisUpdate: 1797465600,
      nextUpdate: 1798070400,
      signed: true,
      tried: revoked ? const ['OCSP: the certificate names no responder'] : [],
      summary: revoked
          ? 'revoked on 2026-12-17, says its CA\'s revocation list (CRL)'
          : 'not revoked, says its CA\'s OCSP responder (as of 2026-12-17)',
    );
  }

  /// The SCTs, checked: example.com's two embedded ones from two
  /// operators; scts.test's and one more in the handshake; none for a
  /// self-signed certificate; ct-bad.test's one with a forged signature.
  @override
  Future<TlsTransparency> tlsTransparency(
    String target,
    List<Uint8List> chain, {
    IpFamily family = IpFamily.auto,
  }) async {
    await Future<void>.delayed(const Duration(milliseconds: 40));
    final name = chain.isEmpty ? '' : utf8.decode(chain.first);
    TlsSctCheck sct(
      String log,
      String operator, {
      String source = 'certificate',
      String status = 'valid',
    }) => TlsSctCheck(
      logId: base64.encode(utf8.encode(log.padRight(32)).sublist(0, 32)),
      log: log,
      logOperator: operator,
      logState: 'usable',
      logged: 1797465600,
      source: source,
      status: status,
    );
    final scts = switch (name) {
      'OpenWrt' || '' => <TlsSctCheck>[],
      'ct-bad.test' => [sct('Google Argon2026h2', 'Google', status: 'invalid')],
      _ => [
        sct('Google Argon2026h2', 'Google'),
        sct("Let's Encrypt Oak2026h2", "Let's Encrypt"),
        if (name == 'scts.test')
          sct('Cloudflare Nimbus2026', 'Cloudflare', source: 'handshake'),
      ],
    };
    final valid = scts.where((s) => s.status == 'valid').length;
    final summary = switch (scts.length) {
      0 => 'no SCTs: browsers that require Certificate Transparency refuse it',
      _ when valid == scts.length =>
        '${scts.length} SCTs from ${scts.length} operators, signatures check '
            '— enough for Chrome',
      final n =>
        '$n SCT, 1 with a signature that does not check — below Chrome\'s '
            'policy (2 valid from 2 operators needed)',
    };
    return TlsTransparency(
      scts: scts,
      handshakeSeen: !name.startsWith('192.168.'),
      requiredScts: 2,
      policyMet: valid >= 2,
      summary: summary,
      listTime: '2026-12-22T13:45:26Z',
    );
  }

  /// Every [tlsAccepts] call's target, in order.
  final tlsAsked = <String>[];

  /// The versions and suites of example.com: TLS 1.2 and 1.3, strong
  /// suites; the router's: TLS 1.0 to 1.2, 3DES among them.
  @override
  Future<TlsAccepts> tlsAccepts(
    String target, {
    IpFamily family = IpFamily.auto,
  }) async {
    tlsAsked.add(target);
    await Future<void>.delayed(const Duration(milliseconds: 60));
    final host = target
        .replaceFirst(RegExp(r'^[a-z0-9]+://'), '')
        .split(RegExp('[:/]'))[0];
    if (host == 'closed.test') {
      throw Exception(
        'closed.test refused the connection on port 443: nothing listens there',
      );
    }
    TlsSuite suite(String name, String code, [String? note]) => TlsSuite(
      name: name,
      code: code,
      strength: switch (note) {
        null => 'strong',
        'CBC' => 'legacy',
        final n when n.contains('forward secrecy') => 'no_forward_secrecy',
        _ => 'weak',
      },
      note: note,
    );
    TlsVersionAnswer version(
      String name,
      List<TlsSuite> suites, {
      bool? serverOrder,
      String? note,
    }) => TlsVersionAnswer(
      name: name,
      id: name == 'SSL 3.0' ? 'ssl3' : name.toLowerCase().replaceAll(' ', ''),
      accepted: suites.isNotEmpty,
      outdated: name == 'SSL 3.0' || name == 'TLS 1.0' || name == 'TLS 1.1',
      suites: suites,
      serverOrder: serverOrder,
      note: note,
    );
    if (host == '192.168.1.1') {
      final old = [
        suite('TLS_ECDHE_RSA_WITH_AES_128_CBC_SHA', '0xc013', 'CBC'),
        suite(
          'TLS_RSA_WITH_AES_128_CBC_SHA',
          '0x002f',
          'RSA key exchange: no forward secrecy',
        ),
        suite('TLS_RSA_WITH_3DES_EDE_CBC_SHA', '0x000a', '3DES, 64-bit blocks'),
      ];
      return TlsAccepts(
        host: host,
        sni: host,
        address: host,
        port: 443,
        versions: [
          version('TLS 1.3', [], note: 'refused: protocol_version'),
          version('TLS 1.2', [
            suite('TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256', '0xc02f'),
            ...old,
          ], serverOrder: true),
          version('TLS 1.1', old, serverOrder: true),
          version('TLS 1.0', old, serverOrder: true),
          version('SSL 3.0', [], note: 'closed'),
        ],
        groups: const [],
        groupsNote: 'TLS 1.3 is not accepted',
        groupsSummary: 'TLS 1.3 is not accepted',
        hellos: 24,
        grade: 'weak',
        summary:
            'accepts TLS 1.0, TLS 1.1 and TLS 1.2; TLS 1.0 and TLS 1.1 are '
            'deprecated (RFC 8996); weak ciphers: 3DES; 1 cipher suite '
            'without forward secrecy; no TLS 1.3',
      );
    }
    return TlsAccepts(
      host: host,
      sni: host,
      address: exampleV4,
      port: 443,
      versions: [
        version('TLS 1.3', [
          suite('TLS13_AES_256_GCM_SHA384', '0x1302'),
          suite('TLS13_CHACHA20_POLY1305_SHA256', '0x1303'),
          suite('TLS13_AES_128_GCM_SHA256', '0x1301'),
        ], serverOrder: true),
        version('TLS 1.2', [
          suite('TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384', '0xc02c'),
          suite('TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256', '0xcca9'),
          suite('TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256', '0xc02b'),
        ], serverOrder: true),
        version('TLS 1.1', [], note: 'refused: protocol_version'),
        version('TLS 1.0', [], note: 'refused: protocol_version'),
        version('SSL 3.0', [], note: 'closed'),
      ],
      groups: const [
        TlsGroup(name: 'X25519MLKEM768', code: '0x11ec', postQuantum: true),
        TlsGroup(name: 'x25519', code: '0x001d', postQuantum: false),
        TlsGroup(name: 'secp256r1', code: '0x0017', postQuantum: false),
      ],
      preferredGroup: 'X25519MLKEM768',
      groupsSummary:
          'X25519MLKEM768 (post-quantum, preferred), x25519 and secp256r1',
      hellos: 36,
      grade: 'ok',
      summary:
          'accepts TLS 1.2 and TLS 1.3, with 6 cipher suites, all with '
          'forward secrecy',
    );
  }

  /// 2026-12-18, the fake world's today, as Unix seconds.
  static const tlsNow = 1797552000;

  @override
  Future<TlsReport> tlsCheck(
    String target, {
    IpFamily family = IpFamily.auto,
  }) async {
    tlsChecked.add((target, family));
    await Future<void>.delayed(const Duration(milliseconds: 60));
    var t = target.trim();
    if (t.isEmpty) throw Exception('Enter a host name or an address');
    if (t.startsWith('http://')) {
      throw Exception('$t: plain HTTP has no TLS; use https:// or a host name');
    }
    t = t.replaceFirst(RegExp(r'^[a-z0-9]+://'), '').split('/').first;
    var host = t;
    var port = 443;
    final colon = t.lastIndexOf(':');
    if (colon > 0 && !t.substring(0, colon).contains(':')) {
      host = t.substring(0, colon);
      port = int.tryParse(t.substring(colon + 1)) ?? 0;
      if (port < 1 || port > 65535) {
        throw Exception('"${t.substring(colon + 1)}" is not a port');
      }
    }
    if (host == 'closed.test') {
      throw Exception(
        'closed.test refused the connection on port $port: nothing listens there',
      );
    }
    final ip = host == '192.168.1.1' ? host : exampleV4;
    if (host == '192.168.1.1') return _routerTls(ip);
    if (port == 587 || port == 25) return _mailTls(host, ip, port);
    return switch (host) {
      'expiring.test' => _exampleTls(
        host,
        ip,
        port: port,
        notAfter: 1798416000,
        verdict: 'expires_soon',
        summary: 'valid, but it expires in 10 days (2026-12-28)',
      ),
      'expired.test' => _exampleTls(
        host,
        ip,
        port: port,
        notBefore: 1789430400,
        notAfter: 1796860800,
        verdict: 'expired',
        trusted: false,
        problem: 'expired',
        summary: "the certificate expired on 2026-12-10 (or this device's clock is wrong)",
      ),
      'intercepted.test' => _interceptedTls(host, ip, port),
      // A company CA: installed on this phone, not public.
      'intranet.corp.test' => _exampleTls(
        host,
        ip,
        port: port,
        verdict: 'system_only',
        trusted: false,
        problem: 'unknown issuer',
        device: true,
        summary:
            'certificate from Example Corp Root CA, a CA this system trusts '
            'and the public web does not (a company CA, or interception)',
      ),
      'revoked.test' => _exampleTls(
        host,
        ip,
        port: port,
        verdict: 'revoked',
        summary:
            'revoked: the OCSP answer the server staples says its '
            'certificate was revoked on 2026-12-01',
      ),
      _ => _exampleTls(host, ip, port: port),
    };
  }

  static int _daysLeft(int notAfter) => ((notAfter - tlsNow) / 86400).floor();

  /// A Let's Encrypt certificate, publicly trusted unless told otherwise.
  static TlsReport _exampleTls(
    String host,
    String ip, {
    required int port,
    int notBefore = 1792454400,
    int notAfter = 1800230400,
    String verdict = 'ok',
    bool trusted = true,
    String? problem,
    String? summary,
    bool? device,
  }) => TlsReport(
    host: host,
    sni: host,
    address: ip,
    port: port,
    dnsMs: 14.2,
    tcpMs: 21.6,
    tlsMs: 44.9,
    firstByteMs: port == 443 ? 68.3 : null,
    version: 'TLS 1.3',
    cipher: 'TLS13_AES_128_GCM_SHA256',
    keyExchange: 'X25519',
    alpn: port == 443 ? 'http/1.1' : null,
    chain: [
      TlsCert(
        subject: host,
        issuer: 'R11',
        names: [host, if (!host.startsWith('www.')) 'www.$host'],
        notBefore: notBefore,
        notAfter: notAfter,
        key: 'EC 256-bit',
        selfSigned: false,
        sha256:
            '6f1c0e3b9a4d27e58c13f0a2b7d9e4c6a1f3b5d7e9c2a4f6b8d0e2c4a6f8b1d3',
        // The fake's DER: the host's name, for [tlsRevocation].
        der: Uint8List.fromList(utf8.encode(host)),
        scts: [
          TlsSct(
            logId: 'DleUvPOuqT4zGyyZB7P3kN+bwj1xMiXdIaklrGHFTiE=',
            logged: notBefore,
          ),
          TlsSct(
            logId: 'GZgQcQnw1lIuMIDSnj9ku4NuKMz5D1KO7t/OSj8WtMo=',
            logged: notBefore,
          ),
        ],
      ),
      TlsCert(
        subject: 'R11',
        issuer: 'ISRG Root X1',
        names: const [],
        notBefore: 1710201600,
        notAfter: 1805500800,
        key: 'RSA 2048-bit',
        selfSigned: false,
        sha256:
            '591e9ce6c863d3a079e9fabe1478c7339a26b21269dde795211361024ae31a44',
        der: Uint8List.fromList(utf8.encode('R11')),
        scts: const [],
      ),
    ],
    publicTrusted: trusted,
    deviceTrusted: device ?? trusted,
    deviceProblem: (device ?? trusted) ? null : problem,
    ocsp: TlsOcsp(
      status: verdict == 'revoked' ? 'revoked' : 'good',
      revoked: verdict == 'revoked' ? 1796083200 : null,
      thisUpdate: 1797292800,
      nextUpdate: 1797897600,
      signed: host != 'forged-ocsp.test',
    ),
    publicTrust: trusted
        ? 'yes'
        : (problem ?? 'unknown issuer').replaceAll(' ', '_'),
    publicProblem: problem,
    http: port == 443
        ? const TlsHttp(status: 200, server: 'nginx/1.26.2')
        : null,
    verdict: verdict,
    summary:
        summary ??
        'a valid certificate for $host, from ISRG Root X1 (publicly trusted)',
    daysLeft: _daysLeft(notAfter),
    rootIssuer: 'ISRG Root X1',
  );

  /// A home router's self-signed certificate.
  static TlsReport _routerTls(String ip) => TlsReport(
    host: ip,
    sni: ip,
    address: ip,
    port: 443,
    tcpMs: 2.1,
    tlsMs: 31.8,
    firstByteMs: 12.4,
    version: 'TLS 1.2',
    cipher: 'TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256',
    keyExchange: 'secp256r1',
    alpn: 'http/1.1',
    chain: [
      TlsCert(
        subject: 'OpenWrt',
        issuer: 'OpenWrt',
        names: ['OpenWrt'],
        notBefore: 1710201600,
        notAfter: 2088720000,
        key: 'EC 256-bit',
        selfSigned: true,
        sha256:
            'b4a2c9d1e7f3a5c8b0d2e4f6a8c1e3b5d7f9a2c4e6b8d0f1a3c5e7b9d2f4a6c8',
        der: Uint8List.fromList(utf8.encode('OpenWrt')),
        scts: const [],
      ),
    ],
    publicTrusted: false,
    publicTrust: 'unknown_issuer',
    publicProblem: 'unknown issuer',
    deviceTrusted: false,
    deviceProblem: 'unknown issuer',
    http: const TlsHttp(status: 403, server: 'lighttpd/1.4.76'),
    verdict: 'untrusted',
    summary:
        'not trusted: issued by OpenWrt, which the public web does not trust '
        '(self-signed, a private CA or a captive portal)',
    daysLeft: _daysLeft(2088720000),
    rootIssuer: 'OpenWrt',
  );

  static TlsReport _interceptedTls(
    String host,
    String ip,
    int port,
  ) => TlsReport(
    host: host,
    sni: host,
    address: ip,
    port: port,
    dnsMs: 12.0,
    tcpMs: 19.7,
    tlsMs: 57.3,
    firstByteMs: 90.1,
    version: 'TLS 1.3',
    cipher: 'TLS13_AES_256_GCM_SHA384',
    keyExchange: 'X25519',
    alpn: 'http/1.1',
    chain: [
      TlsCert(
        subject: host,
        issuer: 'Kaspersky Anti-Virus Personal Root Certificate',
        names: [host],
        notBefore: 1792454400,
        notAfter: 1820966400,
        key: 'RSA 2048-bit',
        selfSigned: false,
        sha256:
            'c3d5e7f9a1b3c5d7e9f1a3b5c7d9e1f3a5b7c9d1e3f5a7b9c1d3e5f7a9b1c3d5',
        der: Uint8List.fromList(utf8.encode(host)),
        scts: const [],
      ),
    ],
    publicTrusted: false,
    publicProblem: 'unknown issuer',
    deviceTrusted: true,
    http: const TlsHttp(status: 200, server: 'nginx'),
    verdict: 'intercepted',
    summary:
        'intercepted: the certificate comes from Kaspersky (Kaspersky '
        'Anti-Virus Personal Root Certificate), not from the site: HTTPS '
        'scanning by an antivirus or a TLS-inspecting proxy',
    interceptor: 'Kaspersky',
    daysLeft: _daysLeft(1820966400),
    rootIssuer: 'Kaspersky Anti-Virus Personal Root Certificate',
  );

  static TlsReport _mailTls(String host, String ip, int port) {
    final r = _exampleTls(host, ip, port: port);
    return TlsReport(
      host: r.host,
      sni: r.sni,
      address: r.address,
      port: port,
      dnsMs: r.dnsMs,
      tcpMs: r.tcpMs,
      starttlsMs: 38.5,
      tlsMs: r.tlsMs,
      version: r.version,
      cipher: 'TLS13_AES_256_GCM_SHA384',
      keyExchange: r.keyExchange,
      chain: r.chain,
      publicTrusted: true,
      publicTrust: 'yes',
      deviceTrusted: true,
      starttls: 'SMTP',
      starttlsId: 'smtp',
      starttlsBanner: 'mx.example.com ESMTP Postfix (Debian/GNU)',
      verdict: 'ok',
      summary: r.summary,
      daysLeft: r.daysLeft,
      rootIssuer: r.rootIssuer,
    );
  }

  @override
  String get appVersion => '0.64.0';

  @override
  List<String> get dnsRecordTypes => const [
    'A',
    'AAAA',
    'CNAME',
    'MX',
    'NS',
    'TXT',
    'PTR',
    'SOA',
    'CAA',
    'SRV',
  ];

  static const _zone = <String, List<String>>{
    'A': ['104.16.132.229', '104.16.133.229'],
    'AAAA': ['2606:4700::6810:84e5', '2606:4700::6810:85e5'],
    'NS': ['ns3.cloudflare.com', 'ns4.cloudflare.com', 'ns5.cloudflare.com'],
    'MX': ['10 mx1.example.net', '20 mx2.example.net'],
    'TXT': ['v=spf1 include:_spf.example.net ~all'],
  };

  /// What [systemDnsServers] reports (a home router by default).
  List<String> systemDns = const ['192.168.1.1'];

  /// Public resolvers time out, as on networks that block them.
  bool publicDnsBlocked = false;

  /// The `server` argument of the last DNS query.
  String? lastDnsServer;

  @override
  Future<List<String>> systemDnsServers() async => systemDns;

  @override
  Future<DnsResult> dnsQuery(String name, String type, {String? server}) async {
    lastDnsServer = server;
    if (publicDnsBlocked && server == null) {
      throw Exception('8.8.8.8:53: no answer (timeout)');
    }
    final data = name == 'missing.test' ? const <String>[] : _zone[type] ?? [];
    return DnsResult(
      queryName: name,
      server: server == null ? '1.1.1.1:53' : '${server.split(',').first}:53',
      rcode: name == 'missing.test' ? 'Non-Existent Domain' : 'No Error',
      records: [
        for (final d in data)
          DnsRecord(name: name, rtype: type, ttl: 300, data: d),
      ],
      elapsedMs: 18.4,
      viaTcp: false,
    );
  }

  static AsnResult? asnFor(String ip) {
    if (ip == '1.1.1.1') {
      return AsnResult(
        asn: 13335,
        origins: Uint32List.fromList([13335]),
        prefix: '1.1.1.0/24',
        country: 'AU',
        registry: 'apnic',
        asName: 'CLOUDFLARENET, US',
      );
    }
    // Documentation ranges get documentation ASNs (RFC 5398).
    final transit = ip.startsWith('198.51.100.');
    if (transit || ip.startsWith('203.0.113.')) {
      final asn = transit ? 64500 : 64511;
      return AsnResult(
        asn: asn,
        origins: Uint32List.fromList([asn]),
        prefix: transit ? '198.51.100.0/24' : '203.0.113.0/24',
        country: 'KZ',
        registry: 'ripencc',
        asName: transit ? 'EXAMPLE-TRANSIT' : 'EXAMPLE-IX',
      );
    }
    return null;
  }

  @override
  Future<AsnResult?> asn(String ip) async => asnFor(ip);

  @override
  Future<List<WhoisPart>> whois(String query) async => [
    WhoisPart(
      server: 'whois.iana.org',
      text: '% IANA WHOIS server\n\ndomain:       COM\nwhois:        whois.verisign-grs.com\n',
    ),
    WhoisPart(
      server: 'whois.verisign-grs.com',
      text:
          '   Domain Name: ${query.toUpperCase()}\n'
          '   Registrar: Example Registrar, Inc.\n'
          '   Creation Date: 1995-08-14T04:00:00Z\n'
          '   Name Server: A.IANA-SERVERS.NET\n'
          '   Name Server: B.IANA-SERVERS.NET\n',
    ),
  ];

  static const _hostnames = {
    '1.1.1.1': 'one.one.one.one',
    '198.51.100.17': 'ae1.core1.ala.example.net',
    '198.51.100.21': 'ae2.core1.ala.example.net',
    '203.0.113.9': 'xe-0-1.edge2.fra.example.net',
    '203.0.113.130': 'cloudflare.peer.example-ix.net',
  };

  static HopInfo infoFor(String ip) =>
      HopInfo(hostname: _hostnames[ip], asn: asnFor(ip));

  @override
  Future<HopInfo> hopInfo(String ip) async => infoFor(ip);

  /// Phone on Wi-Fi with a carrier-NAT mobile link also up.
  @override
  Future<List<NetInterface>> interfaces() async => [
    NetInterface(
      name: 'wlan0',
      up: true,
      loopback: false,
      addresses: [
        IfAddress(
          ip: '192.168.1.23',
          prefixLen: 24,
          scope: 'private',
          isIpv6: false,
        ),
        IfAddress(
          ip: '2001:db8:4a:1::23',
          prefixLen: 64,
          scope: 'global',
          isIpv6: true,
        ),
        IfAddress(
          ip: 'fe80::1c2b:3cff:fe4d:5e6f',
          prefixLen: 64,
          scope: 'link-local',
          isIpv6: true,
        ),
      ],
    ),
    NetInterface(
      name: 'rmnet_data0',
      up: true,
      loopback: false,
      addresses: [
        IfAddress(
          ip: '100.72.14.9',
          prefixLen: 30,
          scope: 'carrier NAT',
          isIpv6: false,
        ),
      ],
    ),
    NetInterface(
      name: 'lo',
      up: true,
      loopback: true,
      addresses: [
        IfAddress(
          ip: '127.0.0.1',
          prefixLen: 8,
          scope: 'loopback',
          isIpv6: false,
        ),
      ],
    ),
  ];

  /// Set to simulate a network without IPv6.
  bool noIpv6 = false;

  /// How often the public address was asked for (both versions count).
  int publicIpCalls = 0;

  @override
  Future<PublicIp> publicIp({required bool ipv6}) async {
    publicIpCalls++;
    if (ipv6 && noIpv6) throw Exception('no IPv6 connectivity');
    if (!ipv6 && noIpv4) throw Exception('no IPv4 connectivity');
    return ipv6
        ? PublicIp(
            ip: '2001:db8:4a:1::23',
            asn: AsnResult(
              asn: 64511,
              origins: Uint32List.fromList([64511]),
              prefix: '2001:db8:4a::/48',
              country: 'KZ',
              registry: 'ripencc',
              asName: 'EXAMPLE-IX',
            ),
          )
        : PublicIp(ip: '203.0.113.77', asn: asnFor('203.0.113.77'));
  }

  @override
  MonitorSession openMonitor(
    String ip, {
    int maxHops = 30,
    Duration timeout = const Duration(seconds: 1),
  }) => FakeMonitorSession(ip);

  /// State of a fake monitor after [rounds] rounds (for screenshots).
  static MonitorSnapshot monitorSnapshot(String ip, int rounds) {
    final s = FakeMonitorSession(ip);
    for (var r = 0; r < rounds; r++) {
      s.step();
    }
    return s.snapshot();
  }

  /// Throughput curve used by the fake run and screenshots (Mbit/s).
  static List<BwProgress> bandwidthSamples(int seconds, {int start = 0}) => [
    for (var i = start; i < seconds; i++)
      BwProgress(
        elapsedMs: (i + 1) * 1000,
        mbps: 870 + 60 * math.sin(i / 1.7) - (i == 0 ? 420 : 0),
        totalBytes: BigInt.from((i + 1) * 110000000),
        rttMs: 3.2 + 0.4 * math.sin(i.toDouble()),
        retransmits: BigInt.from(i * 3),
      ),
  ];

  static BwSummary bandwidthSummary(int seconds) => BwSummary(
    durationMs: seconds * 1000,
    bytes: BigInt.from(seconds * 107000000),
    mbps: 856.4,
    rttMs: 3.4,
    retransmits: BigInt.from(seconds * 3),
  );

  /// Address that makes the fake test fail like a closed port.
  static const deadServer = '192.0.2.99';

  /// The last test started, for assertions.
  ({BwServer kind, String server, List<int> extraPorts, BwProtocol protocol})?
  lastBandwidth;

  @override
  BandwidthRun startBandwidth({
    BwServer kind = BwServer.xfr,
    required String server,
    List<int> extraPorts = const [],
    required BwProtocol protocol,
    required BwDirection direction,
    int streams = 1,
    Duration duration = const Duration(seconds: 10),
    int? bitrateMbps,
    String? psk,
  }) {
    if (server.trim().isEmpty) {
      throw Exception('enter the server address');
    }
    lastBandwidth = (
      kind: kind,
      server: server,
      extraPorts: extraPorts,
      protocol: protocol,
    );
    return FakeBandwidthRun(
      seconds: duration.inSeconds,
      fail: server.startsWith(deadServer),
    );
  }
}

/// Simulated monitor over FakeNetEngine's path: hop 3 silent, hop 4
/// load-balanced, hop 5 drops every third probe, a congestion bump every
/// 17 rounds from hop 5 on.
class FakeMonitorSession implements MonitorSession {
  FakeMonitorSession(this.ip);

  final String ip;
  int _rounds = 0;
  final List<List<double?>> _history = List.generate(7, (_) => []);
  final List<Set<String>> _seen = List.generate(7, (_) => {});
  final List<String?> _last = List.filled(7, null);

  static const _addr = <List<String>>[
    ['192.168.1.1'],
    ['10.20.0.1'],
    [],
    ['198.51.100.17', '198.51.100.21'],
    ['203.0.113.9'],
    ['203.0.113.130'],
  ];
  static const _base = [1.2, 4.7, 0.0, 11.9, 19.6, 24.0, 24.6];

  void step() {
    _rounds++;
    final r = _rounds;
    for (var i = 0; i < 7; i++) {
      final addrs = i < 6 ? _addr[i] : [ip];
      final lost = addrs.isEmpty || (i == 4 && r % 3 == 0);
      if (lost) {
        _history[i].add(null);
        continue;
      }
      final bump = i >= 4 && r % 17 < 2 ? 18.0 : 0.0;
      _history[i].add(_base[i] + 0.8 * math.sin(r / 2.3 + i) + bump);
      final a = addrs[r % addrs.length];
      _seen[i].add(a);
      _last[i] = a;
    }
  }

  MonitorSnapshot snapshot() {
    MonitorHop hop(int i) {
      final h = _history[i];
      final ok = h.whereType<double>().toList()..sort();
      final avg = ok.isEmpty ? null : ok.reduce((a, b) => a + b) / ok.length;
      return MonitorHop(
        ttl: i + 1,
        address: _last[i],
        addressCount: _seen[i].length,
        sent: h.length,
        received: ok.length,
        lossPct: h.isEmpty ? 0 : (h.length - ok.length) * 100 / h.length,
        lastMs: h.isEmpty ? null : h.last,
        avgMs: avg,
        minMs: ok.firstOrNull,
        maxMs: ok.lastOrNull,
        jitterMs: ok.isEmpty ? null : 0.6,
        p95Ms: ok.isEmpty ? null : ok[((ok.length * 0.95).ceil() - 1)],
        historyMs: h.length > 60 ? h.sublist(h.length - 60) : List.of(h),
      );
    }

    return MonitorSnapshot(
      rounds: _rounds,
      flow: 41231,
      targetTtl: _rounds == 0 ? null : 7,
      hops: [for (var i = 0; i < (_rounds == 0 ? 0 : 7); i++) hop(i)],
      events: const [],
    );
  }

  @override
  Future<MonitorSnapshot> round() async {
    step();
    return snapshot();
  }

  @override
  String exportJson() => '{"format":"hoplens-monitor/1","rounds":$_rounds}';

  @override
  void dispose() {}
}

/// Emits one progress event per second, then the summary.
class FakeBandwidthRun implements BandwidthRun {
  FakeBandwidthRun({required this.seconds, this.fail = false}) {
    if (fail) {
      Timer(const Duration(seconds: 1), () {
        _c.addError(Exception('connection refused'));
        _c.close();
      });
      return;
    }
    _timer = Timer.periodic(const Duration(seconds: 1), (t) {
      if (_sent < seconds) {
        _c.add(
          BwEvent(
            progress: FakeNetEngine.bandwidthSamples(
              _sent + 1,
              start: _sent,
            ).first,
          ),
        );
        _sent++;
      }
      if (_sent >= seconds) _finish();
    });
  }

  final int seconds;
  final bool fail;
  final _c = StreamController<BwEvent>();
  Timer? _timer;
  int _sent = 0;

  void _finish() {
    _timer?.cancel();
    if (_c.isClosed) return;
    _c.add(BwEvent(result: FakeNetEngine.bandwidthSummary(_sent)));
    _c.close();
  }

  @override
  Stream<BwEvent> get events => _c.stream;

  @override
  void cancel() => _finish();

  @override
  void dispose() => _timer?.cancel();
}
