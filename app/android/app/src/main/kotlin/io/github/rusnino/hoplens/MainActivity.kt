package io.github.rusnino.hoplens

import android.content.Intent
import android.net.ConnectivityManager
import android.os.Build
import android.view.WindowManager
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel

class MainActivity : FlutterActivity() {
    private var notices: MeasurementNotices? = null

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        // The TLS check asks this phone's trust store too (PlatformTrust.kt).
        PlatformTrust.start(this)
        // Notifications when a measurement ends in the background
        // (lib/ui/notify.dart).
        notices = MeasurementNotices(
            this,
            MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "hoplens/notify"),
        )
        // The system and phone a bug report comes from, filled into the
        // GitHub form the user reviews (lib/about/report_problem.dart).
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "hoplens/app")
            .setMethodCallHandler { call, result ->
                if (call.method != "device") {
                    result.notImplemented()
                    return@setMethodCallHandler
                }
                val maker = Build.MANUFACTURER.orEmpty()
                val model = Build.MODEL.orEmpty()
                result.success(
                    mapOf(
                        "system" to "Android ${Build.VERSION.RELEASE} (API ${Build.VERSION.SDK_INT})",
                        "model" to if (model.startsWith(maker, ignoreCase = true)) model else "$maker $model",
                    ),
                )
            }
        // Keeps the screen on while Ping, Path monitor or Bandwidth run
        // (lib/ui/keep_awake.dart): a window flag, no permission needed.
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "hoplens/screen")
            .setMethodCallHandler { call, result ->
                val flag = WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON
                when (call.method) {
                    "keepOn" -> {
                        if (call.arguments == true) window.addFlags(flag) else window.clearFlags(flag)
                        result.success(null)
                    }
                    "isKeptOn" -> result.success((window.attributes.flags and flag) != 0)
                    else -> result.notImplemented()
                }
            }
        // The DNS servers of the active network, for lookups on networks that
        // block public resolvers (lib/lookup). Needs ACCESS_NETWORK_STATE.
        MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "hoplens/net")
            .setMethodCallHandler { call, result ->
                when (call.method) {
                    "dnsServers" -> {
                        val cm = getSystemService(ConnectivityManager::class.java)
                        val props = cm?.activeNetwork?.let { cm.getLinkProperties(it) }
                        result.success(
                            props?.dnsServers?.mapNotNull { it.hostAddress?.substringBefore('%') }
                                ?: emptyList<String>(),
                        )
                    }
                    // Servers announcing themselves over DNS-SD (xfr's
                    // _xfr._tcp), for Bandwidth › Servers nearby.
                    "browse" -> {
                        val types = call.argument<List<String>>("types")
                            ?: listOfNotNull(call.argument<String>("type"))
                        val timeoutMs = (call.argument<Int>("timeoutMs") ?: 4000).toLong()
                        NearbyBrowser(this, types, timeoutMs) { found ->
                            result.success(found)
                        }.start()
                    }
                    else -> result.notImplemented()
                }
            }
    }

    // A tapped notification brings the running app back (singleTop).
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        notices?.opened(intent)
    }

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray,
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        notices?.permissionResult(requestCode, grantResults)
    }
}
