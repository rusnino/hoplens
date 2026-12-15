package io.github.rusnino.hoplens

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import android.os.Handler
import android.os.Looper
import java.net.Inet4Address
import java.net.InetAddress

/**
 * Servers of one DNS-SD type (such as `_xfr._tcp`) that announce themselves
 * on the local network, looked for during [timeoutMs] (lib/net/nearby.dart).
 * NsdManager does the multicast itself, so the app needs no multicast lock.
 * Services are resolved one at a time: older Android versions refuse a
 * second resolution while one runs.
 */
class NearbyBrowser(
    context: Context,
    private val type: String,
    private val timeoutMs: Long,
    private val done: (List<Map<String, Any>>) -> Unit,
) {
    private val nsd = context.getSystemService(NsdManager::class.java)
    private val main = Handler(Looper.getMainLooper())
    private val pending = ArrayDeque<NsdServiceInfo>()
    private val found = LinkedHashMap<String, Map<String, Any>>()
    private var resolving = false
    private var finished = false

    private val discovery = object : NsdManager.DiscoveryListener {
        override fun onDiscoveryStarted(serviceType: String) {}
        override fun onDiscoveryStopped(serviceType: String) {}
        override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {
            main.post { finish() }
        }
        override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) {}
        override fun onServiceFound(info: NsdServiceInfo) {
            main.post {
                pending.addLast(info)
                next()
            }
        }
        override fun onServiceLost(info: NsdServiceInfo) {}
    }

    fun start() {
        val manager = nsd
        if (manager == null) {
            done(emptyList())
            return
        }
        try {
            manager.discoverServices(type, NsdManager.PROTOCOL_DNS_SD, discovery)
        } catch (e: IllegalArgumentException) {
            done(emptyList())
            return
        }
        main.postDelayed({ finish() }, timeoutMs)
    }

    // resolveService is deprecated from API 34 (registerServiceInfoCallback
    // replaces it) but is the one call that works from API 24 on.
    @Suppress("DEPRECATION")
    private fun next() {
        val manager = nsd ?: return
        if (resolving || finished) return
        val info = pending.removeFirstOrNull() ?: return
        resolving = true
        val listener = object : NsdManager.ResolveListener {
            override fun onResolveFailed(info: NsdServiceInfo, errorCode: Int) {
                main.post {
                    resolving = false
                    next()
                }
            }

            override fun onServiceResolved(info: NsdServiceInfo) {
                main.post {
                    resolving = false
                    val host = address(info)
                    if (host != null && info.port > 0) {
                        found["${info.serviceName}|$host|${info.port}"] = mapOf(
                            "name" to info.serviceName,
                            "host" to host,
                            "port" to info.port,
                        )
                    }
                    next()
                }
            }
        }
        manager.resolveService(info, listener)
    }

    /** An IPv4 address when the server has one; IPv6 without its zone. */
    @Suppress("DEPRECATION") // NsdServiceInfo.host, before API 34
    private fun address(info: NsdServiceInfo): String? {
        val all: List<InetAddress> = if (Build.VERSION.SDK_INT >= 34) {
            info.hostAddresses
        } else {
            listOfNotNull(info.host)
        }
        val pick = all.firstOrNull { it is Inet4Address } ?: all.firstOrNull()
        return pick?.hostAddress?.substringBefore('%')
    }

    private fun finish() {
        if (finished) return
        finished = true
        try {
            nsd?.stopServiceDiscovery(discovery)
        } catch (e: IllegalArgumentException) {
            // Discovery never started.
        }
        done(found.values.toList())
    }
}
