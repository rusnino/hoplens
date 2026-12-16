import 'dart:io';

import 'package:cupertino_ui/cupertino_ui.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';
import 'package:path_provider/path_provider.dart';

import 'history/history_store.dart';
import 'home/home_screen.dart';
import 'net/net_engine.dart';
import 'ui/adaptive.dart' show PointerSpot;
import 'src/rust/frb_generated.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  await RustLib.init();
  await _openHistory();
  // Android: draw behind transparent system bars (required from targetSdk 35);
  // widgets take the insets from MediaQuery.
  SystemChrome.setEnabledSystemUIMode(SystemUiMode.edgeToEdge);
  runApp(const HopLensApp(engine: RustNetEngine()));
}

/// Results are kept in the app's own folder, out of backups: Android's
/// backup is off for the app (AndroidManifest.xml), iOS is told per folder
/// (AppDelegate.swift).
Future<void> _openHistory() async {
  try {
    final support = await getApplicationSupportDirectory();
    final dir = Directory('${support.path}/history');
    HistoryStore.instance.open(dir);
    await const MethodChannel('hoplens/files')
        .invokeMethod<void>('excludeFromBackup', dir.path);
  } on MissingPluginException {
    // Android: nothing to do.
  } on Object {
    // History stays in memory for this run rather than stopping the app.
  }
}

class HopLensApp extends StatefulWidget {
  const HopLensApp({
    super.key,
    required this.engine,
    this.themeMode = ThemeMode.system,
    this.platform,
    this.home,
  });

  final NetEngine engine;
  final ThemeMode themeMode;

  /// Overrides the platform look (tests and screenshots render both).
  final TargetPlatform? platform;

  /// Overrides the start screen (used for screenshots).
  final Widget? home;

  @override
  State<HopLensApp> createState() => _HopLensAppState();
}

class _HopLensAppState extends State<HopLensApp> {
  /// The open section, for Android's rail beside the app and the app.
  final _tabs = ShellTabs();

  @override
  void dispose() {
    _tabs.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final shell = widget.home == null;
    return ShellScope(
      tabs: _tabs,
      child: MaterialApp(
        title: 'HopLens',
        debugShowCheckedModeBanner: false,
        themeMode: widget.themeMode,
        theme: _theme(Brightness.light),
        darkTheme: _theme(Brightness.dark),
        home: widget.home ?? HomeShell(engine: widget.engine),
        // Android tablets: the rail beside every page of the app.
        navigatorKey: shell ? _tabs.navigator : null,
        navigatorObservers: shell
            ? [_tabs.modals]
            : const <NavigatorObserver>[],
        builder: (context, child) => Listener(
          // Where a popover opens on an iPad (PointerSpot).
          behavior: HitTestBehavior.translucent,
          onPointerDown: (e) => PointerSpot.down(e.position),
          child: shell ? AppFrame(child: child!) : child!,
        ),
      ),
    );
  }

  ThemeData _theme(Brightness brightness) => ThemeData(
    colorSchemeSeed: Colors.teal,
    brightness: brightness,
    platform: widget.platform,
    // Android 14+: predictive back previews the previous page during the
    // back gesture; iOS keeps the Cupertino slide with edge swipe-back.
    pageTransitionsTheme: const PageTransitionsTheme(
      builders: {
        TargetPlatform.android: PredictiveBackPageTransitionsBuilder(),
        TargetPlatform.iOS: CupertinoPageTransitionsBuilder(),
      },
    ),
    // iOS: system colours and controls, tinted with the brand teal.
    cupertinoOverrideTheme: const CupertinoThemeData(
      primaryColor: CupertinoDynamicColor.withBrightness(
        color: Color(0xFF00796B),
        darkColor: Color(0xFF4DB6AC),
      ),
    ),
  );
}
