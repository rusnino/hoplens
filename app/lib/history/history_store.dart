import 'dart:convert';
import 'dart:io';

import 'dart:async';

import 'package:flutter/foundation.dart';

import '../net/net_engine.dart';
import '../share/report.dart';
import '../share/report_image.dart';
import '../net/run_network.dart';

/// [saveToHistory] from a `dispose`: the tree is being taken down then, and
/// History's lists can rebuild only once it is done.
void saveToHistoryLater(Report report, {NetEngine? engine}) =>
    scheduleMicrotask(() => saveToHistory(report, engine: engine));

/// Keeps a finished run in the history; a full disk only loses the entry.
/// The network is the report's, noted when the run started; without it and
/// with [engine], it is looked up and added once known (a lookup can take a
/// few seconds; the entry is there at once).
void saveToHistory(Report report, {NetEngine? engine}) {
  final String id;
  try {
    id = HistoryStore.instance.save(report);
  } on Object catch (e) {
    debugPrint('history: not saved: $e');
    return;
  }
  if (engine == null || report.network != null) return;
  unawaited(
    RunNetworkProbe.instance.current(engine).then((network) {
      if (network != null) HistoryStore.instance.attachNetwork(id, network);
    }, onError: (Object e) => debugPrint('history: no network: $e')),
  );
}

/// One saved result in the list: enough to show the row without reading
/// the whole report.
class HistoryEntry {
  const HistoryEntry({
    required this.id,
    required this.tool,
    required this.title,
    required this.target,
    required this.time,
    this.summary,
    this.network,
  });

  /// The file name without ".json".
  final String id;
  final String tool;
  final String title;
  final String target;
  final DateTime time;
  final String? summary;

  /// The network the run was on; older entries have none.
  final RunNetwork? network;

  HistoryEntry withNetwork(RunNetwork? n) => HistoryEntry(
    id: id,
    tool: tool,
    title: title,
    target: target,
    time: time,
    summary: summary,
    network: n,
  );

  Map<String, Object?> toJson() => {
    'id': id,
    'tool': tool,
    'title': title,
    'target': target,
    'time': isoTime(time),
    'summary': summary,
    'network': ?network?.toJson(),
  };

  static HistoryEntry fromJson(String id, Map<String, Object?> m) =>
      HistoryEntry(
        id: id,
        tool: m['tool'] as String,
        title: m['title'] as String,
        target: m['target'] as String,
        time: DateTime.parse(m['time'] as String).toLocal(),
        summary: m['summary'] as String?,
        network: RunNetwork.fromJson(m['network']),
      );
}

/// Finished runs, kept on the phone as one JSON file per result in the
/// app's own folder (excluded from backups; see docs/privacy.md), listed in
/// `index.json` so the list opens without reading every result. Newest
/// first, at most [limit]. Reads and writes are small and synchronous.
/// Without a folder (widget tests) it keeps them in memory.
class HistoryStore extends ChangeNotifier {
  HistoryStore._();

  static final instance = HistoryStore._();

  static const limit = 200;

  Directory? _dir;
  final Map<String, Map<String, Object?>> _memory = {};
  List<HistoryEntry>? _entries;

  /// Keeps the history in [dir] from now on (the app calls this at start).
  void open(Directory dir) {
    _dir = dir..createSync(recursive: true);
    _entries = null;
    notifyListeners();
  }

  /// Back to an empty in-memory history (tests).
  @visibleForTesting
  void reset() {
    _dir = null;
    _memory.clear();
    _entries = null;
  }

  List<HistoryEntry> get entries => _entries ??= _load();

