import Flutter
import UIKit

@main
@objc class AppDelegate: FlutterAppDelegate, FlutterImplicitEngineDelegate {
  override func application(
    _ application: UIApplication,
    didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]?
  ) -> Bool {
    return super.application(application, didFinishLaunchingWithOptions: launchOptions)
  }

  func didInitializeImplicitFlutterEngine(_ engineBridge: FlutterImplicitEngineBridge) {
    GeneratedPluginRegistrant.register(with: engineBridge.pluginRegistry)
    // Keeps the screen on while Ping, Path monitor or Bandwidth run
    // (lib/ui/keep_awake.dart): the idle timer, no permission needed.
    let screen = FlutterMethodChannel(
      name: "hoplens/screen",
      binaryMessenger: engineBridge.applicationRegistrar.messenger()
    )
    // Keeps the history folder out of iCloud and computer backups
    // (lib/main.dart, docs/privacy.md).
    let files = FlutterMethodChannel(
      name: "hoplens/files",
      binaryMessenger: engineBridge.applicationRegistrar.messenger()
    )
    files.setMethodCallHandler { call, result in
      guard call.method == "excludeFromBackup", let path = call.arguments as? String else {
        result(FlutterMethodNotImplemented)
        return
      }
      var url = URL(fileURLWithPath: path)
      var values = URLResourceValues()
      values.isExcludedFromBackup = true
      do {
        try url.setResourceValues(values)
        result(nil)
      } catch {
        result(FlutterError(code: "backup", message: error.localizedDescription, details: nil))
      }
    }
    screen.setMethodCallHandler { call, result in
      switch call.method {
      case "keepOn":
        UIApplication.shared.isIdleTimerDisabled = (call.arguments as? Bool) ?? false
        result(nil)
      case "isKeptOn":
        result(UIApplication.shared.isIdleTimerDisabled)
      default:
        result(FlutterMethodNotImplemented)
      }
    }
  }
}
