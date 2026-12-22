import Flutter
import Network
import UIKit
import UniformTypeIdentifiers
import UserNotifications

@main
@objc class AppDelegate: FlutterAppDelegate, FlutterImplicitEngineDelegate {
  // The keyboard's ⌘R and Esc as UIKit key commands, so that iPadOS lists
  // them (the menu bar since iPadOS 26, the overlay shown while ⌘ is held
  // before it), named after the page in front's action that Dart reports
  // (lib/ui/adaptive.dart, _PrimaryKeys): "Check again", "Stop". Disabled
  // when nothing applies, so the key goes on to Flutter as before.
  private var keys: FlutterMethodChannel?
  private var runTitle: String?
  private var stopTitle: String?

  override func application(
    _ application: UIApplication,
    didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]?
  ) -> Bool {
    // Taps on notifications of ended measurements (lib/ui/notify.dart).
    UNUserNotificationCenter.current().delegate = MeasurementNotices.shared
    BackgroundWork.observe()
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
      // A text file the user picks in Files (a run `hoplens doctor --save`
      // wrote on a computer, lib/doctor): a copy for the app, no access to
      // anything else.
      if call.method == "openText" {
        TextFilePicker.shared.open(result)
        return
      }
      // A file another app opened in HopLens (OpenedFiles), when Dart
      // takes it.
      if call.method == "takeOpened" {
        result(OpenedFiles.shared.take())
        return
      }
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
    // "Open in HopLens" (Info.plist's document type for JSON): the scene's
    // opened files through Flutter's scene life cycle, told on this channel.
    OpenedFiles.shared.channel = files
    engineBridge.pluginRegistry.registrar(forPlugin: "HopLensOpenedFiles")?
      .addSceneDelegate(OpenedFiles.shared)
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
    let keys = FlutterMethodChannel(
      name: "hoplens/keys",
      binaryMessenger: engineBridge.applicationRegistrar.messenger()
    )
    keys.setMethodCallHandler { [weak self] call, result in
      guard call.method == "front", let self else {
        result(FlutterMethodNotImplemented)
        return
      }
      let front = call.arguments as? [String: Any]
      self.runTitle = front?["run"] as? String
      self.stopTitle = front?["stop"] as? String
      UIMenuSystem.main.setNeedsRevalidate()
      result(nil)
    }
    self.keys = keys
    // Notifications when a measurement ends in the background, and the time
    // iOS gives an app to finish what the user started (lib/ui/notify.dart).
    let notify = FlutterMethodChannel(
      name: "hoplens/notify",
      binaryMessenger: engineBridge.applicationRegistrar.messenger()
    )
    MeasurementNotices.shared.attach(notify)
    // The system and phone a bug report comes from, filled into the GitHub
    // form the user reviews (lib/about/report_problem.dart).
    let app = FlutterMethodChannel(
      name: "hoplens/app",
      binaryMessenger: engineBridge.applicationRegistrar.messenger()
    )
    app.setMethodCallHandler { call, result in
      guard call.method == "device" else {
        result(FlutterMethodNotImplemented)
        return
      }
      let device = UIDevice.current
      result([
        "system": "\(device.systemName) \(device.systemVersion)",
        "model": modelIdentifier(),
      ])
    }
    // The DNS servers iOS uses now, for lookups on networks that block
    // public resolvers (lib/lookup).
    let net = FlutterMethodChannel(
      name: "hoplens/net",
      binaryMessenger: engineBridge.applicationRegistrar.messenger()
    )
    net.setMethodCallHandler { call, result in
      switch call.method {
      case "dnsServers":
        result(systemDnsServers())
      case "proxy":
        // The proxy settings of the current network, for the Network
        // doctor's facts: worded as `hoplens doctor` words macOS's.
        result(systemProxy())
      case "browse":
        // Servers announcing themselves over DNS-SD (xfr's _xfr._tcp), for
        // Bandwidth › Servers nearby.
        // Also the LAN scan's device names (_airplay._tcp, _ipp._tcp…). Each
        // type must be declared in Info.plist (NSBonjourServices).
        let args = call.arguments as? [String: Any]
        let types = args?["types"] as? [String] ?? [args?["type"] as? String ?? "_xfr._tcp"]
        let ms = args?["timeoutMs"] as? Int ?? 4000
        NearbyBrowser.run(types: types, timeout: Double(ms) / 1000) { found, error in
          if let error {
            result(FlutterError(code: "browse", message: error, details: nil))
          } else {
            result(found)
          }
        }
      default:
        result(FlutterMethodNotImplemented)
      }
    }
  }

  override func buildMenu(with builder: UIMenuBuilder) {
    super.buildMenu(with: builder)
    guard builder.system == .main else { return }
    let run = UIKeyCommand(
      title: "Run", action: #selector(runFront), input: "r", modifierFlags: .command)
    let stop = UIKeyCommand(
      title: "Stop", action: #selector(stopFront), input: UIKeyCommand.inputEscape,
      modifierFlags: [])
    builder.insertSibling(
      UIMenu(
        title: "Measurement",
        identifier: UIMenu.Identifier("io.github.rusnino.hoplens.measurement"),
        children: [run, stop]),
      afterMenu: .view)
  }

  override func validate(_ command: UICommand) {
    super.validate(command)
    switch command.action {
    case #selector(runFront): command.title = runTitle ?? "Run"
    case #selector(stopFront): command.title = stopTitle ?? "Stop"
    default: break
    }
  }

  override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
    switch action {
    case #selector(runFront): return runTitle != nil
    case #selector(stopFront): return stopTitle != nil
    default: return super.canPerformAction(action, withSender: sender)
    }
  }

  @objc private func runFront() { keys?.invokeMethod("run", arguments: nil) }

  @objc private func stopFront() { keys?.invokeMethod("stop", arguments: nil) }
}

