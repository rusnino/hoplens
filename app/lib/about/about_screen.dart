import 'package:cupertino_ui/cupertino_ui.dart';
import 'package:material_ui/material_ui.dart';

import '../net/net_engine.dart';
import '../ui/adaptive.dart';
import '../ui/links.dart';
import 'licenses_screen.dart';
import 'notifications_tile.dart';
import 'report_problem.dart';

/// Version, privacy policy, source code and support.
class AboutScreen extends StatelessWidget {
  const AboutScreen({super.key, required this.engine});

  final NetEngine engine;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final secondary = isApple(context)
        ? CupertinoColors.secondaryLabel.resolveFrom(context)
        : theme.colorScheme.onSurfaceVariant;
    return AdaptivePage(
      title: 'About',
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(4, 8, 4, 20),
          child: Column(
            children: [
              ClipRRect(
                borderRadius: BorderRadius.circular(18),
                child: Image.asset(
                  'assets/about/icon.png',
                  width: 80,
                  height: 80,
                  semanticLabel: 'HopLens icon',
                ),
              ),
              const SizedBox(height: 12),
              Text('HopLens', style: theme.textTheme.headlineSmall),
              Text(
                'Version ${engine.appVersion}',
                style: theme.textTheme.bodyMedium?.copyWith(color: secondary),
              ),
              const SizedBox(height: 8),
              Text(
                'Network diagnostics: ping, traceroute, path monitoring, '
                'DNS / WHOIS / ASN and bandwidth tests.',
                textAlign: TextAlign.center,
                style: theme.textTheme.bodyMedium?.copyWith(color: secondary),
              ),
            ],
          ),
        ),
        const NotificationsSection(),
        AdaptiveSection(
          footer:
              'HopLens collects no personal data: probes go only to the '
              'hosts you test. Free and open source (MIT or Apache-2.0).',
          children: [
            AdaptiveTile(
              icon: const AdaptiveIcon(
                Icons.privacy_tip_outlined,
                CupertinoIcons.hand_raised,
              ),
              title: 'Privacy policy',
              onTap: () => openLink(AppLinks.privacyPolicy),
            ),
            AdaptiveTile(
              icon: const AdaptiveIcon(
                Icons.code,
                CupertinoIcons.chevron_left_slash_chevron_right,
              ),
              title: 'Source code',
              subtitle: 'github.com/rusnino/hoplens',
              onTap: () => openLink(AppLinks.source),
            ),
            AdaptiveTile(
              icon: const AdaptiveIcon(
                Icons.description_outlined,
                CupertinoIcons.doc_text,
              ),
              title: 'Open-source licenses',
              onTap: () => pushPage<void>(
                context,
                title: 'Open-source licenses',
                builder: (_) => const LicensesScreen(),
              ),
            ),
            AdaptiveTile(
              icon: const AdaptiveIcon(
                Icons.bug_report_outlined,
                CupertinoIcons.exclamationmark_bubble,
              ),
              title: 'Report a problem',
              subtitle: 'On GitHub',
              onTap: () => reportProblem(context, version: engine.appVersion),
            ),
          ],
        ),
      ],
    );
  }
}
