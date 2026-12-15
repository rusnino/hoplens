import 'package:cupertino_ui/cupertino_ui.dart';
import 'package:material_ui/material_ui.dart';

import '../ui/adaptive.dart';
import '../ui/notify.dart';

/// About › Notifications: whether HopLens may say that a measurement ended
/// while it was in the background, and where to change it. Hidden where
/// the platform has no answer (widget tests without a platform side).
class NotificationsSection extends StatefulWidget {
  const NotificationsSection({super.key});

  @override
  State<NotificationsSection> createState() => _NotificationsSectionState();
}

class _NotificationsSectionState extends State<NotificationsSection> {
  NotifyPermission? _permission;
  late final AppLifecycleListener _lifecycle;

  @override
  void initState() {
    super.initState();
    // Back from the system settings: show what was chosen there.
    _lifecycle = AppLifecycleListener(onResume: _load);
    _load();
  }

  @override
  void dispose() {
    _lifecycle.dispose();
    super.dispose();
  }

  Future<void> _load() async {
    final p = await MeasurementNotices.permission();
    if (mounted) setState(() => _permission = p);
  }

  Future<void> _tap() async {
    if (_permission == NotifyPermission.undetermined) {
      await MeasurementNotices.request();
      await _load();
    } else {
      await MeasurementNotices.openSettings();
    }
  }

  @override
  Widget build(BuildContext context) {
    final p = _permission;
    if (p == null) return const SizedBox.shrink();
    return AdaptiveSection(
      footer:
          'Notifications are made on this phone, only when a measurement '
          'ends while HopLens is in the background. Nothing is sent anywhere.',
      children: [
        AdaptiveTile(
          icon: const AdaptiveIcon(
            Icons.notifications_outlined,
            CupertinoIcons.bell,
          ),
          title: 'When a measurement ends',
          subtitle: switch (p) {
            NotifyPermission.allowed => 'Notify · change in Settings',
            NotifyPermission.undetermined => 'Off · tap to allow',
            NotifyPermission.denied => 'Off · turn on in Settings',
          },
          onTap: _tap,
        ),
      ],
    );
  }
}
