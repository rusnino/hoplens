package io.github.rusnino.hoplens

import android.content.Context
import android.util.Log

/**
 * Hands the JVM and the application context to rustls-platform-verifier in
 * the Rust library (app/rust/src/device_trust.rs), so the TLS check can ask
 * Android's own trust manager — the CAs the system ships and the ones the
 * user or a device manager installed — as well as Mozilla's roots
 * (docs/tls.md#in-the-app). The library is the one Dart opens later; loading
 * it here first runs nothing else.
 */
object PlatformTrust {
    @Volatile
    private var ready = false

    @JvmStatic
    private external fun init(context: Context): Boolean

    /** Once per process; a failure only leaves the check to its own roots. */
    fun start(context: Context) {
        if (ready) return
        ready = try {
            System.loadLibrary("hoplens_bridge")
            init(context.applicationContext)
        } catch (e: Throwable) {
            Log.w("HopLens", "the TLS check cannot use this phone's trust store", e)
            false
        }
    }
}
