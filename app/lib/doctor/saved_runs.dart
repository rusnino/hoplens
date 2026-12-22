import 'dart:async';

import 'package:clock/clock.dart';
import 'package:cupertino_ui/cupertino_ui.dart' show CupertinoIcons;
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../net/local_network.dart' show ErrorNotice;
import '../net/net_engine.dart';
import '../net/run_network.dart';
import '../ui/adaptive.dart';
import '../ui/verdict_card.dart';
import 'doctor_baseline.dart';
import 'doctor_screen.dart';

/// The system's file picker for one text file: Android's Storage Access
/// Framework, iOS's document picker (no storage permission on either);
/// null when cancelled. Tests replace it.
Future<String?> Function() pickTextFile = () =>
    const MethodChannel('hoplens/files').invokeMethod<String>('openText');

/// The clipboard's text. Tests replace it.
Future<String?> Function() clipboardText = () async =>
    (await Clipboard.getData(Clipboard.kTextPlain))?.text;

/// A run `hoplens doctor --save` wrote, read ([NetEngine.doctorOpen]) and
/// kept with the saved runs under the computer's name; a [FormatException]
/// with what is wrong otherwise.
Future<SavedRun> keepComputerRun(NetEngine engine, String text) async {
  if (text.length > DoctorBaseline.maxLength) {
    throw const FormatException('Larger than a saved run can be');
  }
  final DoctorSaved saved;
  try {
    saved = engine.doctorOpen(text);
  } catch (e) {
    throw FormatException('Not a run hoplens doctor saved: ${errorText(e)}');
  }
  final run = await DoctorBaseline.instance.save(
    text,
    parseDoctorTime(saved.time) ?? clock.now(),
    network: saved.hostName ?? saved.os ?? '',
    gateway: saved.report.gateway ?? '',
    file: true,
  );
  if (run == null) {
    throw const FormatException('Larger than a saved run can be');
  }
  return run;
}

/// "Open in HopLens": a file another app handed over (AirDrop, Files, a
/// file manager or a messenger; the iOS document type and the Android
/// VIEW / SEND filters for JSON). The native side keeps the newest until
/// asked ("takeOpened") and says when one came ("opened").
abstract final class OpenedFiles {
  static const _channel = MethodChannel('hoplens/files');

  /// Gets each file: its text, or why it could not be read.
  static void Function({String? text, String? error})? onOpened;

  /// Starts passing files to [onOpened], and takes one that came before.
  static void listen() {
    _channel.setMethodCallHandler((call) async {
      if (call.method == 'opened') await take();
    });
    unawaited(take());
  }

  /// The file waiting on the native side, if any.
  static Future<void> take() async {
    final Map<Object?, Object?>? file;
    try {
      file = await _channel.invokeMapMethod<Object?, Object?>('takeOpened');
    } on MissingPluginException {
      return; // No native side (widget tests, screenshots).
    } on PlatformException {
      return;
    }
    if (file == null) return;
    final text = file['text'], error = file['error'];
    onOpened?.call(
      text: text is String ? text : null,
      error: error is String ? error : (text is String ? null : 'empty'),
    );
  }
}

/// How a network is named for its saved run: "Wi-Fi · KAZTELECOM-AS",
/// "Mobile data" — the kind of connection and the provider, without the
/// VPN (one that comes and goes is a change, not another network).
String savedRunNetwork(RunNetwork n) => [n.kind, ?n.provider].join(' · ');

/// "Wi-Fi · KAZTELECOM-AS", "ruslans-mac"; for a run without a name, what
/// it is.
String savedRunTitle(SavedRun run) => run.network.isNotEmpty
    ? run.network
    : run.file
    ? 'A computer'
    : 'A network';

/// "2026-12-16 19:58 +0500" (as `hoplens doctor` writes it) as a time.
DateTime? parseDoctorTime(String text) =>
    DateTime.tryParse(text.trim())?.toLocal();

/// The doctor's saved runs: the phone's, one per network, and runs a
/// computer saved with `hoplens doctor --save`, opened from a file or the
/// clipboard. Each opens as its report; from a check, one can be chosen
/// to compare with.
class SavedRunsPage extends StatefulWidget {
  const SavedRunsPage({
    super.key,
    required this.engine,
    this.compared,
    this.onCompare,
  });

  final NetEngine engine;

  /// The run the current check is compared with.
  final SavedRun? compared;

  /// Compares the current check with a run instead; none without a check.
  final ValueChanged<SavedRun>? onCompare;

  @override
  State<SavedRunsPage> createState() => _SavedRunsPageState();
}

class _SavedRunsPageState extends State<SavedRunsPage> {
  final _store = DoctorBaseline.instance;
  bool _opening = false;

  @override
  void initState() {
    super.initState();
    _store.addListener(_changed);
    _store.load();
  }

  void _changed() => setState(() {});

  @override
  void dispose() {
    _store.removeListener(_changed);
    super.dispose();
  }

  Future<void> _open(Future<String?> Function() read) async {
    setState(() => _opening = true);
    String? text;
    try {
      text = await read();
    } on PlatformException catch (e) {
      if (mounted) {
        showNotice(
          context,
          e.message ?? 'The file cannot be read',
          error: true,
        );
      }
    } on MissingPluginException {
      // No picker (a test without one): nothing was opened.
    } finally {
      if (mounted) setState(() => _opening = false);
    }
    if (text == null || !mounted) return;
    final SavedRun run;
    try {
      run = await keepComputerRun(widget.engine, text);
    } on FormatException catch (e) {
      if (mounted) showNotice(context, e.message, error: true);
      return;
    }
    if (mounted) await _show(run);
  }

