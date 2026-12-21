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

    /// The answer waiting for the file the user picks (openText).
    private var picked: MethodChannel.Result? = null

    /// A file another app opened in HopLens ("Open in HopLens": a run
    /// `hoplens doctor --save` wrote), until Dart takes it (takeOpened):
    /// {"text": …} or {"error": …}.
    private var opened: Map<String, String>? = null
    private var files: MethodChannel? = null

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
        // A text file the user picks in the system's file picker (a run
        // `hoplens doctor --save` wrote on a computer, lib/doctor): the
        // Storage Access Framework, so no storage permission. And the file
        // another app opened in HopLens (receive below), when Dart takes it.
        val files = MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "hoplens/files")
        this.files = files
        files.setMethodCallHandler { call, result ->
            when (call.method) {
                "takeOpened" -> {
                    result.success(opened)
                    opened = null
                }
                "openText" -> {
                    picked?.success(null)
                    picked = result
                    val pick = Intent(Intent.ACTION_OPEN_DOCUMENT)
                        .addCategory(Intent.CATEGORY_OPENABLE)
                        .setType("*/*")
                    try {
                        startActivityForResult(pick, OPEN_TEXT)
                    } catch (e: android.content.ActivityNotFoundException) {
                        picked = null
                        result.error("openText", "no file picker on this phone", null)
                    }
                }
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
                    // The proxy this network gives Android's HTTP stack (a
                    // manual or a PAC one), for the Network doctor's facts:
                    // worded as `hoplens doctor` words the desktop's.
                    "proxy" -> {
                        val cm = getSystemService(ConnectivityManager::class.java)
                        val proxy = cm?.activeNetwork?.let { cm.getLinkProperties(it)?.httpProxy }
                            ?: cm?.defaultProxy
                        val out = mutableListOf<String>()
                        if (proxy != null) {
                            val pac = proxy.pacFileUrl
                            if (pac != null && pac != android.net.Uri.EMPTY) {
                                out.add("system proxy auto-config (PAC) $pac")
                            } else if (!proxy.host.isNullOrEmpty()) {
                                out.add("system HTTP proxy ${proxy.host}:${proxy.port}")
                            }
                        }
                        result.success(out)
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
        // Started by "Open in HopLens".
        receive(intent)
    }

    // FlutterActivity is no ComponentActivity, so no Activity Result API.
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode != OPEN_TEXT) return
        val result = picked ?: return
        picked = null
        val uri = data?.data
        if (resultCode != RESULT_OK || uri == null) {
            result.success(null)
            return
        }
        readText(uri) { text, error ->
            if (error != null) result.error("openText", error, null) else result.success(text)
        }
    }

    /** At most 256 KB of text from [uri], read off the main thread. */
    private fun readText(uri: android.net.Uri, done: (String?, String?) -> Unit) {
        Thread {
            val (text, error) = try {
                // One byte past the limit tells "too big" from "just fits".
                val bytes = contentResolver.openInputStream(uri)?.use { it.readNBytesCompat(MAX_TEXT + 1) }
                when {
                    bytes == null -> null to "the file cannot be read"
                    bytes.size > MAX_TEXT -> null to "the file is larger than 256 KB"
                    else -> String(bytes, Charsets.UTF_8) to null
                }
            } catch (e: Exception) {
                null to (e.message ?: "the file cannot be read")
            }
            runOnUiThread { done(text, error) }
        }.start()
    }

    /**
     * "Open in HopLens" (the manifest's VIEW and SEND filters for JSON): the
     * file another app hands over, kept for Dart, which is told it came.
     */
    private fun receive(intent: Intent?) {
        // Reopened from Recents: the file was taken already, and its access
        // has ended with the app's process.
        if (intent == null || (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0) return
        val uri = when (intent.action) {
            Intent.ACTION_VIEW -> intent.data
            Intent.ACTION_SEND -> streamOf(intent)
            else -> null
        } ?: return
        // Handled once, not again if the activity is made anew.
        setIntent(Intent(this, MainActivity::class.java))
        readText(uri) { text, error ->
            opened = if (text != null) mapOf("text" to text) else mapOf("error" to (error ?: "the file cannot be read"))
            files?.invokeMethod("opened", null)
        }
    }

    // A tapped notification, or a file opened in HopLens, brings the running
    // app back (singleTop).
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        notices?.opened(intent)
        receive(intent)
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

private const val OPEN_TEXT = 4711
private const val MAX_TEXT = 256 * 1024

/** Up to [max] bytes (InputStream.readNBytes needs API 33). */
private fun java.io.InputStream.readNBytesCompat(max: Int): ByteArray {
    val out = java.io.ByteArrayOutputStream()
    val buf = ByteArray(8192)
    while (out.size() < max) {
        val n = read(buf, 0, minOf(buf.size, max - out.size()))
        if (n < 0) break
        out.write(buf, 0, n)
    }
    return out.toByteArray()
}

/** The file of a SEND intent (getParcelableExtra(String, Class) needs API 33). */
@Suppress("DEPRECATION")
private fun streamOf(intent: Intent): android.net.Uri? =
    if (Build.VERSION.SDK_INT >= 33) {
        intent.getParcelableExtra(Intent.EXTRA_STREAM, android.net.Uri::class.java)
    } else {
        intent.getParcelableExtra(Intent.EXTRA_STREAM)
    }