/// "Open in HopLens": a JSON file another app hands over (AirDrop, Files, a
/// messenger — a run `hoplens doctor --save` wrote), read once and kept for
/// Dart as {"text": …} or {"error": …}; Dart is told it came ("opened") and
/// takes it ("takeOpened"). Info.plist declares the type, without opening in
/// place, so iOS hands a copy in the app's Inbox, removed once read.
final class OpenedFiles: NSObject, FlutterSceneLifeCycleDelegate {
  static let shared = OpenedFiles()
  private static let maxBytes = 256 * 1024
  var channel: FlutterMethodChannel?
  private var pending: [String: String]?

  // The app started by opening a file.
  @objc(scene:willConnectToSession:options:)
  func scene(
    _ scene: UIScene, willConnectTo session: UISceneSession,
    options connectionOptions: UIScene.ConnectionOptions?
  ) -> Bool {
    guard let contexts = connectionOptions?.urlContexts else { return false }
    return receive(contexts)
  }

  // A file opened while the app runs.
  @objc(scene:openURLContexts:)
  func scene(_ scene: UIScene, openURLContexts contexts: Set<UIOpenURLContext>) -> Bool {
    receive(contexts)
  }

  func take() -> [String: String]? {
    defer { pending = nil }
    return pending
  }

  private func receive(_ contexts: Set<UIOpenURLContext>) -> Bool {
    guard let url = contexts.map(\.url).first(where: \.isFileURL) else { return false }
    let scoped = url.startAccessingSecurityScopedResource()
    defer {
      if scoped { url.stopAccessingSecurityScopedResource() }
      try? FileManager.default.removeItem(at: url)
    }
    do {
      let size = try url.resourceValues(forKeys: [.fileSizeKey]).fileSize ?? 0
      if size > Self.maxBytes {
        pending = ["error": "the file is larger than 256 KB"]
      } else {
        pending = ["text": String(decoding: try Data(contentsOf: url), as: UTF8.self)]
      }
    } catch {
      pending = ["error": error.localizedDescription]
    }
    channel?.invokeMethod("opened", arguments: nil)
    return true
  }
}

/// The system's document picker for one text file, read as UTF-8.
private final class TextFilePicker: NSObject, UIDocumentPickerDelegate {
  static let shared = TextFilePicker()
  private static let maxBytes = 256 * 1024
  private var result: FlutterResult?

  func open(_ result: @escaping FlutterResult) {
    self.result?(nil)
    self.result = result
    let picker = UIDocumentPickerViewController(
      forOpeningContentTypes: [.json, .plainText, .data], asCopy: true)
    picker.delegate = self
    picker.allowsMultipleSelection = false
    guard let top = Self.topViewController() else {
      finish(FlutterError(code: "openText", message: "no window to show the picker", details: nil))
      return
    }
    top.present(picker, animated: true)
  }

