import 'package:cupertino_ui/cupertino_ui.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import 'home/home_screen.dart';
import 'net/net_engine.dart';
import 'src/rust/frb_generated.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  await RustLib.init();
  // Android: draw behind transparent system bars (required from targetSdk 35);
  // widgets take the insets from MediaQuery.
  SystemChrome.setEnabledSystemUIMode(SystemUiMode.edgeToEdge);
  runApp(const HopLensApp(engine: RustNetEngine()));
}

class HopLensApp extends StatelessWidget {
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
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'HopLens',
      debugShowCheckedModeBanner: false,
      themeMode: themeMode,
      theme: _theme(Brightness.light),
      darkTheme: _theme(Brightness.dark),
      home: home ?? HomeShell(engine: engine),
    );
  }

  ThemeData _theme(Brightness brightness) => ThemeData(
    colorSchemeSeed: Colors.teal,
    brightness: brightness,
    platform: platform,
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