  Future<void> _show(SavedRun run) async {
    final onCompare = widget.onCompare;
    final compared = await pushPage<bool>(
      context,
      title: savedRunTitle(run),
      builder: (_) => SavedRunPage(
        engine: widget.engine,
        run: run,
        onCompare: onCompare == null ? null : () => onCompare(run),
      ),
    );
    // Back to the check, which now compares with that run.
    if (compared == true && mounted) Navigator.of(context).pop();
  }

  Widget _tile(SavedRun run) {
    String? status;
    try {
      status = widget.engine.doctorOpen(run.json).report.verdictStatus;
    } catch (_) {
      status = null;
    }
    final compared = identical(run, widget.compared);
    return Semantics(
      label: compared ? 'Compared with this check' : null,
      child: AdaptiveTile(
        icon: status == null
            ? const AdaptiveIcon(Icons.description_outlined, CupertinoIcons.doc)
            : doctorStatusIcon(context, status),
        title: savedRunTitle(run),
        subtitle: [
          doctorTime(run.time),
          if (run.gateway.isNotEmpty) 'router ${run.gateway}',
          if (compared) 'compared',
        ].join(' · '),
        selected: compared,
        onTap: () => _show(run),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final runs = _store.runs;
    final own = [...runs.where((r) => !r.file)];
    final files = [...runs.where((r) => r.file)];
    return AdaptivePage(
      title: 'Saved runs',
      children: [
        if (runs.isEmpty)
          const AdaptiveSection(
            footer:
                'Check the network while it works and save the run: a later '
                'check on that network says what changed since.',
            children: [AdaptiveTile(title: 'No runs saved yet')],
          ),
        if (own.isNotEmpty)
          AdaptiveSection(
            header: 'On this phone',
            footer:
                'One run per network (its provider and router), '
                '${DoctorBaseline.max} at most: a check compares with its '
                'network’s run.',
            children: [for (final r in own) _tile(r)],
          ),
        if (files.isNotEmpty)
          AdaptiveSection(
            header: 'From a computer',
            children: [for (final r in files) _tile(r)],
          ),
        AdaptiveSection(
          header: 'A run from a computer',
          footer:
              'A file hoplens doctor --save wrote: send it to this phone '
              '(AirDrop, a messenger, a cloud drive) and open it here, or '
              'copy its text and paste it. It is kept with the runs above.',
          children: [
            AdaptiveTile(
              icon: const AdaptiveIcon(
                Icons.folder_open_outlined,
                CupertinoIcons.folder,
              ),
              title: 'Open a file',
              onTap: _opening ? null : () => _open(pickTextFile),
              chevron: false,
            ),
            AdaptiveTile(
              icon: const AdaptiveIcon(
                Icons.content_paste,
                CupertinoIcons.doc_on_clipboard,
              ),
              title: 'Paste a run',
              onTap: _opening ? null : () => _open(clipboardText),
              chevron: false,
            ),
          ],
        ),
      ],
    );
  }
}

/// A saved run as its report: the verdict, the layers and what the device
/// had; to compare a check with, or to forget.
class SavedRunPage extends StatelessWidget {
  const SavedRunPage({
    super.key,
    required this.engine,
    required this.run,
    this.onCompare,
  });

  final NetEngine engine;
  final SavedRun run;

  /// Compares the current check with this run; none without a check.
  final VoidCallback? onCompare;

  @override
  Widget build(BuildContext context) {
    DoctorSaved? saved;
    String? error;
    try {
      saved = engine.doctorOpen(run.json);
    } catch (e) {
      error = errorText(e);
    }
    final r = saved?.report;
    final where = [
      ?saved?.os,
      if (saved?.target case final t?) 'checked $t',
    ].join(', ');
    return AdaptivePage(
      title: savedRunTitle(run),
      children: [
        StatusLine(
          text:
              'Saved ${doctorTime(run.time)}${where.isEmpty ? '' : ' · $where'}',
        ),
        if (error != null) ErrorNotice(error),
        if (r != null) ...[
          VerdictCard(doctorVerdict(r)),
          doctorLayersSection(context, r),
          doctorDeviceSection(
            context,
            r,
            header: run.file ? 'The computer' : 'This device then',
          ),
        ],
        AdaptiveSection(
          children: [
            if (onCompare case final compare?)
              AdaptiveTile(
                icon: const AdaptiveIcon(
                  Icons.compare_arrows,
                  CupertinoIcons.arrow_right_arrow_left,
                ),
                title: 'Compare with this check',
                onTap: () {
                  compare();
                  Navigator.of(context).pop(true);
                },
                chevron: false,
              ),
            AdaptiveTile(
              icon: const AdaptiveIcon(
                Icons.delete_outline,
                CupertinoIcons.delete,
              ),
              title: 'Forget this run',
              onTap: () async {
                await DoctorBaseline.instance.forget(run);
                if (context.mounted) Navigator.of(context).pop();
              },
              chevron: false,
            ),
          ],
        ),
      ],
    );
  }
}
