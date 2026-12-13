import '../net/net_engine.dart';

/// "192.168.1.1 router.lan": the address and its reverse name, once known.
String hostCell(String? ip, HopInfo? info) {
  if (ip == null) return '*';
  final name = info?.hostname;
  return name == null || name == ip ? ip : '$ip $name';
}

/// "AS13335 CLOUDFLARENET", or "" before the lookup answers.
String asCell(HopInfo? info) {
  final asn = info?.asn;
  if (asn == null) return '';
  return asn.asName == null ? 'AS${asn.asn}' : 'AS${asn.asn} ${asn.asName}';
}

/// The address, its name and its AS on separate lines (image cells).
String hostLines(String? ip, HopInfo? info) {
  if (ip == null) return '*';
  final name = info?.hostname;
  return [
    ip,
    if (name != null && name != ip) name,
    if (asCell(info).isNotEmpty) asCell(info),
  ].join('\n');
}

/// The lookups for JSON: name and AS, when known.
Map<String, Object?> hopInfoJson(HopInfo? info) => {
  if (info?.hostname != null) 'name': info!.hostname,
  if (info?.asn != null) 'asn': info!.asn!.asn,
  if (info?.asn?.asName != null) 'as_name': info!.asn!.asName,
};
