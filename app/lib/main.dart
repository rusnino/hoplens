import 'package:material_ui/material_ui.dart';

void main() => runApp(const HopLensApp());

class HopLensApp extends StatelessWidget {
  const HopLensApp({super.key, this.themeMode = ThemeMode.system});

  final ThemeMode themeMode;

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
      home: const ToolsScreen(),
    );
  }
}

/// A diagnostic tool shown on the home screen.
class Tool {
  const Tool(this.title, this.subtitle, this.icon, {this.milestone});

  final String title;
  final String subtitle;
  final IconData icon;

  /// Release that brings the tool; `null` means it is available now.
  final String? milestone;
}

const tools = <Tool>[
  Tool(
    'Ping',
    'Latency and loss to a host',
    Icons.network_ping,
    milestone: 'v0.1',
  ),
  Tool(
    'Traceroute',
    'Every hop on the path',
    Icons.alt_route,
    milestone: 'v0.1',
  ),
  Tool(
    'DNS / WHOIS / ASN',
    'Records, owners, prefixes',
    Icons.dns,
    milestone: 'v0.1',
  ),
  Tool(
    'Path monitor',
    'Continuous per-hop latency and loss',
    Icons.timeline,
    milestone: 'v0.2',
  ),
  Tool(
    'Bandwidth',
    'TCP/UDP/QUIC test to an xfr server',
    Icons.speed,
    milestone: 'v0.3',
  ),
  Tool(
    'MTU / ECMP',
    'Path MTU, multipath discovery',
    Icons.call_split,
    milestone: 'v0.4',
  ),
];

class ToolsScreen extends StatelessWidget {
  const ToolsScreen({super.key});

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(title: const Text('HopLens')),
      body: ListView.separated(
        itemCount: tools.length,
        separatorBuilder: (_, _) => const Divider(height: 1),
        itemBuilder: (context, i) {
          final t = tools[i];
          return ListTile(
            leading: Icon(t.icon),
            title: Text(t.title),
            subtitle: Text(t.subtitle),
            trailing: t.milestone == null
                ? null
                : Chip(label: Text(t.milestone!)),
            enabled: t.milestone == null,
          );
        },
      ),
    );
  }
}
