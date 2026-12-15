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
 * Services of the DNS-SD [types] (`_xfr._tcp` for Bandwidth › Servers
 * nearby; `_airplay._tcp`, `_ipp._tcp`… for the LAN scan's names) that
 * announce themselves on the local network, looked for during [timeoutMs]
 * (lib/net/nearby.dart). NsdManager does the multicast itself, so the app
 * needs no multicast lock. One discovery per type, all at once (Android
 * allows an app ten requests: the LAN scan asks for nine types); services
 * are resolved one at a time, since older versions refuse a second
 * resolution while one runs.
 */
class NearbyBrowser(
    context: Context,
    private val types: List<String>,
    private val timeoutMs: Long,
    private val done: (List<Map<String, Any>>) -> Unit,
) {
    private val nsd = context.getSystemService(NsdManager::class.java)
    private val main = Handler(Looper.getMainLooper())
    private val pending = ArrayDeque<Pair<String, NsdServiceInfo>>()
    private val found = LinkedHashMap<String, Map<String, Any>>()
    private val asked = HashSet<String>()
    private val discoveries = ArrayList<NsdManager.DiscoveryListener>()
    private var resolving = false
    private var finished = false

    private fun discovery(type: String) = object : NsdManager.DiscoveryListener {
        override fun onDiscoveryStarted(serviceType: String) {}
        override fun onDiscoveryStopped(serviceType: String) {}
        override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {
            main.post {
                discoveries.remove(this)
                if (discoveries.isEmpty()) finish()
            }
        }
        override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) {}
        override fun onServiceFound(info: NsdServiceInfo) {
            main.post {
                // The same service seen again (another interface, a repeat).
                if (asked.add("$type|${info.serviceName}")) {
                    pending.addLast(type to info)
                    next()
                }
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
        for (type in types) {
            val listener = discovery(type)
            try {
                manager.discoverServices(type, NsdManager.PROTOCOL_DNS_SD, listener)
                discoveries.add(listener)
            } catch (e: IllegalArgumentException) {
                // Not a valid type: the others still run.
            }
        }
        if (discoveries.isEmpty()) {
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
        val (type, info) = pending.removeFirstOrNull() ?: return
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
                        found["$type|${info.serviceName}|$host|${info.port}"] = mapOf(
                            "type" to type,
                            "name" to info.serviceName,
                            "host" to host,
                            "port" to info.port,
                            "txt" to names(info),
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

    /** The TXT keys that hold a device's own name (Google Cast's `fn`). */
    private fun names(info: NsdServiceInfo): Map<String, String> {
        val txt = info.attributes ?: return emptyMap()
        return buildMap {
            for (key in TXT_NAMES) {
                val bytes = txt[key] ?: continue
                put(key, String(bytes, Charsets.UTF_8))
            }
        }
    }

    private fun finish() {
        if (finished) return
        finished = true
        for (listener in discoveries) {
            try {
                nsd?.stopServiceDiscovery(listener)
            } catch (e: IllegalArgumentException) {
                // Discovery never started.
            }
        }
        done(found.values.toList())
    }

    private companion object {
        val TXT_NAMES = listOf("fn")
    }
}