  func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
    guard let url = urls.first else { return finish(nil) }
    do {
      let size = try url.resourceValues(forKeys: [.fileSizeKey]).fileSize ?? 0
      if size > Self.maxBytes {
        return finish(
          FlutterError(code: "openText", message: "the file is larger than 256 KB", details: nil))
      }
      let data = try Data(contentsOf: url)
      try? FileManager.default.removeItem(at: url)
      finish(String(decoding: data, as: UTF8.self))
    } catch {
      finish(FlutterError(code: "openText", message: error.localizedDescription, details: nil))
    }
  }

  func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) {
    finish(nil)
  }

  private func finish(_ value: Any?) {
    result?(value)
    result = nil
  }

  private static func topViewController() -> UIViewController? {
    let window = UIApplication.shared.connectedScenes
      .compactMap { $0 as? UIWindowScene }
      .flatMap(\.windows)
      .first { $0.isKeyWindow }
    var top = window?.rootViewController
    while let presented = top?.presentedViewController { top = presented }
    return top
  }
}

/// The enabled proxies of the current network (CFNetwork's view, the one
/// URLSession uses), as "system HTTP proxy host:port" and the like.
private func systemProxy() -> [String] {
  guard let settings = CFNetworkCopySystemProxySettings()?.takeRetainedValue()
    as? [String: Any]
  else { return [] }
  func on(_ key: String) -> Bool { (settings[key] as? NSNumber)?.boolValue ?? false }
  var out: [String] = []
  for (kind, enable, host, port) in [
    ("HTTP", "HTTPEnable", "HTTPProxy", "HTTPPort"),
    ("HTTPS", "HTTPSEnable", "HTTPSProxy", "HTTPSPort"),
    ("SOCKS", "SOCKSEnable", "SOCKSProxy", "SOCKSPort"),
  ] where on(enable) {
    let p = (settings[port] as? NSNumber).map { ":\($0)" } ?? ""
    out.append("system \(kind) proxy \(settings[host] as? String ?? "")\(p)")
  }
  if on("ProxyAutoConfigEnable") {
    out.append(
      "system proxy auto-config (PAC) \(settings["ProxyAutoConfigURLString"] as? String ?? "")")
  }
  if on("ProxyAutoDiscoveryEnable") {
    out.append("system proxy auto-discovery (WPAD)")
  }
  return out
}

/// "iPhone14,2" (an iPhone 13 Pro): the model, not the device's identity.
private func modelIdentifier() -> String {
  if let simulated = ProcessInfo.processInfo.environment["SIMULATOR_MODEL_IDENTIFIER"] {
    return "\(simulated) (Simulator)"
  }
  var info = utsname()
  uname(&info)
  return withUnsafeBytes(of: &info.machine) { raw in
    String(decoding: raw.prefix(while: { $0 != 0 }), as: UTF8.self)
  }
}

/// The DNS servers iOS uses now, from libresolv's res_9_getservers. The
/// library is loaded at run time, so the app needs no extra linking.
private func systemDnsServers() -> [String] {
  guard let lib = dlopen("/usr/lib/libresolv.9.dylib", RTLD_NOW) else { return [] }
  defer { dlclose(lib) }
  typealias Ninit = @convention(c) (UnsafeMutableRawPointer) -> Int32
  typealias GetServers = @convention(c) (UnsafeMutableRawPointer, UnsafeMutableRawPointer, Int32) -> Int32
  typealias Ndestroy = @convention(c) (UnsafeMutableRawPointer) -> Void
  guard let ninitSym = dlsym(lib, "res_9_ninit"),
    let serversSym = dlsym(lib, "res_9_getservers"),
    let destroySym = dlsym(lib, "res_9_ndestroy")
  else { return [] }
  let ninit = unsafeBitCast(ninitSym, to: Ninit.self)
  let getServers = unsafeBitCast(serversSym, to: GetServers.self)
  let ndestroy = unsafeBitCast(destroySym, to: Ndestroy.self)

  // struct __res_9_state is about 550 bytes: leave plenty of room.
  let stateSize = 4096
  let state = UnsafeMutableRawPointer.allocate(byteCount: stateSize, alignment: 16)
  state.initializeMemory(as: UInt8.self, repeating: 0, count: stateSize)
  defer { state.deallocate() }
  guard ninit(state) == 0 else { return [] }
  defer { ndestroy(state) }

  // union res_9_sockaddr_union is 128 bytes.
  let slot = 128
  let capacity = 8
  let buf = UnsafeMutableRawPointer.allocate(byteCount: slot * capacity, alignment: 16)
  buf.initializeMemory(as: UInt8.self, repeating: 0, count: slot * capacity)
  defer { buf.deallocate() }
  let count = min(max(Int(getServers(state, buf, Int32(capacity))), 0), capacity)

  var servers: [String] = []
  for k in 0..<count {
    let sa = buf + k * slot
    // sockaddr: sa_len, sa_family, then the address at offset 4 (IPv4) or 8 (IPv6).
    let family = Int32(sa.load(fromByteOffset: 1, as: UInt8.self))
    let size = Int(INET6_ADDRSTRLEN)
    var text = [CChar](repeating: 0, count: size)
    let offset = family == AF_INET ? 4 : 8
    guard family == AF_INET || family == AF_INET6,
      inet_ntop(family, sa + offset, &text, socklen_t(size)) != nil
    else { continue }
    servers.append(String(cString: text))
  }
  return servers
}

