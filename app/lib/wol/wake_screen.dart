import 'dart:async';

import 'package:clock/clock.dart';
import 'package:cupertino_ui/cupertino_ui.dart'
    show CupertinoColors, CupertinoIcons;
import 'package:material_ui/material_ui.dart';

import '../net/local_network.dart';
import '../net/net_engine.dart';
import '../net/path_verdict.dart';
import '../ui/adaptive.dart';
import '../ui/verdict_card.dart';
import 'wake_devices.dart';

/// Wake-on-LAN: the magic packet for a computer's MAC address, sent to the
/// broadcast address of the network the phone is on (or to an address the
/// user gives, such as a router that forwards it). With the computer's
/// address, it then pings it until it answers. The Rust core sends the
/// packet (`hoplens_scan::wake`). Not on iOS, which lets apps broadcast only
/// with Apple's multicast entitlement (docs/scanning.md#wake-on-lan).
class WakeOnLanScreen extends StatefulWidget {
  const WakeOnLanScreen({super.key, required this.engine});

  final NetEngine engine;

  /// How long to wait for the computer to answer ping after the packet.
  static const waitFor = Duration(minutes: 2);

  /// Between two pings while waiting.
  static const every = Duration(seconds: 2);

  @override
  State<WakeOnLanScreen> createState() => _WakeOnLanScreenState();
}

class _WakeOnLanScreenState extends State<WakeOnLanScreen> {
  final _mac = TextEditingController();
  final _host = TextEditingController();
  final _sendTo = TextEditingController();
  int _port = 9;

  final _devices = WakeDevices.instance;

  bool _busy = false;
  bool _waiting = false;
  String? _error;
  String? _status;
  PathVerdict? _verdict;
  int _run = 0;

  @override
  void initState() {
    super.initState();
    _devices.addListener(_changed);
    _mac.addListener(_changed);
    _devices.load();
  }

  void _changed() => setState(() {});

  @override
  void dispose() {
    _run++;
    _devices.removeListener(_changed);
    _mac.removeListener(_changed);
    _mac.dispose();
    _host.dispose();
    _sendTo.dispose();
    super.dispose();
  }

  String? _normalMac() {
    try {
      return widget.engine.normalizeMac(_mac.text);
    } catch (e) {
      return null;
    }
  }

  void _fill(WakeDevice d) {
    _mac.text = d.mac;
    _host.text = d.host;
    _sendTo.text = d.sendTo;
    setState(() => _port = d.port);
  }

  Future<void> _wake() async {
    FocusManager.instance.primaryFocus?.unfocus();
    final run = ++_run;
    final host = _host.text.trim();
    final sendTo = _sendTo.text.trim();
    setState(() {
      _busy = true;
      _error = null;
      _verdict = null;
      _status = 'Sending the magic packet…';
    });
    final WakeResult sent;
    try {
      sent = await widget.engine.wakeOnLan(
        _mac.text,
        to: sendTo.isEmpty ? null : sendTo,
        port: _port,
      );
    } catch (e) {
      if (!mounted || run != _run) return;
      setState(() {
        _busy = false;
        _status = null;
        _error = errorText(e);
      });
      return;
    }
    if (!mounted || run != _run) return;
    final where = _sentText(sent.sentTo);
    if (host.isEmpty) {
      setState(() {
        _busy = false;
        _status = 'Sent to $where';
        _verdict = const PathVerdict(
          severity: Severity.info,
          headline: 'Magic packet sent',
          detail:
              'Whether the computer woke cannot be told from here: give its '
              'address to wait until it answers ping.',
        );
      });
      return;
    }
    await _waitFor(run, host, where);
  }

  /// Pings [host] every [WakeOnLanScreen.every] until it answers or
  /// [WakeOnLanScreen.waitFor] passes.
  Future<void> _waitFor(int run, String host, String where) async {
    final String ip;
    try {
      ip = await widget.engine.resolve(host);
    } catch (e) {
      if (!mounted || run != _run) return;
      setState(() {
        _busy = false;
        _status = 'Sent to $where';
        _error = errorText(e);
      });
      return;
    }
    final start = clock.now();
    var seq = 0;
    _waiting = true;
    while (mounted && run == _run) {
      final waited = clock.now().difference(start);
      if (waited >= WakeOnLanScreen.waitFor) break;
      setState(
        () => _status =
            'Sent to $where. Waiting for $host to answer… ${waited.inSeconds} s',
      );
      ProbeResult? r;
      try {
        r = await widget.engine.ping(ip, seq: ++seq);
      } catch (_) {
        r = null;
      }
      if (!mounted || run != _run) return;
      if (r?.kind == ProbeKind.echoReply) {
        final s = clock.now().difference(start).inSeconds;
        setState(() {
          _busy = false;
          _waiting = false;
          _status = 'Sent to $where';
          _verdict = PathVerdict(
            severity: Severity.good,
            headline: '$host is awake',
            detail: s < 3
                ? 'It answered at once: it may not have been asleep.'
                : 'It answered ping after $s s.',
          );
        });
        return;
      }
      await Future<void>.delayed(WakeOnLanScreen.every);
    }
    if (!mounted || run != _run) return;
    setState(() {
      _busy = false;
      _waiting = false;
      _status = 'Sent to $where';
      _verdict = PathVerdict(
        severity: Severity.warning,
        headline:
            'No answer from $host in '
            '${WakeOnLanScreen.waitFor.inMinutes} minutes',
        detail:
            'Wake-on-LAN must be on in its firmware (BIOS/UEFI) and its '
            'network adapter, it usually works over Ethernet only, and a '
            'firewall may keep it from answering ping though it woke.',
      );
    });
  }

