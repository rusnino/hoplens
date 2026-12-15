// The app prefills the repository's bug form by its field ids: they must
// stay in step (.github/ISSUE_TEMPLATE/bug.yml, lib/about/report_problem.dart).
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:hoplens/about/report_problem.dart';

void main() {
  test('every field the app fills in is in the bug form', () {
    final form = File('../.github/ISSUE_TEMPLATE/bug.yml').readAsStringSync();
    final ids = {
      for (final m in RegExp(
        r'^\s+id: (\S+)$',
        multiLine: true,
      ).allMatches(form))
        m.group(1)!,
    };
    final uri = newIssueUri(
      version: '1.0.0',
      device: (system: 'Android 15 (API 35)', model: 'Google Pixel 7'),
      tool: 'Traceroute',
    );
    expect(uri.path, '/rusnino/hoplens/issues/new');
    expect(uri.queryParameters['template'], 'bug.yml');
    for (final key in uri.queryParameters.keys) {
      if (key == 'template' || key == 'title') continue;
      expect(ids, contains(key), reason: 'no field "$key" in bug.yml');
    }
    // Required fields the app cannot fill are left to the user.
    expect(ids, containsAll(['what', 'result', 'network']));
  });
}
