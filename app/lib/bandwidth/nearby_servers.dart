import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoIcons;
import 'package:material_ui/material_ui.dart';

import '../net/local_network.dart';
import '../net/net_engine.dart';
import '../ui/adaptive.dart';

/// xfr servers that announce themselves on this network; tapping one
/// returns it.
Future<NearbyServer?> pickNearbyServer(
  BuildContext context, {
  required NetEngine engine,
}) => pushPage<NearbyServer>(
  context,
  title: 'Servers nearby',
  builder: (_) => NearbyServersPage(engine: engine),
);

class NearbyServersPage extends StatefulWidget {
  const NearbyServersPage({super.key, required this.engine});

  final NetEngine engine;

  @override
  State<NearbyServersPage> createState() => _NearbyServersPageState();
}

class _NearbyServersPageState extends State<NearbyServersPage> {
  List<NearbyServer>? _found;
  String? _error;
  int _run = 0;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) => _look());
  }

  Future<void> _look() async {
    final run = ++_run;
    setState(() {
      _found = null;
      _error = null;
    });
    // iOS asks for Local Network on the first look: explain it first.
    await explainLocalNetworkOnce(context, '192.168.0.1');
    if (!mounted || run != _run) return;
    try {
      final found = await widget.engine.nearbyServers(xfrServiceType);
      if (!mounted || run != _run) return;
      setState(() => _found = found);
    } catch (e) {
      if (!mounted || run != _run) return;
      setState(() {
        _found = const [];
        _error = errorText(e);
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    final found = _found;
    final looking = found == null;
    return AdaptivePage(
      title: 'Servers nearby',
      actions: [
        AdaptiveAction(
          label: 'Look again',
          icon: Icons.refresh,
          cupertinoIcon: CupertinoIcons.arrow_clockwise,
          onPressed: looking ? null : _look,
        ),
      ],
      children: [
        StatusLine(
          text: switch (found) {
            null => 'Looking for xfr servers on this network…',
            [] => 'No xfr server announced itself',
            [_] => '1 xfr server on this network',
            _ => '${found.length} xfr servers on this network',
          },
          busy: looking,
        ),
        if (_error != null) ErrorNotice(_error!),
        if (found != null && found.isNotEmpty)
          AdaptiveSection(
            footer: 'Tap one to test against it.',
            children: [
              for (final s in found)
                AdaptiveTile(
                  icon: const AdaptiveIcon(
                    Icons.dns,
                    CupertinoIcons.device_desktop,
                  ),
                  title: s.name,
                  subtitle: s.address,
                  onTap: () => Navigator.of(context).pop(s),
                ),
            ],
          ),
        if (found != null && found.isEmpty && _error == null)
          const Padding(
            padding: EdgeInsets.only(top: 8),
            child: Text(
              '`xfr serve` announces itself on the local network (unless '
              'started with --no-mdns). A server on another network, or '
              'behind a router that drops multicast, has to be entered by '
              'address.',
            ),
          ),
      ],
    );
  }
}
