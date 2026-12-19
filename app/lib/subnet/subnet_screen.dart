import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoIcons;
import 'package:material_ui/material_ui.dart';

import '../net/local_network.dart';
import '../net/net_engine.dart';
import '../share/report.dart';
import '../share/share_report.dart';
import '../ui/adaptive.dart';
import 'subnet.dart';

/// IPv4 and IPv6 subnets: the network, mask, broadcast and host range of
/// an address with its prefix, what kind of address it is, its reverse-DNS
/// zone and the smaller networks it splits into. Starts with this phone's
/// own network. Calculated on the phone, nothing is sent.
class SubnetScreen extends StatefulWidget {
  const SubnetScreen({super.key, required this.engine, this.initial});

  final NetEngine engine;

  /// `192.168.1.10/24`; this phone's network when null.
  final String? initial;

  @override
  State<SubnetScreen> createState() => _SubnetScreenState();
}

class _SubnetScreenState extends State<SubnetScreen> {
  late final TextEditingController _text = TextEditingController(
    text: widget.initial ?? '',
  );

  /// The prefix to split into, chosen by the user; reset with the subnet.
  int? _split;
  String _splitOf = '';
  bool _typed = false;

  @override
  void initState() {
    super.initState();
    _text.addListener(_changed);
    if (widget.initial == null) _ownNetwork();
  }

  Future<void> _ownNetwork() async {
    var own = '192.168.1.10/24';
    try {
      final nets = await widget.engine.lanNetworks();
      if (nets.isNotEmpty) own = '${nets.first.address}/${nets.first.prefix}';
    } catch (_) {
      // No network: the example stays.
    }
    if (mounted && !_typed) _text.text = own;
  }

  void _changed() {
    _typed = true;
    setState(() {});
  }

  @override
  void dispose() {
    _text.removeListener(_changed);
    _text.dispose();
    super.dispose();
  }

  (Subnet?, String?) _parse() {
    if (_text.text.trim().isEmpty) return (null, null);
    try {
      return (Subnet.parse(_text.text), null);
    } on FormatException catch (e) {
      return (null, e.message);
    }
  }

  /// Every label and value shown, for the shared report.
  List<(String, String)> _facts(Subnet s) {
    final (first, last, count) = s.hosts;
    return [
      ('Network', s.cidr),
      if (!s.v6) ...[
        ('Netmask', s.format(s.mask)),
        ('Wildcard', s.format(s.mask ^ ((BigInt.one << 32) - BigInt.one))),
        if (s.prefix <= 30) ('Broadcast', s.format(s.last)),
      ],
      (
        s.v6 || s.prefix >= 31 ? 'Addresses' : 'Hosts',
        '${s.format(first)} – ${s.format(last)}',
      ),
      (
        s.v6 || s.prefix >= 31 ? 'Number of addresses' : 'Usable hosts',
        Subnet.countText(count),
      ),
      if (s.networks64 case final n?) ('/64 networks', Subnet.countText(n)),
      ('Kind', s.kind),
      if (s.reverseZone case final z?) ('Reverse DNS zone', z),
      if (s.v6) ('Expanded', s.expanded(s.address)),
    ];
  }

  Report _report(Subnet s) => Report(
    tool: 'subnet',
    title: 'Subnet calculator',
    target: _text.text.trim(),
    appVersion: widget.engine.appVersion,
    summary: s.cidr,
    facts: _facts(s),
    json: {
      'subnet': {
        'input': _text.text.trim(),
        'network': s.format(s.network),
        'prefix': s.prefix,
        if (!s.v6) 'netmask': s.format(s.mask),
        if (!s.v6 && s.prefix <= 30) 'broadcast': s.format(s.last),
        'first': s.format(s.hosts.$1),
        'last': s.format(s.hosts.$2),
        'count': s.hosts.$3.toString(),
        'kind': s.kind,
        'reverse_zone': ?s.reverseZone,
      },
    },
  );

