import 'dart:convert';
import 'dart:typed_data';
import 'dart:ui';

import 'package:hoplens/share/share_report.dart';

/// Records what the app hands to the share sheet.
class FakeSharer implements Sharer {
  final texts = <String>[];
  final files = <({String name, String mimeType, Uint8List bytes})>[];
  Rect? lastOrigin;

  String get lastFileText => utf8.decode(files.last.bytes);

  @override
  Future<void> shareText(
    String text, {
    required String subject,
    Rect? origin,
  }) async {
    texts.add(text);
    lastOrigin = origin;
  }

  @override
  Future<void> shareFile(
    Uint8List bytes, {
    required String name,
    required String mimeType,
    required String subject,
    Rect? origin,
  }) async {
    files.add((name: name, mimeType: mimeType, bytes: bytes));
    lastOrigin = origin;
  }
}
