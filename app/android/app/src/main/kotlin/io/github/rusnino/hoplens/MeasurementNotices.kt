package io.github.rusnino.hoplens

import android.app.Activity
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import io.flutter.plugin.common.MethodChannel

/**
 * Local notifications when a measurement ends while the app is in the
 * background (lib/ui/notify.dart, docs/running.md). Made on the phone: no
 * server, no push service. Android 13+ asks for POST_NOTIFICATIONS once,
 * after the app's own explanation; older versions allow them by default.
 */
class MeasurementNotices(
    private val activity: Activity,
    private val channel: MethodChannel,
) {
    private var pending: MethodChannel.Result? = null
    private val prefs = activity.getSharedPreferences("hoplens.notify", Context.MODE_PRIVATE)
    private val manager: NotificationManager? =
        activity.getSystemService(NotificationManager::class.java)

    init {
        channel.setMethodCallHandler { call, result ->
            when (call.method) {
                "permission" -> result.success(permission())
                "request" -> request(result)
                "post" -> {
                    post(
                        call.argument<Int>("id") ?: 0,
                        call.argument<String>("title") ?: "HopLens",
                        call.argument<String>("body") ?: "",
                    )
                    result.success(null)
                }
                // iOS only: background time for a running measurement.
                "measuring" -> result.success(null)
                "openSettings" -> {
                    openSettings()
                    result.success(null)
                }
                else -> result.notImplemented()
            }
        }
    }

    private fun permission(): String = when {
        manager?.areNotificationsEnabled() == true -> "allowed"
        Build.VERSION.SDK_INT >= 33 && !prefs.getBoolean(ASKED, false) -> "undetermined"
        else -> "denied"
    }

    private fun request(result: MethodChannel.Result) {
        if (Build.VERSION.SDK_INT < 33 ||
            activity.checkSelfPermission(PERMISSION) == PackageManager.PERMISSION_GRANTED
        ) {
            result.success(manager?.areNotificationsEnabled() == true)
            return
        }
        pending?.success(false)
        pending = result
        prefs.edit().putBoolean(ASKED, true).apply()
        activity.requestPermissions(arrayOf(PERMISSION), REQUEST)
    }

    fun permissionResult(requestCode: Int, grantResults: IntArray) {
        if (requestCode != REQUEST) return
        pending?.success(grantResults.firstOrNull() == PackageManager.PERMISSION_GRANTED)
        pending = null
    }

    private fun post(id: Int, title: String, body: String) {
        val manager = manager ?: return
        if (Build.VERSION.SDK_INT >= 26) {
            manager.createNotificationChannel(
                NotificationChannel(CHANNEL, "Measurements", NotificationManager.IMPORTANCE_DEFAULT)
                    .apply { description = "When a measurement ends while HopLens is in the background" },
            )
        }
        val open = Intent(activity, MainActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP)
            .putExtra(EXTRA_ID, id)
        val tap = PendingIntent.getActivity(
            activity,
            id,
            open,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val builder = if (Build.VERSION.SDK_INT >= 26) {
            Notification.Builder(activity, CHANNEL)
        } else {
            @Suppress("DEPRECATION")
            Notification.Builder(activity)
        }
        val notification = builder
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(title)
            .setContentText(body)
            .setStyle(Notification.BigTextStyle().bigText(body))
            .setCategory(Notification.CATEGORY_STATUS)
            .setContentIntent(tap)
            .setAutoCancel(true)
            .build()
        // Without the permission Android drops it (or, on some builds,
        // throws): either way nothing is shown.
        try {
            manager.notify(id, notification)
        } catch (e: SecurityException) {
            android.util.Log.d("HopLens", "notification not shown: $e")
        }
    }

    private fun openSettings() {
        val intent = if (Build.VERSION.SDK_INT >= 26) {
            Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                .putExtra(Settings.EXTRA_APP_PACKAGE, activity.packageName)
        } else {
            Intent(
                Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                Uri.fromParts("package", activity.packageName, null),
            )
        }
        activity.startActivity(intent)
    }

    /** A notification of ours was tapped: tell the app which. */
    fun opened(intent: Intent) {
        val id = intent.getIntExtra(EXTRA_ID, -1)
        if (id < 0) return
        intent.removeExtra(EXTRA_ID)
        channel.invokeMethod("tapped", id)
    }

    private companion object {
        const val CHANNEL = "measurements"
        const val EXTRA_ID = "io.github.rusnino.hoplens.notification"
        const val PERMISSION = "android.permission.POST_NOTIFICATIONS"
        const val ASKED = "asked"
        const val REQUEST = 4201
    }
}
