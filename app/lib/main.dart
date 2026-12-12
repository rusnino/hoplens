import 'package:material_ui/material_ui.dart';

import 'lookup/lookup_screen.dart';
import 'monitor/path_monitor_screen.dart';
import 'net/net_engine.dart';
import 'netinfo/network_info_screen.dart';
import 'ping/ping_screen.dart';
import 'src/rust/frb_generated.dart';
import 'trace/traceroute_screen.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  await RustLib.init();
  runApp(const HopLensApp(engine: RustNetEngine()));
}

class HopLensApp extends StatelessWidget {
  const HopLensApp({
    super.key,
    required this.engine,
    this.themeMode = ThemeMode.system,
    this.home,
  });

  final NetEngine engine;
  final ThemeMode themeMode;

  /// Overrides the start screen (used for screenshots).
  final Widget? home;

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'HopLens',
      debugShowCheckedModeBanner: false,
      themeMode: themeMode,
      theme: ThemeData(colorSchemeSeed: Colors.teal, useMaterial3: true),
      darkTheme: ThemeData(
        colorSchemeSeed: Colors.teal,
        brightness: Brightness.dark,
        useMaterial3: true,
      ),
      home: home ?? ToolsScreen(engine: engine),
    );
  }
}

/// A diagnostic tool shown on the home screen.
class Tool {
  const Tool(this.title, this.subtitle, this.icon, {this.milestone, this.open});

  final String title;
  final String subtitle;
  final IconData icon;

  /// Release that brings the tool; `null` means it is available now.
  final String? milestone;

  /// Builds the tool's screen; `null` while the tool is not available.
  final Widget Function(NetEngine engine)? open;
}

final tools = <Tool>[
  Tool(
    'Network info',
    'Public IP, interfaces, first hop',
    Icons.public,
    open: (engine) => NetworkInfoScreen(engine: engine),
  ),
  Tool(
    'Ping',
    'Latency and loss to a host',
    Icons.network_ping,
    open: (engine) => PingScreen(engine: engine),
  ),
  Tool(
    'Traceroute',
    'Every hop on the path',
    Icons.alt_route,
    open: (engine) => TracerouteScreen(engine: engine),
  ),
  Tool(
    'DNS / WHOIS / ASN',
    'Records, owners, prefixes',
    Icons.dns,
    open: (engine) => LookupScreen(engine: engine),
  ),
  Tool(
    'Path monitor',
    'Continuous per-hop latency and loss',
    Icons.timeline,
    open: (engine) => PathMonitorScreen(engine: engine),
  ),
  const Tool(
    'Bandwidth',
    'TCP/UDP/QUIC test to an xfr server',
    Icons.speed,
    milestone: 'v0.3',
  ),
  const Tool(
    'MTU / ECMP',
    'Path MTU, multipath discovery',
    Icons.call_split,
    milestone: 'v0.4',
  ),
];

class ToolsScreen extends StatelessWidget {
  const ToolsScreen({super.key, required this.engine});

  final NetEngine engine;

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(title: const Text('HopLens')),
      body: ListView.separated(
        itemCount: tools.length,
        separatorBuilder: (_, _) => const Divider(height: 1),
        itemBuilder: (context, i) {
          final t = tools[i];
          final open = t.open;
          return ListTile(
            leading: Icon(t.icon),
            title: Text(t.title),
            subtitle: Text(t.subtitle),
            trailing: t.milestone == null
                ? const Icon(Icons.chevron_right)
                : Chip(label: Text(t.milestone!)),
            enabled: open != null,
            onTap: open == null
                ? null
                : () => Navigator.of(
                    context,
                  ).push(MaterialPageRoute<void>(builder: (_) => open(engine))),
          );
        },
      ),
    );
  }
}