/// Servers of one DNS-SD type (such as `_xfr._tcp`) that announce themselves
/// on the local network, looked for during a timeout (lib/net/nearby.dart).
/// NWBrowser finds the services; a TCP connection over IPv4 to each one
/// gives its address (it opens and closes again at once). The type must be
/// listed under NSBonjourServices in Info.plist.
final class NearbyBrowser {
  /// Browsers still running: nothing else holds them.
  private static var running: [NearbyBrowser] = []

  private let browsers: [(type: String, browser: NWBrowser)]
  private let done: ([[String: Any]], String?) -> Void
  private var connections: [NWConnection] = []
  private var asked: Set<String> = []
  private var found: [String: [String: Any]] = [:]
  private var finished = false
  /// Browsers that failed: when all have, nothing will be found.
  private var failed = 0

  /// kDNSServiceErr_PolicyDenied: the user turned Local Network off.
  private static let policyDenied: Int32 = -65570

  static func run(
    types: [String],
    timeout: TimeInterval,
    done: @escaping ([[String: Any]], String?) -> Void
  ) {
    let b = NearbyBrowser(types: types, done: done)
    running.append(b)
    b.start(timeout: timeout)
  }

  /// One browser per type, with TXT records (Google Cast's name is there).
  private init(types: [String], done: @escaping ([[String: Any]], String?) -> Void) {
    browsers = types.map { type in
      (type: type, browser: NWBrowser(
        for: .bonjourWithTXTRecord(type: type, domain: nil), using: .tcp))
    }
    self.done = done
  }

  private func start(timeout: TimeInterval) {
    for (type, browser) in browsers {
      browser.stateUpdateHandler = { [weak self] state in
        guard let self else { return }
        switch state {
        case .failed(let error):
          // A type iOS refuses (not declared) does not end the others.
          self.failed += 1
          if self.failed == self.browsers.count {
            self.finish(error: error.localizedDescription)
          }
        case .waiting(let error):
          if case .dns(let code) = error, code == NearbyBrowser.policyDenied {
            self.finish(
              error: "Local Network access is off for HopLens, so iOS hides the "
                + "devices on this network. Turn it on in Settings › Privacy & "
                + "Security › Local Network.")
          }
        default:
          break
        }
      }
      browser.browseResultsChangedHandler = { [weak self] results, _ in
        for r in results {
          var txt: [String: String] = [:]
          if case .bonjour(let record) = r.metadata, let fn = record["fn"] {
            txt["fn"] = fn
          }
          self?.resolve(r.endpoint, type: type, txt: txt)
        }
      }
      browser.start(queue: .main)
    }
    DispatchQueue.main.asyncAfter(deadline: .now() + timeout) { [weak self] in
      self?.finish(error: nil)
    }
  }

  private func resolve(_ endpoint: NWEndpoint, type: String, txt: [String: String]) {
    guard case .service(let name, _, _, _) = endpoint else { return }
    let key = "\(endpoint)"
    guard !finished, !asked.contains(key) else { return }
    asked.insert(key)
    let params = NWParameters.tcp
    if let ip = params.defaultProtocolStack.internetProtocol as? NWProtocolIP.Options {
      ip.version = .v4
    }
    let connection = NWConnection(to: endpoint, using: params)
    connections.append(connection)
    connection.stateUpdateHandler = { [weak self, weak connection] state in
      guard let self, let connection else { return }
      switch state {
      case .ready:
        if case .hostPort(let host, let port)? = connection.currentPath?.remoteEndpoint {
          let address: String
          switch host {
          case .ipv4(let a): address = "\(a)"
          case .ipv6(let a): address = "\(a)"
          case .name(let n, _): address = n
          @unknown default: address = "\(host)"
          }
          self.found["\(type)|\(name)|\(address)|\(port.rawValue)"] = [
            "type": type, "name": name, "host": address, "port": Int(port.rawValue),
            "txt": txt,
          ]
        }
        connection.cancel()
      case .failed, .waiting:
        connection.cancel()
      default:
        break
      }
    }
    connection.start(queue: .main)
  }

