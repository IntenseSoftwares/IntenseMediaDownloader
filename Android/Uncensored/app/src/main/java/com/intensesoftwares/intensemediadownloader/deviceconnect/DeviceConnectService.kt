package com.intensesoftwares.intensemediadownloader.deviceconnect

import android.content.Context
import android.content.Intent
import android.util.Log
import androidx.core.content.ContextCompat
import com.intensesoftwares.intensemediadownloader.data.ImdDatabase
import com.intensesoftwares.intensemediadownloader.data.PreferencesStore
import com.intensesoftwares.intensemediadownloader.notify.NotificationHelper
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONArray
import org.json.JSONObject
import java.io.DataInputStream
import java.io.DataOutputStream
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.nio.charset.StandardCharsets
import java.time.Instant
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap

class DeviceConnectService(
    private val context: Context,
    private val prefs: PreferencesStore,
    private val db: ImdDatabase,
    private val notifier: NotificationHelper,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val discovered = ConcurrentHashMap<String, DiscoveredDevice>()
    private val pendingDecisions = ConcurrentHashMap<String, CompletableDeferred<Boolean>>()
    private val pendingRequests = ConcurrentHashMap<String, PendingPairingRequest>()
    private val seenNonces = ConcurrentHashMap<String, Long>()
    private val failCounts = ConcurrentHashMap<String, Pair<Int, Long>>()
    private val snapshotLock = Any()

    @Volatile var onAutoAcceptTransfer: ((String) -> Unit)? = null

    private val discovery = DcDiscovery(context, scope, discovered) { publishSnapshot() }
    private var serverSocket: ServerSocket? = null
    private var acceptJob: Job? = null
    private var lastError: String? = null

    private val _snapshot = MutableStateFlow(DeviceConnectSnapshot())
    val snapshot: StateFlow<DeviceConnectSnapshot> = _snapshot.asStateFlow()

    init {
        ensureIdentity()
        publishSnapshot()
    }

    private fun ensureIdentity() {
        if (prefs.deviceId.isNullOrBlank() || prefs.ed25519PrivB64.isNullOrBlank() || prefs.ed25519PubB64.isNullOrBlank()) {
            val suffix = DcCrypto.randomBytes(3).joinToString("") { "%02X".format(it) }
            val (priv, pub) = DcCrypto.generateEd25519Keypair()
            prefs.deviceId = "${DcProtocol.DEVICE_PREFIX}-$suffix"
            prefs.ed25519PrivB64 = DcCrypto.b64Encode(priv)
            prefs.ed25519PubB64 = DcCrypto.b64Encode(pub)
        }
    }

    private fun localEdPub(): ByteArray = DcCrypto.b64DecodeExact(prefs.ed25519PubB64!!, 32, "ed_pub")
    private fun localEdPriv(): ByteArray = DcCrypto.b64DecodeExact(prefs.ed25519PrivB64!!, 32, "ed_priv")
    private fun localFingerprint(): String = DcCrypto.publicKeyFingerprint(localEdPub())
    private fun pinConfigured(): Boolean =
        !prefs.pinHash.isNullOrBlank() && !prefs.pinSaltB64.isNullOrBlank() && !prefs.pinSecretB64.isNullOrBlank()

    fun setDeviceName(name: String): Result<Unit> = runCatching {
        prefs.deviceName = DcValidation.validateDeviceName(name)
        publishSnapshot()
    }

    fun setAutoAcceptPairing(enabled: Boolean) {
        prefs.autoAcceptPairing = enabled
        Log.i(TAG, "stage=settings auto_accept_pairing=$enabled")
        publishSnapshot()
    }

    fun setDeviceAutoAcceptDownloads(deviceId: String, enabled: Boolean): Result<Unit> = runCatching {
        val validId = DcValidation.validateDeviceId(deviceId)
        var found = false
        prefs.updatePairedDevices { list ->
            list.map { dev ->
                if (dev.deviceId == validId) {
                    found = true
                    if (enabled && dev.requiresRepair) {
                        error("Re-pair this device before enabling automatic downloads.")
                    }
                    dev.copy(autoAcceptDownloads = enabled)
                } else {
                    dev
                }
            }
        }
        require(found) { "Device is not paired." }
        Log.i(TAG, "stage=settings device=$validId auto_accept_downloads=$enabled")
        publishSnapshot()
    }

    fun setPin(pin: String): Result<Unit> = runCatching {
        val valid = DcValidation.validatePin(pin)
        val hadPin = pinConfigured()
        val salt = DcCrypto.randomBytes(16)
        val secret = DcCrypto.derivePinSecret(valid, salt)
        prefs.pinHash = DcCrypto.hashPinArgon2id(valid)
        prefs.pinSaltB64 = DcCrypto.b64Encode(salt)
        prefs.pinSecretB64 = DcCrypto.b64Encode(secret)
        if (hadPin) {
            prefs.updatePairedDevices { list ->
                list.map { it.copy(requiresRepair = true, sharedSecretB64 = "", autoAcceptDownloads = false) }
            }
        }
        Log.i(TAG, "stage=pin_updated invalidated_existing=$hadPin")
        publishSnapshot()
    }

    suspend fun setPinAsync(pin: String): Result<Unit> = withContext(Dispatchers.IO) { setPin(pin) }

    suspend fun enableAsync(name: String, pin: String?): Result<Int> = withContext(Dispatchers.IO) {
        enable(name, pin)
    }

    fun enable(name: String, pin: String?): Result<Int> = runCatching {
        prefs.deviceName = DcValidation.validateDeviceName(name)
        if (!pin.isNullOrBlank()) {
            setPin(pin).getOrThrow()
        }
        require(pinConfigured()) { "Set a 6–12 digit Device PIN before enabling Device Connect." }
        val port = startInternal()
        prefs.deviceConnectEnabled = true
        runCatching {
            ContextCompat.startForegroundService(
                context,
                Intent(context, DeviceConnectHostService::class.java),
            )
        }
        publishSnapshot()
        port
    }.onFailure {
        lastError = it.message
        publishSnapshot()
    }

    fun disable() {
        stopInternal()
        prefs.deviceConnectEnabled = false
        runCatching { context.stopService(Intent(context, DeviceConnectHostService::class.java)) }
        publishSnapshot()
    }

    fun startIfEnabled() {
        if (prefs.deviceConnectEnabled && pinConfigured() && serverSocket == null) {
            runCatching { startInternal() }.onFailure { lastError = it.message }
            publishSnapshot()
        }
    }

    private fun startInternal(): Int {
        stopInternal()
        val ss = runCatching {
            ServerSocket().apply {
                reuseAddress = true
                bind(InetSocketAddress(prefs.deviceConnectPort))
            }
        }.getOrElse {
            ServerSocket().apply {
                reuseAddress = true
                bind(InetSocketAddress(0))
            }
        }
        serverSocket = ss
        val boundPort = ss.localPort
        prefs.deviceConnectPort = boundPort
        lastError = null

        discovery.start(
            deviceId = prefs.deviceId!!,
            deviceName = prefs.deviceName,
            deviceType = DcProtocol.DEVICE_TYPE,
            fingerprint = localFingerprint(),
            tcpPort = boundPort,
        )

        acceptJob = scope.launch {
            while (isActive && !ss.isClosed) {
                val client = try {
                    ss.accept()
                } catch (_: Exception) {
                    break
                }
                val peerAddr = client.inetAddress
                if (peerAddr == null || !DcValidation.isLocalNetworkIp(peerAddr)) {
                    runCatching { client.close() }
                    continue
                }
                launch { handleClient(client, peerAddr.hostAddress ?: "") }
            }
        }
        return boundPort
    }

    private fun stopInternal() {
        acceptJob?.cancel()
        acceptJob = null
        discovery.stop()
        runCatching { serverSocket?.close() }
        serverSocket = null
        discovered.clear()
        pendingDecisions.values.forEach { it.complete(false) }
        pendingDecisions.clear()
        pendingRequests.clear()
    }

    fun respondToPairing(requestId: String, accept: Boolean) {
        pendingDecisions.remove(requestId)?.complete(accept)
    }

    fun removePairedDevice(deviceId: String) {
        prefs.updatePairedDevices { list -> list.filterNot { it.deviceId == deviceId } }
        Log.i(TAG, "stage=revoke device=$deviceId")
        publishSnapshot()
    }

    fun clearTransferHistory() {
        db.clearFinishedTransfers()
        publishSnapshot()
    }

    fun refreshSnapshot() {
        publishSnapshot()
    }

    suspend fun pairWithDevice(
        deviceId: String,
        pin: String,
        overrideHost: String? = null,
        overridePort: Int? = null,
    ): Result<PairedDeviceView> = withContext(Dispatchers.IO) {
        runCatching {
            val validId = DcValidation.validateDeviceId(deviceId)
            val validPin = DcValidation.validatePin(pin)
            val (host, port) = resolveEndpoint(validId, overrideHost, overridePort)

            Socket().use { sock ->
                sock.soTimeout = DcProtocol.HANDSHAKE_TIMEOUT_MS
                sock.connect(InetSocketAddress(host, port), DcProtocol.HANDSHAKE_TIMEOUT_MS)
                require(DcValidation.isLocalNetworkIp(sock.inetAddress)) { "Refused non-LAN peer." }
                val input = DataInputStream(sock.getInputStream())
                val output = DataOutputStream(sock.getOutputStream())

                val myId = prefs.deviceId!!
                val myEdPub = localEdPub()
                val myEdPriv = localEdPriv()
                val (myEphPriv, myEphPub) = DcCrypto.generateEphemeralX25519()
                val nonceI = DcCrypto.randomBytes(32)

                writeJsonFrame(
                    output,
                    JSONObject().apply {
                        put("type", "pair_hello")
                        put("proto", DcProtocol.PROTOCOL_VERSION)
                        put("device_id", myId)
                        put("device_name", prefs.deviceName)
                        put("device_type", DcProtocol.DEVICE_TYPE)
                        put("ed25519_pub_b64", DcCrypto.b64Encode(myEdPub))
                        put("eph_x25519_pub_b64", DcCrypto.b64Encode(myEphPub))
                        put("nonce_i_b64", DcCrypto.b64Encode(nonceI))
                        put("ts_unix_ms", System.currentTimeMillis())
                    },
                )

                val ch = readJsonFrame(input)
                if (ch.optString("type") == "error") error(ch.optString("message", "Pairing failed."))
                require(ch.optString("type") == "pair_challenge") { "Unexpected pairing response." }
                require(ch.optInt("proto") == DcProtocol.PROTOCOL_VERSION) { "Incompatible protocol version." }
                require(kotlin.math.abs(System.currentTimeMillis() - ch.optLong("ts_unix_ms")) <= DcProtocol.MAX_TIMESTAMP_DRIFT_MS) {
                    "Device clocks differ by more than 2 minutes."
                }
                val peerId = DcValidation.validateDeviceId(ch.optString("device_id"))
                require(peerId == validId) { "Connected device ID did not match." }
                val peerName = DcValidation.validateDeviceName(ch.optString("device_name", peerId))
                val peerType = ch.optString("device_type", "unknown")
                val peerEdB64 = ch.optString("ed25519_pub_b64")
                val peerEdPub = DcCrypto.b64DecodeExact(peerEdB64, 32, "peer_ed")
                val peerEphPub = DcCrypto.b64DecodeExact(ch.optString("eph_x25519_pub_b64"), 32, "peer_eph")
                val nonceR = DcCrypto.b64DecodeExact(ch.optString("nonce_r_b64"), 32, "nonce_r")
                val pinSalt = DcCrypto.b64DecodeExact(ch.optString("pin_salt_b64"), 16, "pin_salt")
                val sigR = DcCrypto.b64DecodeExact(ch.optString("sig_r_b64"), 64, "sig_r")

                val transcript = DcCrypto.pairTranscriptHash(myId, peerId, myEdPub, peerEdPub, myEphPub, peerEphPub, nonceI, nonceR)
                require(DcCrypto.ed25519Verify(peerEdPub, "pair-r".toByteArray() + transcript, sigR)) {
                    "Invalid peer identity signature."
                }

                val ecdh = DcCrypto.x25519SharedSecret(myEphPriv, peerEphPub)
                val pinSecret = DcCrypto.derivePinSecret(validPin, pinSalt)
                val sessionKey = DcCrypto.derivePairSessionKey(ecdh, pinSecret, transcript)

                val proofI = DcCrypto.hmacSha256(sessionKey, "client-proof".toByteArray() + transcript)
                val sigI = DcCrypto.ed25519Sign(myEdPriv, "pair-i".toByteArray() + transcript + proofI)

                writeJsonFrame(
                    output,
                    JSONObject().apply {
                        put("type", "pair_proof")
                        put("proof_i_b64", DcCrypto.b64Encode(proofI))
                        put("sig_i_b64", DcCrypto.b64Encode(sigI))
                    },
                )

                val pend = readJsonFrame(input)
                if (pend.optString("type") == "error") error(pend.optString("message", "Authentication failed."))
                require(pend.optString("type") == "pair_pending") { "Unexpected response during PIN check." }
                val proofR = DcCrypto.b64DecodeExact(pend.optString("proof_r_b64"), 32, "proof_r")
                val expectedProofR = DcCrypto.hmacSha256(sessionKey, "server-proof".toByteArray() + transcript)
                require(DcCrypto.constantTimeEquals(proofR, expectedProofR)) { "Authentication failed." }
                val sas = DcCrypto.computeSasCode(transcript)
                require(pend.optString("sas_code") == sas) { "Verification code mismatch." }

                val reqId = "pair_out_${UUID.randomUUID().toString().take(8)}"
                pendingRequests[reqId] = PendingPairingRequest(
                    requestId = reqId,
                    direction = "outgoing",
                    peerDeviceId = peerId,
                    peerDeviceName = peerName,
                    peerDeviceType = peerType,
                    peerFingerprint = DcCrypto.publicKeyFingerprint(peerEdPub),
                    sasCode = sas,
                    message = "Confirm this code on $peerName.",
                )
                publishSnapshot()

                sock.soTimeout = (DcProtocol.PAIR_CONFIRM_TIMEOUT_MS + 5_000L).toInt()
                val resWire = try {
                    readJsonFrame(input)
                } finally {
                    pendingRequests.remove(reqId)
                    publishSnapshot()
                }
                require(resWire.optString("type") == "pair_encrypted_result") { "Pairing confirmation failed." }
                val ct = java.util.Base64.getDecoder().decode(resWire.optString("ciphertext_b64"))
                val pt = DcCrypto.aeadDecrypt(sessionKey, resWire.optLong("nonce_counter", 0L), DcCrypto.AAD_PAIR_RESULT, ct)
                val payload = JSONObject(String(pt, StandardCharsets.UTF_8))
                if (!payload.optBoolean("accepted", false)) {
                    writeJsonFrame(output, JSONObject().put("type", "pair_ack").put("accepted", false))
                    error(payload.optString("message", "Pairing was rejected."))
                }
                val sharedB64 = payload.optString("shared_pairing_secret_b64").trim()
                val sharedBytes = DcCrypto.b64DecodeExact(sharedB64, 32, "shared_pairing_secret")
                writeJsonFrame(output, JSONObject().put("type", "pair_ack").put("accepted", true))

                val now = Instant.now().toString()
                val fp = DcCrypto.publicKeyFingerprint(peerEdPub)
                val existingAuto = prefs.loadPairedDevices()
                    .firstOrNull { it.deviceId == peerId && !it.requiresRepair }
                    ?.autoAcceptDownloads == true
                val dev = TrustedDevice(
                    deviceId = peerId,
                    deviceName = peerName,
                    deviceType = peerType,
                    ed25519PubB64 = peerEdB64,
                    fingerprint = fp,
                    sharedSecretB64 = DcCrypto.b64Encode(sharedBytes),
                    lastHost = host,
                    lastPort = port,
                    pairedAt = now,
                    lastConnectedAt = now,
                    requiresRepair = false,
                    autoAcceptDownloads = existingAuto,
                )
                upsertTrustedDevice(dev)
                publishSnapshot()
                Log.i(TAG, "stage=pair_outgoing_complete device=$peerId")
                PairedDeviceView(peerId, peerName, peerType, fp, host, port, now, now, true, false, existingAuto)
            }
        }
    }

    suspend fun pingDevice(deviceId: String): Boolean = withContext(Dispatchers.IO) {
        runCatching {
            val (host, port) = resolveEndpoint(deviceId, null, null)
            openSession(host, port, deviceId) { input, output, c2s, s2c, _, _ ->
                writeEncrypted(output, c2s, 1L, JSONObject().put("type", "ping").put("ts_unix_ms", System.currentTimeMillis()))
                val pong = readEncrypted(input, s2c, 1L)
                pong.optString("type") == "pong"
            }
        }.getOrDefault(false)
    }

    suspend fun sendQueue(
        deviceId: String,
        items: List<TransferQueueItem>,
        transferId: String = "tx_${UUID.randomUUID().toString().replace("-", "")}",
    ): Result<TransferRecord> = withContext(Dispatchers.IO) {
        runCatching {
            require(serverSocket != null) { "Enable Device Connect before sending queues." }
            val validItems = DcValidation.validateItems(items)
            val trusted = prefs.loadPairedDevices().firstOrNull { it.deviceId == deviceId }
                ?: error("Device is not paired.")
            val now = Instant.now().toString()
            val outRec = TransferRecord(
                transferId = transferId,
                direction = "outgoing",
                peerDeviceId = deviceId,
                peerDeviceName = trusted.deviceName,
                status = TransferStatus.SENDING,
                items = validItems,
                itemCount = validItems.size,
                createdAt = now,
                updatedAt = now,
                message = "Sending over encrypted Wi-Fi…",
            )
            db.upsertTransfer(outRec)
            publishSnapshot()

            val (host, port) = resolveEndpoint(deviceId, null, null)
            val ackRec = try {
                openSession(host, port, deviceId) { input, output, c2s, s2c, _, _ ->
                    writeEncrypted(
                        output,
                        c2s,
                        1L,
                        JSONObject().apply {
                            put("type", "queue_transfer")
                            put("transfer_id", transferId)
                            put("sender_device_id", prefs.deviceId!!)
                            put("sender_device_name", prefs.deviceName)
                            put("created_at", now)
                            put("items", validItems.toJsonArray())
                        },
                    )
                    val ack = readEncrypted(input, s2c, 1L)
                    require(ack.optString("type") == "transfer_ack") { "Unexpected response from peer." }
                    outRec.copy(
                        status = TransferStatus.fromWire(ack.optString("status", "awaiting_approval")),
                        updatedAt = Instant.now().toString(),
                        message = ack.optString("message", "Delivered; awaiting approval."),
                    )
                }
            } catch (e: Exception) {
                val disconnected = e.message?.contains("refused", true) == true ||
                    e.message?.contains("timed out", true) == true ||
                    e.message?.contains("offline", true) == true
                val failed = outRec.copy(
                    status = if (disconnected) TransferStatus.DEVICE_DISCONNECTED else TransferStatus.FAILED,
                    updatedAt = Instant.now().toString(),
                    message = if (disconnected) "Device offline. IMD must be open to receive downloads." else e.message,
                )
                db.upsertTransfer(failed)
                publishSnapshot()
                throw e
            }
            db.upsertTransfer(ackRec)
            publishSnapshot()
            ackRec
        }
    }

    fun markIncomingDecision(
        transferId: String,
        status: TransferStatus,
        message: String,
        queuedCount: Int,
    ) {
        val existing = db.getTransfer(transferId) ?: return
        val updated = existing.copy(
            status = status,
            message = message,
            queuedCount = queuedCount,
            updatedAt = Instant.now().toString(),
        )
        db.upsertTransfer(updated)
        publishSnapshot()

        // Best-effort status callback to sender
        scope.launch {
            runCatching {
                val (host, port) = resolveEndpoint(existing.peerDeviceId, null, null)
                openSession(host, port, existing.peerDeviceId) { _, output, c2s, _, _, _ ->
                    writeEncrypted(
                        output,
                        c2s,
                        1L,
                        JSONObject().apply {
                            put("type", "transfer_status_update")
                            put("transfer_id", transferId)
                            put("status", status.wire)
                            put("message", message)
                            put("queued_count", queuedCount)
                        },
                    )
                }
            }
        }
    }

    private fun <T> openSession(
        host: String,
        port: Int,
        peerDeviceId: String,
        block: (DataInputStream, DataOutputStream, ByteArray, ByteArray, String, String) -> T,
    ): T {
        val trusted = prefs.loadPairedDevices().firstOrNull { it.deviceId == peerDeviceId }
            ?: error("Device is not paired.")
        require(!trusted.requiresRepair && trusted.sharedSecretB64.isNotBlank()) {
            "Re-pairing required after PIN change."
        }
        val secret = DcCrypto.b64DecodeExact(trusted.sharedSecretB64, 32, "pairing_secret")
        val peerEd = DcCrypto.b64DecodeExact(trusted.ed25519PubB64, 32, "peer_ed")
        val myId = prefs.deviceId!!
        val myPriv = localEdPriv()
        val (myEphPriv, myEphPub) = DcCrypto.generateEphemeralX25519()
        val nonceC = DcCrypto.randomBytes(32)

        Socket().use { sock ->
            sock.soTimeout = DcProtocol.HANDSHAKE_TIMEOUT_MS
            sock.connect(InetSocketAddress(host, port), DcProtocol.HANDSHAKE_TIMEOUT_MS)
            require(DcValidation.isLocalNetworkIp(sock.inetAddress)) { "Refused non-LAN peer." }
            val input = DataInputStream(sock.getInputStream())
            val output = DataOutputStream(sock.getOutputStream())

            writeJsonFrame(
                output,
                JSONObject().apply {
                    put("type", "session_hello")
                    put("proto", DcProtocol.PROTOCOL_VERSION)
                    put("device_id", myId)
                    put("eph_x25519_pub_b64", DcCrypto.b64Encode(myEphPub))
                    put("nonce_c_b64", DcCrypto.b64Encode(nonceC))
                    put("ts_unix_ms", System.currentTimeMillis())
                },
            )
            val ch = readJsonFrame(input)
            if (ch.optString("type") == "error") error(ch.optString("message", "Session rejected."))
            require(ch.optString("type") == "session_challenge") { "Unexpected session response." }
            val respId = ch.optString("device_id")
            require(respId == trusted.deviceId) { "Peer identity mismatch." }
            val peerEph = DcCrypto.b64DecodeExact(ch.optString("eph_x25519_pub_b64"), 32, "peer_eph")
            val nonceS = DcCrypto.b64DecodeExact(ch.optString("nonce_s_b64"), 32, "nonce_s")
            val sigS = DcCrypto.b64DecodeExact(ch.optString("sig_s_b64"), 64, "sig_s")

            val transcript = DcCrypto.sessionTranscriptHash(myId, respId, myEphPub, peerEph, nonceC, nonceS)
            require(DcCrypto.ed25519Verify(peerEd, "sess-s".toByteArray() + transcript, sigS)) {
                "Invalid peer session signature."
            }
            val ecdh = DcCrypto.x25519SharedSecret(myEphPriv, peerEph)
            val (c2s, s2c) = DcCrypto.deriveSessionKeys(ecdh, secret, transcript)
            val sigC = DcCrypto.ed25519Sign(myPriv, "sess-c".toByteArray() + transcript)
            writeEncrypted(output, c2s, 0L, JSONObject().put("type", "session_auth").put("sig_c_b64", DcCrypto.b64Encode(sigC)))
            val ready = readEncrypted(input, s2c, 0L)
            require(ready.optString("type") == "session_ready") { "Peer did not confirm session." }
            touchDevice(respId, host, port)
            sock.soTimeout = DcProtocol.TRANSFER_TIMEOUT_MS
            return block(input, output, c2s, s2c, respId, ready.optString("device_name", trusted.deviceName))
        }
    }

    private suspend fun handleClient(sock: Socket, peerIp: String) {
        var stage = "read_hello"
        var peerDeviceId: String? = null
        try {
            sock.use {
                it.soTimeout = DcProtocol.HANDSHAKE_TIMEOUT_MS
                val input = DataInputStream(it.getInputStream())
                val output = DataOutputStream(it.getOutputStream())
                val first = readJsonFrame(input)
                val msgType = first.optString("type")
                peerDeviceId = first.optString("device_id").takeIf { id ->
                    id.startsWith("IMD-") && id.length in 8..40
                }
                when (msgType) {
                    "pair_hello" -> {
                        stage = "pair_incoming"
                        handleIncomingPair(input, output, peerIp, first)
                    }
                    "session_hello" -> {
                        stage = "session_incoming"
                        handleIncomingSession(input, output, peerIp, first)
                    }
                    else -> {
                        Log.w(TAG, "category=protocol stage=dispatch peer=$peerDeviceId type=${msgType.take(32)}")
                    }
                }
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            val safeMsg = sanitizeError(e.message)
            Log.w(
                TAG,
                "category=peer_connection stage=$stage peer=${peerDeviceId ?: "unknown"} exception=${e.javaClass.simpleName} message=$safeMsg",
            )
        }
    }

    private fun sanitizeError(raw: String?): String =
        raw.orEmpty()
            .replace(Regex("""[A-Za-z0-9+/=]{24,}"""), "[redacted]")
            .replace(Regex("""\b\d{6,12}\b"""), "[digits]")
            .take(160)

    private suspend fun handleIncomingPair(
        input: DataInputStream,
        output: DataOutputStream,
        peerIp: String,
        hello: JSONObject,
    ) {
        if (checkRateLimited(peerIp)) {
            writeError(output, "rate_limited", "Too many failed pairing attempts. Try again later.")
            return
        }
        if (hello.optInt("proto") != DcProtocol.PROTOCOL_VERSION) {
            writeError(output, "unsupported_version", "Incompatible protocol version.")
            return
        }
        if (kotlin.math.abs(System.currentTimeMillis() - hello.optLong("ts_unix_ms")) > DcProtocol.MAX_TIMESTAMP_DRIFT_MS) {
            writeError(output, "clock_skew", "Device clocks differ by more than 2 minutes.")
            return
        }
        val nonceIB64 = hello.optString("nonce_i_b64")
        if (!recordNonce(nonceIB64)) return
        if (!pinConfigured()) {
            writeError(output, "pin_not_configured", "Configure a Device PIN first.")
            return
        }

        val peerId = DcValidation.validateDeviceId(hello.optString("device_id"))
        val peerName = DcValidation.validateDeviceName(hello.optString("device_name", peerId))
        val peerType = hello.optString("device_type", "unknown").take(24)
        val peerEdB64 = hello.optString("ed25519_pub_b64")
        val peerEdPub = DcCrypto.b64DecodeExact(peerEdB64, 32, "peer_ed")
        val peerEphPub = DcCrypto.b64DecodeExact(hello.optString("eph_x25519_pub_b64"), 32, "peer_eph")
        val nonceI = DcCrypto.b64DecodeExact(nonceIB64, 32, "nonce_i")

        val myId = prefs.deviceId!!
        val myEdPub = localEdPub()
        val myEdPriv = localEdPriv()
        val (myEphPriv, myEphPub) = DcCrypto.generateEphemeralX25519()
        val nonceR = DcCrypto.randomBytes(32)
        val pinSalt = DcCrypto.b64DecodeExact(prefs.pinSaltB64!!, 16, "pin_salt")
        val pinSecret = DcCrypto.b64DecodeExact(prefs.pinSecretB64!!, 32, "pin_secret")

        val transcript = DcCrypto.pairTranscriptHash(peerId, myId, peerEdPub, myEdPub, peerEphPub, myEphPub, nonceI, nonceR)
        val sigR = DcCrypto.ed25519Sign(myEdPriv, "pair-r".toByteArray() + transcript)

        writeJsonFrame(
            output,
            JSONObject().apply {
                put("type", "pair_challenge")
                put("proto", DcProtocol.PROTOCOL_VERSION)
                put("device_id", myId)
                put("device_name", prefs.deviceName)
                put("device_type", DcProtocol.DEVICE_TYPE)
                put("ed25519_pub_b64", DcCrypto.b64Encode(myEdPub))
                put("eph_x25519_pub_b64", DcCrypto.b64Encode(myEphPub))
                put("nonce_r_b64", DcCrypto.b64Encode(nonceR))
                put("pin_salt_b64", DcCrypto.b64Encode(pinSalt))
                put("ts_unix_ms", System.currentTimeMillis())
                put("sig_r_b64", DcCrypto.b64Encode(sigR))
            },
        )

        val proofMsg = readJsonFrame(input)
        if (proofMsg.optString("type") != "pair_proof") return
        val proofI = DcCrypto.b64DecodeExact(proofMsg.optString("proof_i_b64"), 32, "proof_i")
        val sigI = DcCrypto.b64DecodeExact(proofMsg.optString("sig_i_b64"), 64, "sig_i")

        val ecdh = DcCrypto.x25519SharedSecret(myEphPriv, peerEphPub)
        val sessionKey = DcCrypto.derivePairSessionKey(ecdh, pinSecret, transcript)
        val expectedProofI = DcCrypto.hmacSha256(sessionKey, "client-proof".toByteArray() + transcript)
        val ok = DcCrypto.constantTimeEquals(proofI, expectedProofI) &&
            DcCrypto.ed25519Verify(peerEdPub, "pair-i".toByteArray() + transcript + proofI, sigI)
        if (!ok) {
            recordFailure(peerIp)
            writeError(output, "auth_failed", "Authentication failed.")
            return
        }
        failCounts.remove(peerIp)

        val proofR = DcCrypto.hmacSha256(sessionKey, "server-proof".toByteArray() + transcript)
        val sas = DcCrypto.computeSasCode(transcript)
        writeJsonFrame(
            output,
            JSONObject()
                .put("type", "pair_pending")
                .put("proof_r_b64", DcCrypto.b64Encode(proofR))
                .put("sas_code", sas),
        )

        val autoAcceptPair = prefs.autoAcceptPairing
        val accepted = if (autoAcceptPair) {
            // All cryptographic checks (protocol version, local-network restriction, timestamp window,
            // replay nonce, rate limit, PIN-derived HMAC proof, and Ed25519 identity signature)
            // have already succeeded above.
            Log.i(TAG, "stage=pair_incoming_auto_accept device=$peerId")
            true
        } else {
            val reqId = "pair_in_${UUID.randomUUID().toString().take(8)}"
            val deferred = CompletableDeferred<Boolean>()
            pendingDecisions[reqId] = deferred
            pendingRequests[reqId] = PendingPairingRequest(
                requestId = reqId,
                direction = "incoming",
                peerDeviceId = peerId,
                peerDeviceName = peerName,
                peerDeviceType = peerType,
                peerFingerprint = DcCrypto.publicKeyFingerprint(peerEdPub),
                sasCode = sas,
                message = "Verify the 6-digit code matches the other device.",
            )
            notifier.notifyEvent("device_connect", "Pairing request", "$peerName wants to pair (Code: $sas)")
            publishSnapshot()

            val decision = try {
                withTimeoutOrNull(DcProtocol.PAIR_CONFIRM_TIMEOUT_MS) { deferred.await() } ?: false
            } finally {
                pendingDecisions.remove(reqId)
                pendingRequests.remove(reqId)
                publishSnapshot()
            }
            decision
        }

        if (!accepted) {
            val pt = JSONObject().put("accepted", false).put("message", "Rejected or timed out.").toString().toByteArray()
            val ct = DcCrypto.aeadEncrypt(sessionKey, 0L, DcCrypto.AAD_PAIR_RESULT, pt)
            writeJsonFrame(output, JSONObject().put("type", "pair_encrypted_result").put("nonce_counter", 0).put("ciphertext_b64", DcCrypto.b64Encode(ct)))
            return
        }

        val sharedSecret = DcCrypto.randomBytes(32)
        val sharedB64 = DcCrypto.b64Encode(sharedSecret)
        val pt = JSONObject().put("accepted", true).put("shared_pairing_secret_b64", sharedB64).toString().toByteArray()
        val ct = DcCrypto.aeadEncrypt(sessionKey, 0L, DcCrypto.AAD_PAIR_RESULT, pt)
        writeJsonFrame(output, JSONObject().put("type", "pair_encrypted_result").put("nonce_counter", 0).put("ciphertext_b64", DcCrypto.b64Encode(ct)))

        val ack = readJsonFrame(input)
        if (ack.optString("type") == "pair_ack" && ack.optBoolean("accepted", false)) {
            val now = Instant.now().toString()
            val existingAuto = prefs.loadPairedDevices()
                .firstOrNull { it.deviceId == peerId && !it.requiresRepair }
                ?.autoAcceptDownloads == true
            upsertTrustedDevice(
                TrustedDevice(
                    deviceId = peerId,
                    deviceName = peerName,
                    deviceType = peerType,
                    ed25519PubB64 = peerEdB64,
                    fingerprint = DcCrypto.publicKeyFingerprint(peerEdPub),
                    sharedSecretB64 = sharedB64,
                    lastHost = peerIp,
                    lastPort = null,
                    pairedAt = now,
                    lastConnectedAt = now,
                    requiresRepair = false,
                    autoAcceptDownloads = existingAuto,
                ),
            )
            if (autoAcceptPair) {
                notifier.notifyEvent("device_connect", "Device auto-paired", "$peerName paired automatically with a valid PIN.")
            }
            Log.i(TAG, "stage=pair_incoming_complete device=$peerId auto=$autoAcceptPair")
            publishSnapshot()
        }
    }

    private fun handleIncomingSession(
        input: DataInputStream,
        output: DataOutputStream,
        peerIp: String,
        hello: JSONObject,
    ) {
        if (hello.optInt("proto") != DcProtocol.PROTOCOL_VERSION) return
        if (kotlin.math.abs(System.currentTimeMillis() - hello.optLong("ts_unix_ms")) > DcProtocol.MAX_TIMESTAMP_DRIFT_MS) return
        val nonceCB64 = hello.optString("nonce_c_b64")
        if (!recordNonce(nonceCB64)) return

        val peerId = DcValidation.validateDeviceId(hello.optString("device_id"))
        val trusted = prefs.loadPairedDevices().firstOrNull { it.deviceId == peerId }
        if (trusted == null || trusted.requiresRepair || trusted.sharedSecretB64.isBlank()) {
            writeError(output, "untrusted_device", "Device is not paired or requires re-pairing.")
            return
        }
        val secret = DcCrypto.b64DecodeExact(trusted.sharedSecretB64, 32, "pairing_secret")
        val peerEd = DcCrypto.b64DecodeExact(trusted.ed25519PubB64, 32, "peer_ed")
        val peerEph = DcCrypto.b64DecodeExact(hello.optString("eph_x25519_pub_b64"), 32, "peer_eph")
        val nonceC = DcCrypto.b64DecodeExact(nonceCB64, 32, "nonce_c")

        val myId = prefs.deviceId!!
        val (myEphPriv, myEphPub) = DcCrypto.generateEphemeralX25519()
        val nonceS = DcCrypto.randomBytes(32)
        val transcript = DcCrypto.sessionTranscriptHash(peerId, myId, peerEph, myEphPub, nonceC, nonceS)
        val sigS = DcCrypto.ed25519Sign(localEdPriv(), "sess-s".toByteArray() + transcript)

        writeJsonFrame(
            output,
            JSONObject().apply {
                put("type", "session_challenge")
                put("proto", DcProtocol.PROTOCOL_VERSION)
                put("device_id", myId)
                put("eph_x25519_pub_b64", DcCrypto.b64Encode(myEphPub))
                put("nonce_s_b64", DcCrypto.b64Encode(nonceS))
                put("ts_unix_ms", System.currentTimeMillis())
                put("sig_s_b64", DcCrypto.b64Encode(sigS))
            },
        )
        val ecdh = DcCrypto.x25519SharedSecret(myEphPriv, peerEph)
        val (c2s, s2c) = DcCrypto.deriveSessionKeys(ecdh, secret, transcript)
        val auth = readEncrypted(input, c2s, 0L)
        if (auth.optString("type") != "session_auth") return
        val sigC = DcCrypto.b64DecodeExact(auth.optString("sig_c_b64"), 64, "sig_c")
        if (!DcCrypto.ed25519Verify(peerEd, "sess-c".toByteArray() + transcript, sigC)) return

        touchDevice(peerId, peerIp, null)
        writeEncrypted(
            output,
            s2c,
            0L,
            JSONObject()
                .put("type", "session_ready")
                .put("device_id", myId)
                .put("device_name", prefs.deviceName)
                .put("device_type", DcProtocol.DEVICE_TYPE),
        )
        val cmd = readEncrypted(input, c2s, 1L)
        when (cmd.optString("type")) {
            "ping" -> writeEncrypted(
                output,
                s2c,
                1L,
                JSONObject().put("type", "pong").put("ts_unix_ms", cmd.optLong("ts_unix_ms")).put("device_name", prefs.deviceName),
            )
            "queue_transfer" -> {
                val tid = cmd.optString("transfer_id").filter { it.isLetterOrDigit() || it == '-' || it == '_' }.take(64)
                val senderName = DcValidation.validateDeviceName(cmd.optString("sender_device_name", trusted.deviceName))
                val arr = cmd.optJSONArray("items") ?: JSONArray()
                val rawItems = (0 until arr.length()).mapNotNull { arr.optJSONObject(it)?.let { o -> TransferQueueItem.fromJson(o, it) } }
                val validItems = DcValidation.validateItems(rawItems)
                val now = Instant.now().toString()
                val autoAcceptTx = trusted.autoAcceptDownloads
                val initialStatus = if (autoAcceptTx) TransferStatus.RECEIVED else TransferStatus.AWAITING_APPROVAL
                val existing = db.getTransfer(tid)
                val isNew = existing == null
                if (isNew) {
                    val rec = TransferRecord(
                        transferId = tid,
                        direction = "incoming",
                        peerDeviceId = peerId,
                        peerDeviceName = senderName,
                        status = initialStatus,
                        items = validItems,
                        itemCount = validItems.size,
                        createdAt = now,
                        updatedAt = now,
                        message = if (autoAcceptTx) "Received; validating automatically." else "Waiting for your review and approval.",
                    )
                    db.recordTransfer(rec)
                    if (autoAcceptTx) {
                        Log.i(TAG, "stage=queue_auto_accept device=$peerId items=${validItems.size}")
                        onAutoAcceptTransfer?.invoke(tid)
                    } else {
                        notifier.notifyEvent("device_connect", "Incoming download queue", "$senderName sent ${validItems.size} item(s).")
                    }
                    publishSnapshot()
                }
                writeEncrypted(
                    output,
                    s2c,
                    1L,
                    JSONObject().apply {
                        put("type", "transfer_ack")
                        put("transfer_id", tid)
                        put("status", (existing?.status ?: initialStatus).wire)
                        put("item_count", validItems.size)
                        put("duplicate", !isNew)
                        put(
                            "message",
                            when {
                                !isNew -> "Duplicate ignored (idempotent)."
                                autoAcceptTx -> "Received; automatically accepting from trusted device."
                                else -> "Received and awaiting approval."
                            },
                        )
                    },
                )
            }
            "transfer_status_update" -> {
                val tid = cmd.optString("transfer_id")
                val existing = db.getTransfer(tid) ?: return
                db.upsertTransfer(
                    existing.copy(
                        status = TransferStatus.fromWire(cmd.optString("status", "failed")),
                        message = cmd.optString("message", ""),
                        queuedCount = if (cmd.has("queued_count") && !cmd.isNull("queued_count")) cmd.optInt("queued_count") else null,
                        updatedAt = Instant.now().toString(),
                    ),
                )
                publishSnapshot()
            }
        }
    }

    private fun resolveEndpoint(deviceId: String, overrideHost: String?, overridePort: Int?): Pair<String, Int> {
        if (!overrideHost.isNullOrBlank() && overridePort != null && overridePort > 0) {
            return overrideHost.trim() to overridePort
        }
        discovered[deviceId]?.takeIf { it.online }?.let { return it.host to it.port }
        prefs.loadPairedDevices().firstOrNull { it.deviceId == deviceId }?.let {
            if (!it.lastHost.isNullOrBlank() && it.lastPort != null) return it.lastHost to it.lastPort
        }
        error("Device offline or not found on local Wi-Fi. Open IMD with Device Connect enabled.")
    }

    private fun upsertTrustedDevice(dev: TrustedDevice) {
        prefs.updatePairedDevices { list ->
            val next = list.toMutableList()
            val idx = next.indexOfFirst { it.deviceId == dev.deviceId }
            if (idx >= 0) next[idx] = dev else next.add(dev)
            next
        }
    }

    private fun touchDevice(deviceId: String, host: String, port: Int?) {
        prefs.updatePairedDevices { list ->
            list.map { cur ->
                if (cur.deviceId == deviceId) {
                    cur.copy(
                        lastConnectedAt = Instant.now().toString(),
                        lastHost = host,
                        lastPort = port ?: cur.lastPort,
                    )
                } else {
                    cur
                }
            }
        }
    }

    private fun recordNonce(nonce: String): Boolean {
        val now = System.currentTimeMillis()
        seenNonces.entries.removeIf { now - it.value > 300_000L }
        return seenNonces.putIfAbsent(nonce, now) == null
    }

    private fun checkRateLimited(ip: String): Boolean {
        val (_, until) = failCounts[ip] ?: return false
        return System.currentTimeMillis() < until
    }

    private fun recordFailure(ip: String) {
        val (prev, _) = failCounts[ip] ?: (0 to 0L)
        val count = prev + 1
        val lockUntil = if (count >= 5) {
            val secs = (30L shl (count - 5).coerceAtMost(5)).coerceAtMost(900L)
            System.currentTimeMillis() + secs * 1000L
        } else {
            0L
        }
        failCounts[ip] = count to lockUntil
    }

    private fun writeError(out: DataOutputStream, code: String, message: String) {
        runCatching { writeJsonFrame(out, JSONObject().put("type", "error").put("code", code).put("message", message)) }
    }

    private fun writeJsonFrame(out: DataOutputStream, obj: JSONObject) {
        val bytes = obj.toString().toByteArray(StandardCharsets.UTF_8)
        require(bytes.size <= DcProtocol.MAX_FRAME_BYTES) { "Frame too large." }
        out.writeInt(bytes.size)
        out.write(bytes)
        out.flush()
    }

    private fun readJsonFrame(input: DataInputStream): JSONObject {
        val len = input.readInt()
        require(len in 1..DcProtocol.MAX_FRAME_BYTES) { "Invalid frame length: $len" }
        val buf = ByteArray(len)
        input.readFully(buf)
        return JSONObject(String(buf, StandardCharsets.UTF_8))
    }

    private fun writeEncrypted(out: DataOutputStream, key: ByteArray, counter: Long, payload: JSONObject) {
        val ct = DcCrypto.aeadEncrypt(key, counter, DcCrypto.AAD_FRAME_PREFIX, payload.toString().toByteArray(StandardCharsets.UTF_8))
        writeJsonFrame(
            out,
            JSONObject()
                .put("type", "encrypted")
                .put("counter", counter)
                .put("ciphertext_b64", DcCrypto.b64Encode(ct)),
        )
    }

    private fun readEncrypted(input: DataInputStream, key: ByteArray, expectedCounter: Long): JSONObject {
        val wire = readJsonFrame(input)
        if (wire.optString("type") == "error") error(wire.optString("message", "Session error."))
        require(wire.optString("type") == "encrypted") { "Expected encrypted frame." }
        require(wire.optLong("counter", -1L) == expectedCounter) { "Replayed or out-of-order frame." }
        val ct = java.util.Base64.getDecoder().decode(wire.optString("ciphertext_b64"))
        val pt = DcCrypto.aeadDecrypt(key, expectedCounter, DcCrypto.AAD_FRAME_PREFIX, ct)
        return JSONObject(String(pt, StandardCharsets.UTF_8))
    }

    private fun publishSnapshot() = synchronized(snapshotLock) {
        try {
            val pairedRaw = prefs.loadPairedDevices().distinctBy { it.deviceId }
            val pairedIds = pairedRaw.map { it.deviceId }.toSet()
            val pairedViews = pairedRaw.map { d ->
                val disc = discovered[d.deviceId]
                PairedDeviceView(
                    deviceId = d.deviceId,
                    deviceName = d.deviceName,
                    deviceType = d.deviceType,
                    fingerprint = d.fingerprint,
                    lastHost = disc?.host ?: d.lastHost,
                    lastPort = disc?.port ?: d.lastPort,
                    pairedAt = d.pairedAt,
                    lastConnectedAt = d.lastConnectedAt,
                    online = (disc?.online == true) && !d.requiresRepair,
                    requiresRepair = d.requiresRepair,
                    autoAcceptDownloads = d.autoAcceptDownloads,
                )
            }
            val discViews = discovered.values
                .distinctBy { it.deviceId }
                .map { it.copy(paired = it.deviceId in pairedIds) }
                .sortedBy { it.deviceName }
            val transfers = db.listTransfers(100).distinctBy { it.transferId }
            _snapshot.value = DeviceConnectSnapshot(
                enabled = prefs.deviceConnectEnabled,
                running = serverSocket != null,
                deviceId = prefs.deviceId.orEmpty(),
                deviceName = prefs.deviceName,
                fingerprint = runCatching { localFingerprint() }.getOrDefault(""),
                port = serverSocket?.localPort ?: 0,
                pinConfigured = pinConfigured(),
                autoAcceptPairing = prefs.autoAcceptPairing,
                lastError = lastError,
                discoveredDevices = discViews,
                pairedDevices = pairedViews,
                pendingPairings = pendingRequests.values.toList(),
                incomingTransfers = transfers.filter { it.direction == "incoming" },
                outgoingTransfers = transfers.filter { it.direction == "outgoing" },
            )
        } catch (e: Exception) {
            Log.e(TAG, "stage=publish_snapshot exception=${e.javaClass.simpleName} message=${sanitizeError(e.message)}")
        }
    }

    companion object {
        private const val TAG = "ImdDeviceConnect"
    }
}
