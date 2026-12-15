import Flutter
import Network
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
      case "browse":
        // Servers announcing themselves over DNS-SD (xfr's _xfr._tcp), for
        // Bandwidth › Servers nearby.
        let args = call.arguments as? [String: Any]
        let type = args?["type"] as? String ?? "_xfr._tcp"
        let ms = args?["timeoutMs"] as? Int ?? 4000
        NearbyBrowser.run(type: type, timeout: Double(ms) / 1000) { found, error in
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

  private let browser: NWBrowser
  private let done: ([[String: Any]], String?) -> Void
  private var connections: [NWConnection] = []
  private var asked: Set<String> = []
  private var found: [String: [String: Any]] = [:]
  private var finished = false

  /// kDNSServiceErr_PolicyDenied: the user turned Local Network off.
  private static let policyDenied: Int32 = -65570

  static func run(
    type: String,
    timeout: TimeInterval,
    done: @escaping ([[String: Any]], String?) -> Void
  ) {
    let b = NearbyBrowser(type: type, done: done)
    running.append(b)
    b.start(timeout: timeout)
  }

  private init(type: String, done: @escaping ([[String: Any]], String?) -> Void) {
    browser = NWBrowser(for: .bonjour(type: type, domain: nil), using: .tcp)
    self.done = done
  }

  private func start(timeout: TimeInterval) {
    browser.stateUpdateHandler = { [weak self] state in
      switch state {
      case .failed(let error):
        self?.finish(error: error.localizedDescription)
      case .waiting(let error):
        if case .dns(let code) = error, code == NearbyBrowser.policyDenied {
          self?.finish(
            error: "Local Network access is off for HopLens, so iOS hides the "
              + "servers on this network. Turn it on in Settings › Privacy & "
              + "Security › Local Network.")
        }
      default:
        break
      }
    }
    browser.browseResultsChangedHandler = { [weak self] results, _ in
      for r in results { self?.resolve(r.endpoint) }
    }
    browser.start(queue: .main)
    DispatchQueue.main.asyncAfter(deadline: .now() + timeout) { [weak self] in
      self?.finish(error: nil)
    }
  }

  private func resolve(_ endpoint: NWEndpoint) {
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
          self.found["\(name)|\(address)|\(port.rawValue)"] = [
            "name": name, "host": address, "port": Int(port.rawValue),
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
    browser.cancel()
    connections.forEach { $0.cancel() }
    let list = Array(found.values)
    done(list, list.isEmpty ? error : nil)
    NearbyBrowser.running.removeAll { $0 === self }
  }
}