  private func finish(error: String?) {
    guard !finished else { return }
    finished = true
    browsers.forEach { $0.browser.cancel() }
    connections.forEach { $0.cancel() }
    let list = Array(found.values)
    done(list, list.isEmpty ? error : nil)
    NearbyBrowser.running.removeAll { $0 === self }
  }
}

/// Local notifications when a measurement ends while the app is in the
/// background (lib/ui/notify.dart, docs/running.md): made on the phone, no
/// server, no push service. Also the delegate that hears taps on them.
final class MeasurementNotices: NSObject, UNUserNotificationCenterDelegate {
  static let shared = MeasurementNotices()

  private var channel: FlutterMethodChannel?

  func attach(_ channel: FlutterMethodChannel) {
    self.channel = channel
    channel.setMethodCallHandler { call, result in
      let center = UNUserNotificationCenter.current()
      switch call.method {
      case "permission":
        center.getNotificationSettings { settings in
          let answer: String
          switch settings.authorizationStatus {
          case .notDetermined: answer = "undetermined"
          case .denied: answer = "denied"
          default: answer = "allowed"
          }
          DispatchQueue.main.async { result(answer) }
        }
      case "request":
        center.requestAuthorization(options: [.alert, .sound]) { granted, _ in
          DispatchQueue.main.async { result(granted) }
        }
      case "post":
        let args = call.arguments as? [String: Any]
        let id = args?["id"] as? Int ?? 0
        let content = UNMutableNotificationContent()
        content.title = args?["title"] as? String ?? "HopLens"
        content.body = args?["body"] as? String ?? ""
        content.sound = .default
        content.userInfo = ["hoplens": id]
        // No trigger: shown now. Without permission iOS drops it.
        center.add(
          UNNotificationRequest(identifier: "measurement-\(id)", content: content, trigger: nil)
        )
        result(nil)
      case "measuring":
        BackgroundWork.setMeasuring((call.arguments as? Bool) ?? false)
        result(nil)
      case "openSettings":
        if let url = URL(string: UIApplication.openSettingsURLString) {
          UIApplication.shared.open(url)
        }
        result(nil)
      default:
        result(FlutterMethodNotImplemented)
      }
    }
  }

  func userNotificationCenter(
    _ center: UNUserNotificationCenter,
    didReceive response: UNNotificationResponse,
    withCompletionHandler completionHandler: @escaping () -> Void
  ) {
    if let id = response.notification.request.content.userInfo["hoplens"] as? Int {
      channel?.invokeMethod("tapped", arguments: id)
    }
    completionHandler()
  }

  // Back on screen before iOS showed it: the app's own banner says it.
  func userNotificationCenter(
    _ center: UNUserNotificationCenter,
    willPresent notification: UNNotification,
    withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void
  ) {
    completionHandler([])
  }
}

/// While a measurement runs, leaving the screen asks iOS for the time it
/// gives an app to finish what the user started (about 30 seconds), so a
/// trace or a 10-second bandwidth test can end, and say so, in the
/// background. Ended when nothing runs, the app returns, or iOS calls time.
enum BackgroundWork {
  private static var measuring = false
  private static var task: UIBackgroundTaskIdentifier = .invalid

  static func observe() {
    let center = NotificationCenter.default
    center.addObserver(
      forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main
    ) { _ in
      if measuring { begin() }
    }
    center.addObserver(
      forName: UIApplication.willEnterForegroundNotification, object: nil, queue: .main
    ) { _ in
      end()
    }
  }

  static func setMeasuring(_ on: Bool) {
    measuring = on
    guard !on else { return }
    // A moment for the notification just posted to reach iOS.
    DispatchQueue.main.asyncAfter(deadline: .now() + 2) {
      if !measuring { end() }
    }
  }

  private static func begin() {
    guard task == .invalid else { return }
    task = UIApplication.shared.beginBackgroundTask(withName: "HopLens measurement") {
      end()
    }
  }

  private static func end() {
    guard task != .invalid else { return }
    UIApplication.shared.endBackgroundTask(task)
    task = .invalid
  }
}
