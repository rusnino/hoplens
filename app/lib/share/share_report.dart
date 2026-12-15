import 'dart:convert';

import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoIcons;
import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';
import 'package:share_plus/share_plus.dart';

import '../about/report_problem.dart';
import '../ui/adaptive.dart';
import 'report.dart';
import 'report_image.dart';

/// Hands shared results to the system share sheet. Tests replace [sharer].
abstract class Sharer {
  Future<void> shareText(String text, {required String subject, Rect? origin});

  Future<void> shareFile(
    Uint8List bytes, {
    required String name,
    required String mimeType,
    required String subject,
    Rect? origin,
  });
}

class PlatformSharer implements Sharer {
  const PlatformSharer();

  @override
  Future<void> shareText(
    String text, {
    required String subject,
    Rect? origin,
  }) => SharePlus.instance.share(
    ShareParams(text: text, subject: subject, sharePositionOrigin: origin),
  );

  @override
  Future<void> shareFile(
    Uint8List bytes, {
    required String name,
    required String mimeType,
    required String subject,
    Rect? origin,
  }) => SharePlus.instance.share(
    ShareParams(
      files: [XFile.fromData(bytes, mimeType: mimeType, name: name)],
      fileNameOverrides: [name],
      subject: subject,
      sharePositionOrigin: origin,
    ),
  );
}

@visibleForTesting
Sharer sharer = const PlatformSharer();

/// The toolbar's Share action, disabled until there is a result.
AdaptiveAction shareAction(
  BuildContext context, {
  required bool enabled,
  required Report Function() report,
}) => AdaptiveAction(
  label: 'Share',
  icon: Icons.share,
  cupertinoIcon: CupertinoIcons.share,
  onPressed: enabled ? () => shareReport(context, report()) : null,
);

/// Asks how to share [report] — text, image or JSON file — and opens the
/// share sheet with it.
Future<void> shareReport(BuildContext context, Report report) {
  final origin = _origin(context);
  Future<void> run(Future<void> Function() share) async {
    try {
      await share();
    } catch (e) {
      if (context.mounted) showNotice(context, 'Could not share', error: true);
    }
  }

  return showActionSheet(
    context,
    title: 'Share ${report.title.toLowerCase()} result',
    actions: [
      SheetAction(
        label: 'Text',
        icon: Icons.notes,
        cupertinoIcon: CupertinoIcons.text_alignleft,
        onPressed: () => run(
          () => sharer.shareText(
            report.text(),
            subject: report.heading,
            origin: origin,
          ),
        ),
      ),
      SheetAction(
        label: 'Image',
        icon: Icons.image_outlined,
        cupertinoIcon: CupertinoIcons.photo,
        onPressed: () => run(() async {
          final png = await renderReportPng(context, report);
          await sharer.shareFile(
            png,
            name: report.fileName('png'),
            mimeType: 'image/png',
            subject: report.heading,
            origin: origin,
          );
        }),
      ),
      SheetAction(
        label: 'JSON file',
        icon: Icons.data_object,
        cupertinoIcon: CupertinoIcons.doc_text,
        onPressed: () => run(
          () => sharer.shareFile(
            utf8.encode(report.jsonText()),
            name: report.fileName('json'),
            mimeType: 'application/json',
            subject: report.heading,
            origin: origin,
          ),
        ),
      ),
      SheetAction(
        label: 'Report a problem',
        icon: Icons.bug_report_outlined,
        cupertinoIcon: CupertinoIcons.exclamationmark_bubble,
        onPressed: () =>
            reportProblem(context, version: report.appVersion, result: report),
      ),
    ],
  );
}

/// Where the iPad popover points: the top right of the page, where the
/// Share button is.
Rect? _origin(BuildContext context) {
  final box = context.findRenderObject();
  if (box is! RenderBox || !box.hasSize) return null;
  final topLeft = box.localToGlobal(Offset.zero);
  return Rect.fromLTWH(topLeft.dx + box.size.width - 56, topLeft.dy, 44, 44);
}
