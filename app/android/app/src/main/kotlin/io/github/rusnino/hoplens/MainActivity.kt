package io.github.rusnino.hoplens

import android.view.WindowManager
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel

class MainActivity : FlutterActivity() {
    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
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
    }
}