  @override
  Widget build(BuildContext context) {
    final (subnet, error) = _parse();
    return AdaptivePage(
      title: 'Subnet calculator',
      actions: [
        shareAction(
          context,
          enabled: subnet != null,
          report: () => _report(subnet!),
        ),
      ],
      children: [
        AdaptiveTextField(
          controller: _text,
          label: 'Address with prefix or mask',
          hint: '10.0.0.5/22, 192.168.1.10 255.255.255.0, 2001:db8::/48',
          keyboardType: TextInputType.url,
          textInputAction: TextInputAction.done,
        ),
        const SizedBox(height: 12),
        if (error != null) ErrorNotice(error),
        if (subnet != null) ..._results(context, subnet),
      ],
    );
  }

  List<Widget> _results(BuildContext context, Subnet s) {
    if (_splitOf != s.cidr) {
      _split = null;
      _splitOf = s.cidr;
    }
    final maxSplit = s.prefix + 8 > s.bits ? s.bits : s.prefix + 8;
    final split = _split ?? (s.prefix < maxSplit ? s.prefix + 1 : null);
    final parts = split == null ? const <Subnet>[] : s.split(split);
    final total = split == null
        ? BigInt.zero
        : BigInt.one << (split - s.prefix);
    final facts = _facts(s);
    return [
      AdaptiveSection(
        header: s.v6 ? 'IPv6 network' : 'IPv4 network',
        footer: 'Tap a value to copy it.',
        children: [
          for (final (label, value) in facts) _row(context, label, value),
        ],
      ),
      if (!s.v6)
        AdaptiveSection(
          header: 'In binary',
          footer:
              'The first ${s.prefix} bits name the network, the rest a host '
              'in it.',
          children: [
            _row(context, 'Address', s.binary(s.address), long: true),
            _row(context, 'Mask', s.binary(s.mask), long: true),
          ],
        ),
      if (split != null)
        AdaptiveSection(
          header: 'Split',
          footer: total > BigInt.from(parts.length)
              ? 'The first ${parts.length} of ${Subnet.countText(total)}.'
              : null,
          children: [
            AdaptiveTile(
              icon: const AdaptiveIcon(
                Icons.call_split,
                CupertinoIcons.square_split_2x1,
              ),
              title: 'Into /$split',
              subtitle:
                  '${Subnet.countText(total)} networks of '
                  '${Subnet.countText(BigInt.one << (s.bits - split))} '
                  'addresses',
              onTap: () => showActionSheet(
                context,
                title: 'Split ${s.cidr} into',
                actions: [
                  for (var p = s.prefix + 1; p <= maxSplit; p++)
                    SheetAction(
                      label:
                          '/$p · ${Subnet.countText(BigInt.one << (p - s.prefix))} '
                          'networks',
                      selected: p == split,
                      onPressed: () => setState(() => _split = p),
                    ),
                ],
              ),
            ),
            for (final n in parts)
              AdaptiveTile(
                title: n.cidr,
                subtitle: s.v6
                    ? null
                    : '${n.format(n.hosts.$1)} – ${n.format(n.hosts.$2)}',
                onTap: () =>
                    copyWithNotice(context, n.cidr, notice: '${n.cidr} copied'),
                chevron: false,
              ),
          ],
        ),
    ];
  }

  /// A label and its value, which a tap copies: beside it when short, under
  /// it when long or with large text.
  Widget _row(
    BuildContext context,
    String label,
    String value, {
    bool long = false,
  }) {
    void copy() => copyWithNotice(context, value, notice: '$label copied');
    return long || largeText(context) || value.length > 18
        ? AdaptiveTile(
            title: label,
            subtitle: value,
            onTap: copy,
            chevron: false,
          )
        : AdaptiveTile(
            title: label,
            trailing: Text(value),
            onTap: copy,
            chevron: false,
          );
  }
}
