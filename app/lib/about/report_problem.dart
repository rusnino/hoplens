import 'package:cupertino_ui/cupertino_ui.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../share/report.dart';
import '../ui/adaptive.dart';
import '../ui/links.dart';

/// The system and phone a report comes from: "Android 15 (API 35)",
/// "Google Pixel 7"; "iOS 27.1", "iPhone14,2".
typedef DeviceInfo = ({String system, String model});

/// Reads [DeviceInfo] from the platform (channel `hoplens/app`:
/// `MainActivity.kt`, `AppDelegate.swift`); null without one. Tests replace
/// it.
Future<DeviceInfo?> Function() readDevice = _readDevice;

const _app = MethodChannel('hoplens/app');

Future<DeviceInfo?> _readDevice() async {
  try {
    final m = await _app.invokeMapMethod<String, String>('device');
    if (m == null) return null;
    return (system: m['system'] ?? '', model: m['model'] ?? '');
  } on MissingPluginException {
    return null;
  } on PlatformException {
    return null;
  }
}

/// A new issue from the repository's bug form (`.github/ISSUE_TEMPLATE/
/// bug.yml`), with what the app knows filled in by the fields' ids.
Uri newIssueUri({required String version, DeviceInfo? device, String? tool}) =>
    AppLinks.newIssue.replace(
      queryParameters: {
        'template': 'bug.yml',
        if (tool != null) 'title': '$tool: ',
        'tool': ?tool,
        'version': version,
        if (device != null && device.system.isNotEmpty) 'system': device.system,
        if (device != null && device.model.isNotEmpty) 'device': device.model,
      },
    );

/// About › Report a problem, and Share › Report a problem with a [result]:
/// says what happens, copies the result as text to paste, then opens the
/// bug form on GitHub in the browser. Nothing is sent until the user submits
/// it there.
Future<void> reportProblem(
  BuildContext context, {
  required String version,
  Report? result,
}) async {
  final device = await readDevice();
  if (!context.mounted) return;
  const title = 'Report a problem on GitHub';
  final body = [
    if (result != null)
      'The result will be copied: paste it into the report under Result.',
    'The report opens on GitHub with the app version, system and phone '
        'model filled in. Reports there are public, so leave out addresses '
        'and names you want to keep private. It needs a free GitHub account.',
  ].join('\n\n');
  final bool? go;
  if (isApple(context)) {
    go = await showCupertinoDialog<bool>(
      context: context,
      builder: (ctx) => CupertinoAlertDialog(
        title: const Text(title),
        content: Text(body),
        actions: [
          CupertinoDialogAction(
            onPressed: () => Navigator.of(ctx).pop(false),
            child: const Text('Cancel'),
          ),
          CupertinoDialogAction(
            isDefaultAction: true,
            onPressed: () => Navigator.of(ctx).pop(true),
            child: const Text('Open GitHub'),
          ),
        ],
      ),
    );
  } else {
    go = await showDialog<bool>(
      context: context,
      builder: (ctx) => AlertDialog(
        title: const Text(title),
        content: Text(body),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(false),
            child: const Text('Cancel'),
          ),
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(true),
            child: const Text('Open GitHub'),
          ),
        ],
      ),
    );
  }
  if (go != true) return;
  if (result != null) {
    await Clipboard.setData(ClipboardData(text: result.text()));
  }
  await openLink(
    newIssueUri(version: version, device: device, tool: result?.title),
  );
}