  void _stop() {
    _run++;
    setState(() {
      _busy = false;
      _waiting = false;
      _status = 'Stopped waiting';
    });
  }

  static const _howItWakes =
      'The computer wakes when its network adapter sees the packet with its '
      'MAC address. Turn Wake-on-LAN on in its firmware (BIOS/UEFI) and in '
      'its adapter’s settings; most computers wake only over Ethernet, from '
      'sleep or from a shutdown that keeps the adapter powered.';

  static String _sentText(List<String> to) => switch (to.length) {
    0 => 'nowhere',
    1 => to.single,
    _ => '${to.take(to.length - 1).join(', ')} and ${to.last}',
  };

  Future<void> _save() async {
    final mac = _normalMac();
    if (mac == null) return;
    final known = _devices.byMac(mac);
    final name = await showTextPrompt(
      context,
      title: known == null ? 'Save device' : 'Rename device',
      message: mac,
      initial: known?.name ?? '',
      placeholder: 'Office PC',
      maxLength: WakeDevices.maxName,
    );
    if (name == null || name.trim().isEmpty) return;
    await _devices.save(
      WakeDevice(
        name: name,
        mac: mac,
        host: _host.text,
        sendTo: _sendTo.text,
        port: _port,
      ),
    );
  }

  void _deviceActions(BuildContext context, WakeDevice d) {
    showActionSheet(
      context,
      title: d.name,
      message: d.mac,
      actions: [
        SheetAction(
          label: 'Wake',
          icon: Icons.power_settings_new,
          cupertinoIcon: CupertinoIcons.power,
          onPressed: () {
            _fill(d);
            _wake();
          },
        ),
        SheetAction(
          label: 'Edit',
          icon: Icons.edit_outlined,
          cupertinoIcon: CupertinoIcons.pencil,
          onPressed: () => _fill(d),
        ),
        SheetAction(
          label: 'Remove',
          icon: Icons.delete_outline,
          cupertinoIcon: CupertinoIcons.delete,
          onPressed: () => _devices.remove(d.mac),
        ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final mac = _normalMac();
    return AdaptivePage(
      title: 'Wake-on-LAN',
      actions: [
        AdaptiveAction(
          label: mac != null && _devices.byMac(mac) != null
              ? 'Update device'
              : 'Save device',
          icon: Icons.bookmark_add_outlined,
          cupertinoIcon: CupertinoIcons.bookmark,
          onPressed: mac == null || _busy ? null : _save,
        ),
      ],
      primary: _waiting
          ? PrimaryAction(
              label: 'Stop',
              icon: Icons.stop,
              cupertinoIcon: CupertinoIcons.stop_fill,
              onPressed: _stop,
              stop: true,
            )
          : PrimaryAction(
              label: 'Wake',
              icon: Icons.power_settings_new,
              cupertinoIcon: CupertinoIcons.power,
              onPressed: _busy || _mac.text.trim().isEmpty ? null : _wake,
            ),
      children: [
        AdaptiveTextField(
          controller: _mac,
          label: 'MAC address',
          hint: '00:1a:2b:3c:4d:5e',
          enabled: !_busy,
          keyboardType: TextInputType.visiblePassword,
          textInputAction: TextInputAction.next,
          onSubmitted: (_) => setState(() {}),
        ),
        const SizedBox(height: 12),
        AdaptiveTextField(
          controller: _host,
          label: 'Its address (optional)',
          hint: '192.168.1.20 or office-pc.lan',
          helper: 'To wait until it answers ping',
          enabled: !_busy,
          keyboardType: TextInputType.url,
          textInputAction: TextInputAction.go,
          onSubmitted: (_) =>
              _busy || _mac.text.trim().isEmpty ? null : _wake(),
        ),
        const SizedBox(height: 12),
        AdaptiveSegmented<int>(
          title: 'UDP port',
          segments: const {9: '9 (discard)', 7: '7 (echo)'},
          selected: _port,
          onChanged: _busy ? null : (p) => setState(() => _port = p),
        ),
        const SizedBox(height: 12),
        AdaptiveTextField(
          controller: _sendTo,
          label: 'Send to (optional)',
          hint: 'router.example.net',
          helper:
              'Empty: this network’s broadcast. From outside: a router that '
              'forwards this port to its network.',
          enabled: !_busy,
          keyboardType: TextInputType.url,
          textInputAction: TextInputAction.done,
        ),
        const SizedBox(height: 12),
        if (_status != null) StatusLine(text: _status!, busy: _busy),
        if (_error != null) ErrorNotice(_error!),
        if (_verdict != null) VerdictCard(_verdict!),
        if (_devices.devices.isNotEmpty)
          AdaptiveSection(
            header: 'Devices',
            footer: _howItWakes,
            children: [
              for (final d in _devices.devices)
                AdaptiveTile(
                  icon: const AdaptiveIcon(
                    Icons.computer,
                    CupertinoIcons.desktopcomputer,
                  ),
                  title: d.name,
                  subtitle: [d.mac, if (d.host.isNotEmpty) d.host].join(' · '),
                  onTap: _busy ? null : () => _deviceActions(context, d),
                ),
            ],
          ),
        if (_devices.devices.isEmpty)
          Padding(
            padding: const EdgeInsets.fromLTRB(4, 0, 4, 16),
            child: Text(
              _howItWakes,
              style: Theme.of(context).textTheme.bodySmall?.copyWith(
                color: isApple(context)
                    ? CupertinoColors.secondaryLabel.resolveFrom(context)
                    : Theme.of(context).colorScheme.onSurfaceVariant,
              ),
            ),
          ),
      ],
    );
  }
}
