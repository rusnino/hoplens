import 'package:cupertino_ui/cupertino_ui.dart';
import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../ui/adaptive.dart';

const _acceptedKey = 'scanNoticeAccepted';

/// Before the first LAN or port scan: asks the user to scan only networks
/// they may test. Remembered once accepted; `false` means "do not scan".
Future<bool> confirmScanOnce(BuildContext context) async {
  final prefs = await SharedPreferences.getInstance();
  if (prefs.getBool(_acceptedKey) ?? false) return true;
  if (!context.mounted) return false;
  const title = 'Scan only your own networks';
  const body =
      'Scans connect to many addresses and ports. Scan only networks and '
      'hosts you own or have permission to test: elsewhere a scan can break '
      'the network\'s rules or the law, and set off security alerts.';
  final bool? ok;
  if (isApple(context)) {
    ok = await showCupertinoDialog<bool>(
      context: context,
      builder: (ctx) => CupertinoAlertDialog(
        title: const Text(title),
        content: const Text(body),
        actions: [
          CupertinoDialogAction(
            onPressed: () => Navigator.of(ctx).pop(false),
            child: const Text('Cancel'),
          ),
          CupertinoDialogAction(
            isDefaultAction: true,
            onPressed: () => Navigator.of(ctx).pop(true),
            child: const Text('Scan'),
          ),
        ],
      ),
    );
  } else {
    ok = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: const Text(title),
        content: const Text(body),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(false),
            child: const Text('Cancel'),
          ),
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(true),
            child: const Text('Scan'),
          ),
        ],
      ),
    );
  }
  if (ok != true) return false;
  await prefs.setBool(_acceptedKey, true);
  return true;
}

/// The reminder under scan controls.
class ScanReminder extends StatelessWidget {
  const ScanReminder({super.key});

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return Padding(
      padding: const EdgeInsets.only(top: 4, bottom: 8),
      child: Text(
        'Scan only networks and hosts you own or may test.',
        style: theme.textTheme.bodySmall?.copyWith(
          color: theme.colorScheme.onSurfaceVariant,
        ),
      ),
    );
  }
}
