import 'dart:async';

import 'package:clock/clock.dart';
import 'package:flutter/widgets.dart';

import 'net_engine.dart';
import 'network_verdict.dart';

/// The network a run was on, in its report and History entry: what the phone
/// was connected through and whose network that was (the AS of the public
/// address). No SSID — reading it needs location permission.
class RunNetwork {
  const RunNetwork({
    required this.kind,
    this.vpn = false,
    this.asn,
    this.asName,
  });

  /// "Wi-Fi", "Mobile data", "Ethernet"… (`InterfaceKind.label`).
  final String kind;

  /// A VPN or tunnel had an address too: traffic probably went through it.
  final bool vpn;
  final int? asn;

  /// As the registry names it: "KAZTELECOM-AS, KZ".
  final String? asName;

  /// "KAZTELECOM-AS" — the registry name up to its country, else "AS9198".
  String? get provider {
    final name = asName?.split(',').first.trim();
    if (name != null && name.isNotEmpty) return name;
    return asn == null ? null : 'AS$asn';
  }

  /// "Wi-Fi · KAZTELECOM-AS", "Mobile data via VPN".
  String get short => [vpn ? '$kind via VPN' : kind, ?provider].join(' · ');

  /// "Wi-Fi · AS9198 KAZTELECOM-AS, KZ".
  String get long => [
    vpn ? '$kind via VPN' : kind,
    if (asn != null) ['AS$asn', ?asName].join(' '),
  ].join(' · ');

  Map<String, Object?> toJson() => {
    'kind': kind,
    if (vpn) 'vpn': true,
    'asn': ?asn,
    'as_name': ?asName,
  };

  static RunNetwork? fromJson(Object? m) {
    if (m is! Map || m['kind'] is! String) return null;
    return RunNetwork(
      kind: m['kind'] as String,
      vpn: m['vpn'] == true,
      asn: (m['asn'] as num?)?.toInt(),
      asName: m['as_name'] as String?,
    );
  }
}

/// Finds [RunNetwork] for a run that just ended. The interfaces are read
/// on the phone; the provider comes from the public address lookup that
/// Overview also makes, done at most every [cacheFor] per local address.
class RunNetworkProbe {
  RunNetworkProbe._();

  static final instance = RunNetworkProbe._();

  static const cacheFor = Duration(minutes: 10);
  static const _timeout = Duration(seconds: 6);

  String? _key;
  DateTime? _at;
  RunNetwork? _last;

  /// Forget the cached lookup (tests).
  void reset() {
    _key = null;
    _at = null;
    _last = null;
  }

  Future<RunNetwork?> current(NetEngine engine) async {
    final List<NetInterface> ifaces;
    try {
      ifaces = await engine.interfaces().timeout(_timeout);
    } on Object {
      return null;
    }
    final active = activeIpv4(ifaces);
    final vpn = ifaces.any(
      (i) =>
          i.up &&
          interfaceKind(i.name) == InterfaceKind.vpn &&
          i.addresses.any((a) => !a.isIpv6 || a.scope == 'global'),
    );
    final InterfaceKind kind;
    final String key;
    if (active != null) {
      kind = interfaceKind(active.iface.name);
      key = '${active.iface.name}/${active.address.ip}/$vpn';
    } else {
      // IPv6-only: the interface with a global IPv6 address.
      final v6 = ifaces
          .where(
            (i) =>
                i.up &&
                !i.loopback &&
                i.addresses.any((a) => a.isIpv6 && a.scope == 'global'),
          )
          .firstOrNull;
      if (v6 == null) return null;
      kind = interfaceKind(v6.name);
      key = '${v6.name}/v6/$vpn';
    }
    final label = kind == InterfaceKind.vpn || kind == InterfaceKind.other
        ? 'Other'
        : kind.label;

    final now = clock.now();
    if (_key == key && _at != null && now.difference(_at!) < cacheFor) {
      return _last;
    }
    AsnResult? asn;
    for (final v6 in [false, true]) {
      try {
        asn = (await engine.publicIp(ipv6: v6).timeout(_timeout)).asn;
      } on Object {
        asn = null;
      }
      if (asn != null) break;
    }
    final found = RunNetwork(
      kind: label,
      vpn: vpn && kind != InterfaceKind.vpn,
      asn: asn?.asn,
      asName: asn?.asName,
    );
    // Only a complete answer is kept: offline now, maybe not in a minute.
    if (asn != null) {
      _key = key;
      _at = now;
      _last = found;
    }
    return found;
  }
}

/// Notes the network when a run starts, for its report and History entry:
/// call [noteNetwork] in the start method, pass [runNetwork] to the report.
mixin RecordsNetwork<T extends StatefulWidget> on State<T> {
  /// The network of the current run, once known.
  RunNetwork? runNetwork;
  int _netRun = 0;

  void noteNetwork(NetEngine engine) {
    final run = ++_netRun;
    runNetwork = null;
    RunNetworkProbe.instance.current(engine).then((n) {
      if (mounted && run == _netRun) runNetwork = n;
    }, onError: (Object _) {});
  }
}