  /// Saves [report] and returns its id; the oldest results beyond [limit]
  /// go. Saving a report with the same time, tool and target again (a
  /// paused monitor session) replaces it and keeps its network.
  String save(Report report, {RunNetwork? network}) {
    final t = report.time;
    final id =
        '${t.millisecondsSinceEpoch}-${report.tool}-'
        '${report.target.replaceAll(RegExp(r'[^A-Za-z0-9.-]+'), '-')}';
    network ??=
        report.network ?? entries.where((e) => e.id == id).firstOrNull?.network;
    final stored = {...report.toStored(), 'network': ?network?.toJson()};
    _write(id, stored);
    final entry = HistoryEntry(
      id: id,
      tool: report.tool,
      title: report.title,
      target: report.target,
      time: report.time,
      summary: report.summary,
      network: network,
    );
    final list = [entry, ...entries.where((e) => e.id != id)];
    for (final old in list.skip(limit)) {
      _deleteFile(old.id);
    }
    _entries = list.take(limit).toList();
    _writeIndex();
    notifyListeners();
    return id;
  }

  /// Adds the network to a saved result, if it is still there.
  void attachNetwork(String id, RunNetwork network) {
    final i = entries.indexWhere((e) => e.id == id);
    if (i < 0) return;
    final stored = _dir == null ? _memory[id] : _readFile(id);
    if (stored != null) _write(id, {...stored, 'network': network.toJson()});
    _entries = [...entries]..[i] = entries[i].withNetwork(network);
    _writeIndex();
    notifyListeners();
  }

  void _write(String id, Map<String, Object?> stored) {
    final dir = _dir;
    if (dir == null) {
      _memory[id] = stored;
    } else {
      File('${dir.path}/$id.json').writeAsStringSync(jsonEncode(stored));
    }
  }

  Report? read(String id) {
    final stored = _dir == null ? _memory[id] : _readFile(id);
    if (stored == null) return null;
    final json = (stored['json'] as Map?)?.cast<String, Object?>() ?? {};
    final chart = storedChart(stored['tool'] as String, json);
    return Report.fromStored(
      stored,
      chart: chart?.chart,
      chartOwnHeight: chart?.ownHeight ?? false,
    );
  }

  void delete(String id) {
    _deleteFile(id);
    _entries = [...entries.where((e) => e.id != id)];
    _writeIndex();
    notifyListeners();
  }

  void clear() {
    for (final e in entries) {
      _deleteFile(e.id);
    }
    _entries = [];
    _writeIndex();
    notifyListeners();
  }

  void _deleteFile(String id) {
    final dir = _dir;
    if (dir == null) {
      _memory.remove(id);
      return;
    }
    final f = File('${dir.path}/$id.json');
    if (f.existsSync()) f.deleteSync();
  }

  File? get _index => _dir == null ? null : File('${_dir!.path}/index.json');

  void _writeIndex() => _index?.writeAsStringSync(
    jsonEncode([for (final e in entries) e.toJson()]),
  );

  Map<String, Object?>? _readFile(String id) {
    final f = File('${_dir!.path}/$id.json');
    if (!f.existsSync()) return null;
    try {
      return (jsonDecode(f.readAsStringSync()) as Map).cast<String, Object?>();
    } on FormatException {
      return null;
    }
  }

  List<HistoryEntry> _load() {
    final dir = _dir;
    if (dir == null) {
      return [
        for (final MapEntry(key: id, value: m) in _memory.entries)
          HistoryEntry.fromJson(id, m),
      ]..sort((a, b) => b.time.compareTo(a.time));
    }
    final index = _index!;
    if (index.existsSync()) {
      try {
        return [
          for (final e in jsonDecode(index.readAsStringSync()) as List)
            HistoryEntry.fromJson(
              (e as Map)['id'] as String,
              e.cast<String, Object?>(),
            ),
        ];
      } on Object {
        // Damaged: rebuilt from the files below.
      }
    }
    final list = <HistoryEntry>[];
    for (final f in dir.listSync().whereType<File>()) {
      final name = f.uri.pathSegments.last;
      if (!name.endsWith('.json') || name == 'index.json') continue;
      final id = name.substring(0, name.length - 5);
      final m = _readFile(id);
      if (m == null) continue;
      try {
        list.add(HistoryEntry.fromJson(id, m));
      } on Object {
        // A file from a future version or damaged: leave it out.
      }
    }
    list.sort((a, b) => b.time.compareTo(a.time));
    _entries = list;
    _writeIndex();
    return list;
  }
}
