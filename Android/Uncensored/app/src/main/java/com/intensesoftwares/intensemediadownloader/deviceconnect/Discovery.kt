package com.intensesoftwares.intensemediadownloader.deviceconnect

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.net.wifi.WifiManager
import android.util.Log
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import org.json.JSONObject
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.InetSocketAddress
import java.nio.charset.StandardCharsets
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.atomic.AtomicBoolean

class DcDiscovery(
    private val context: Context,
    private val scope: CoroutineScope,
    private val peers: ConcurrentHashMap<String, DiscoveredDevice>,
    private val onPeersChanged: () -> Unit,
) {
    private val nsd = context.getSystemService(Context.NSD_SERVICE) as NsdManager
    private var multicastLock: WifiManager.MulticastLock? = null
    private var regListener: NsdManager.RegistrationListener? = null
    private var discListener: NsdManager.DiscoveryListener? = null
    private var udpJob: Job? = null
    private var udpSocket: DatagramSocket? = null
    private val resolveQueue = ConcurrentLinkedQueue<Pair<NsdServiceInfo, String>>()
    private val resolving = AtomicBoolean(false)

    private fun drainResolveQueue() {
        if (!resolving.compareAndSet(false, true)) return
        val next = resolveQueue.poll()
        if (next == null) {
            resolving.set(false)
            return
        }
        val (service, localDeviceId) = next
        try {
            @Suppress("DEPRECATION")
            nsd.resolveService(
                service,
                object : NsdManager.ResolveListener {
                    override fun onResolveFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {
                        Log.d(TAG, "mDNS resolve failed errorCode=$errorCode")
                        resolving.set(false)
                        drainResolveQueue()
                    }

                    override fun onServiceResolved(resolved: NsdServiceInfo) {
                        try {
                            @Suppress("DEPRECATION")
                            val host = resolved.host ?: return
                            if (!DcValidation.isLocalNetworkIp(host)) return
                            val attrs = resolved.attributes ?: return
                            val idRaw = attrs["id"]?.toString(StandardCharsets.UTF_8) ?: return
                            val id = runCatching { DcValidation.validateDeviceId(idRaw) }.getOrNull() ?: return
                            if (id == localDeviceId) return
                            val hostAddr = host.hostAddress ?: return
                            val name = attrs["name"]?.toString(StandardCharsets.UTF_8)
                                ?.filter { !it.isISOControl() }?.trim()?.take(48)?.ifEmpty { id } ?: id
                            val type = attrs["type"]?.toString(StandardCharsets.UTF_8)?.take(24) ?: "unknown"
                            val fp = attrs["fp"]?.toString(StandardCharsets.UTF_8)?.take(16) ?: ""
                            if (resolved.port !in 1024..65535) return
                            peers[id] = DiscoveredDevice(
                                deviceId = id,
                                deviceName = name,
                                deviceType = type,
                                host = hostAddr,
                                port = resolved.port,
                                fingerprint = fp,
                                source = "mdns",
                                online = true,
                            )
                            onPeersChanged()
                        } catch (e: Exception) {
                            Log.w(TAG, "mDNS resolve handler error (${e.javaClass.simpleName}): ${e.message}")
                        } finally {
                            resolving.set(false)
                            drainResolveQueue()
                        }
                    }
                },
            )
        } catch (e: Exception) {
            Log.w(TAG, "mDNS resolveService threw (${e.javaClass.simpleName}): ${e.message}")
            resolving.set(false)
            drainResolveQueue()
        }
    }

    fun start(
        deviceId: String,
        deviceName: String,
        deviceType: String,
        fingerprint: String,
        tcpPort: Int,
    ) {
        stop()
        runCatching {
            val wm = context.applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
            multicastLock = wm.createMulticastLock("imd-dc-mdns").apply {
                setReferenceCounted(false)
                acquire()
            }
        }

        // 1. Register NSD/mDNS service (safe public metadata only — NEVER PINs or keys)
        val info = NsdServiceInfo().apply {
            serviceName = deviceId
            serviceType = DcProtocol.MDNS_SERVICE_TYPE
            port = tcpPort
            setAttribute("v", DcProtocol.PROTOCOL_VERSION.toString())
            setAttribute("id", deviceId)
            setAttribute("name", deviceName)
            setAttribute("type", deviceType)
            setAttribute("port", tcpPort.toString())
            setAttribute("fp", fingerprint)
        }
        regListener = object : NsdManager.RegistrationListener {
            override fun onServiceRegistered(serviceInfo: NsdServiceInfo) {}
            override fun onRegistrationFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {}
            override fun onServiceUnregistered(serviceInfo: NsdServiceInfo) {}
            override fun onUnregistrationFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {}
        }
        runCatching { nsd.registerService(info, NsdManager.PROTOCOL_DNS_SD, regListener) }

        // 2. Discover peers via NSD/mDNS
        discListener = object : NsdManager.DiscoveryListener {
            override fun onDiscoveryStarted(regType: String) {}
            override fun onServiceFound(service: NsdServiceInfo) {
                try {
                    if (service.serviceName == deviceId) return
                    resolveQueue.offer(service to deviceId)
                    drainResolveQueue()
                } catch (e: Exception) {
                    Log.w(TAG, "mDNS onServiceFound error (${e.javaClass.simpleName}): ${e.message}")
                }
            }

            override fun onServiceLost(service: NsdServiceInfo) {
                try {
                    val id = runCatching { DcValidation.validateDeviceId(service.serviceName) }.getOrNull() ?: return
                    peers[id]?.let {
                        peers[id] = it.copy(online = false)
                        onPeersChanged()
                    }
                } catch (e: Exception) {
                    Log.w(TAG, "mDNS onServiceLost error (${e.javaClass.simpleName}): ${e.message}")
                }
            }

            override fun onDiscoveryStopped(serviceType: String) {}
            override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {}
            override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) {}
        }
        runCatching {
            nsd.discoverServices(DcProtocol.MDNS_SERVICE_TYPE, NsdManager.PROTOCOL_DNS_SD, discListener)
        }

        // 3. UDP broadcast beacon fallback on port 47832 (RFC1918 / link-local only)
        udpJob = scope.launch(Dispatchers.IO) {
            val sock = runCatching {
                DatagramSocket(null).apply {
                    reuseAddress = true
                    broadcast = true
                    soTimeout = 3000
                    bind(InetSocketAddress(DcProtocol.DISCOVERY_UDP_PORT))
                }
            }.getOrNull() ?: return@launch
            udpSocket = sock

            val beaconBytes = JSONObject().apply {
                put("magic", DcProtocol.BEACON_MAGIC)
                put("v", DcProtocol.PROTOCOL_VERSION)
                put("id", deviceId)
                put("name", deviceName)
                put("type", deviceType)
                put("port", tcpPort)
                put("fp", fingerprint)
            }.toString().toByteArray(StandardCharsets.UTF_8)

            val bcastAddr = InetAddress.getByName("255.255.255.255")
            var lastSent = 0L
            val buf = ByteArray(2048)

            while (isActive && !sock.isClosed) {
                val now = System.currentTimeMillis()
                if (now - lastSent >= 6000L) {
                    lastSent = now
                    runCatching {
                        sock.send(DatagramPacket(beaconBytes, beaconBytes.size, bcastAddr, DcProtocol.DISCOVERY_UDP_PORT))
                    }
                }
                try {
                    val pkt = DatagramPacket(buf, buf.size)
                    sock.receive(pkt)
                    val src = pkt.address ?: continue
                    if (!DcValidation.isLocalNetworkIp(src)) continue
                    val obj = JSONObject(String(pkt.data, 0, pkt.length, StandardCharsets.UTF_8))
                    if (obj.optString("magic") != DcProtocol.BEACON_MAGIC) continue
                    if (obj.optInt("v") != DcProtocol.PROTOCOL_VERSION) continue
                    val id = runCatching { DcValidation.validateDeviceId(obj.optString("id")) }.getOrNull() ?: continue
                    if (id == deviceId) continue
                    val port = obj.optInt("port", 0)
                    if (port < 1024 || port > 65535) continue
                    val existing = peers[id]
                    if (existing?.source == "mdns" && existing.online && existing.host == src.hostAddress) continue
                    peers[id] = DiscoveredDevice(
                        deviceId = id,
                        deviceName = obj.optString("name", id).filter { !it.isISOControl() }.take(48),
                        deviceType = obj.optString("type", "unknown").take(24),
                        host = src.hostAddress ?: continue,
                        port = port,
                        fingerprint = obj.optString("fp", "").take(16),
                        source = "udp_fallback",
                        online = true,
                    )
                    onPeersChanged()
                } catch (e: CancellationException) {
                    throw e
                } catch (_: java.net.SocketTimeoutException) {
                    // Normal periodic timeout to re-send UDP beacon.
                } catch (e: Exception) {
                    if (!isActive || sock.isClosed) break
                    Log.d(TAG, "UDP discovery receive error (${e.javaClass.simpleName})")
                    delay(100)
                }
            }
        }
    }

    fun stop() {
        resolveQueue.clear()
        resolving.set(false)
        udpJob?.cancel()
        udpJob = null
        runCatching { udpSocket?.close() }
        udpSocket = null
        regListener?.let { runCatching { nsd.unregisterService(it) } }
        regListener = null
        discListener?.let { runCatching { nsd.stopServiceDiscovery(it) } }
        discListener = null
        runCatching {
            if (multicastLock?.isHeld == true) multicastLock?.release()
        }
        multicastLock = null
    }

    companion object {
        private const val TAG = "ImdDcDiscovery"
    }
}
