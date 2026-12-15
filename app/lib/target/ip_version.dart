import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoIcons;
import 'package:material_ui/material_ui.dart';

import '../net/net_engine.dart' show IpFamily;
import '../ui/adaptive.dart';

/// How the IP version reads in a subtitle, a helper line and its sheet.
String ipFamilyLabel(IpFamily f) => switch (f) {
  IpFamily.auto => 'Automatic',
  IpFamily.v4 => 'IPv4',
  IpFamily.v6 => 'IPv6',
};

/// The toolbar's IP version action: the target screen's, and the Tools
/// tab's screens' and Bandwidth's for the host typed there (docs/probing.md).
/// Disabled ([onChanged] null) while a measurement runs.
AdaptiveAction ipVersionAction(
  BuildContext context, {
  required IpFamily family,
  required ValueChanged<IpFamily>? onChanged,
}) => AdaptiveAction(
  label: 'IP version: ${ipFamilyLabel(family)}',
  icon: Icons.tune,
  cupertinoIcon: CupertinoIcons.slider_horizontal_3,
  onPressed: onChanged == null
      ? null
      : () => chooseIpVersion(context, current: family, onChosen: onChanged),
);

/// Automatic, IPv4 or IPv6, with what each means.
Future<void> chooseIpVersion(
  BuildContext context, {
  required IpFamily current,
  required ValueChanged<IpFamily> onChosen,
}) => showActionSheet(
  context,
  title: 'IP version',
  message:
      '${current == IpFamily.auto ? 'Now: Automatic, the' : 'Now: ${ipFamilyLabel(current)}. Automatic is the'}'
      ' system\'s order (IPv6 first when both work). IPv6 also reaches '
      'IPv4-only hosts through the network\'s NAT64.',
  actions: [
    for (final (f, icon) in const [
      (IpFamily.auto, Icons.auto_mode),
      (IpFamily.v4, Icons.looks_4_outlined),
      (IpFamily.v6, Icons.looks_6_outlined),
    ])
      SheetAction(
        label: ipFamilyLabel(f),
        icon: f == current ? Icons.check : icon,
        onPressed: () => onChosen(f),
      ),
  ],
);

/// The host field's helper line when a version is chosen ("Over IPv6
/// only"); none for Automatic.
String? ipVersionHelper(IpFamily f) =>
    f == IpFamily.auto ? null : 'Over ${ipFamilyLabel(f)} only';
