package com.intensesoftwares.intensemediadownloader.playstore.deviceconnect

import com.intensesoftwares.intensemediadownloader.playstore.data.PairedWindowsDevice
import com.intensesoftwares.intensemediadownloader.playstore.data.PlayStorePrefs
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.bouncycastle.crypto.agreement.X25519Agreement
import org.bouncycastle.crypto.digests.SHA256Digest
import org.bouncycastle.crypto.generators.Ed25519KeyPairGenerator
import org.bouncycastle.crypto.generators.HKDFBytesGenerator
import org.bouncycastle.crypto.generators.X25519KeyPairGenerator
import org.bouncycastle.crypto.macs.HMac
import org.bouncycastle.crypto.modes.ChaCha20Poly1305
import org.bouncycastle.crypto.params.*
import org.bouncycastle.crypto.signers.Ed25519Signer
import org.json.JSONArray
import org.json.JSONObject
import java.io.DataInputStream
import java.io.DataOutputStream
import java.net.Inet4Address
import java.net.InetSocketAddress
import java.net.Socket
import java.nio.ByteBuffer
import java.nio.charset.StandardCharsets
import java.security.MessageDigest
import java.security.SecureRandom
import java.time.Instant
import java.util.Base64
import java.util.UUID

/**
 * Lightweight `IMD-DC-v1` client for pairing the Play Store Android edition with a
 * Windows Intense Media Downloader PC on the same local Wi-Fi network and sending links.
 * Windows ALWAYS re-classifies every incoming link with its own routing logic.
 */
class DeviceConnectClient(private val prefs: PlayStorePrefs) {
    private val rng = SecureRandom()

    init {
        if (prefs.deviceId.isNullOrBlank() || prefs.ed25519PrivB64.isNullOrBlank()) {
            val suffix = ByteArray(3).also { rng.nextBytes(it) }.joinToString("") { "%02X".format(it) }
            val gen = Ed25519KeyPairGenerator().apply { init(Ed25519KeyGenerationParameters(rng)) }
            val kp = gen.generateKeyPair()
            prefs.deviceId = "IMD-ANDROID-$suffix"
            prefs.ed25519PrivB64 = b64((kp.private as Ed25519PrivateKeyParameters).encoded)
            prefs.ed25519PubB64 = b64((kp.public as Ed25519PublicKeyParameters).encoded)
        }
    }

    suspend fun pairWithWindows(
        deviceId: String,
        pin: String,
        host: String,
        port: Int = 47831,
        onSasReady: (String) -> Unit,
    ): Result<PairedWindowsDevice> = withContext(Dispatchers.IO) {
        runCatching {
            val cleanId = deviceId.trim().uppercase()
            require(cleanId.startsWith("IMD-")) { "Invalid Device ID." }
            require(pin.length in 6..12 && pin.all(Char::isDigit)) { "PIN must be 6–12 digits." }
            Socket().use { sock ->
                sock.soTimeout = 15_000
                sock.connect(InetSocketAddress(host.trim(), port), 15_000)
                val addr = sock.inetAddress
                require(addr.isLoopbackAddress || addr.isSiteLocalAddress || addr.isLinkLocalAddress || (addr is Inet4Address && addr.address[0].toInt() == 10)) {
                    "Only local Wi-Fi connections are allowed."
                }
                val inp = DataInputStream(sock.getInputStream())
                val out = DataOutputStream(sock.getOutputStream())
                val myId = prefs.deviceId!!
                val myPub = b64d(prefs.ed25519PubB64!!, 32)
                val myPriv = b64d(prefs.ed25519PrivB64!!, 32)
                val xgen = X25519KeyPairGenerator().apply { init(X25519KeyGenerationParameters(rng)) }
                val xkp = xgen.generateKeyPair()
                val myEphPriv = xkp.private as X25519PrivateKeyParameters
                val myEphPub = (xkp.public as X25519PublicKeyParameters).encoded
                val nonceI = ByteArray(32).also { rng.nextBytes(it) }

                writeFrame(
                    out,
                    JSONObject().apply {
                        put("type", "pair_hello")
                        put("proto", 1)
                        put("device_id", myId)
                        put("device_name", prefs.deviceName)
                        put("device_type", "android-playstore")
                        put("ed25519_pub_b64", b64(myPub))
                        put("eph_x25519_pub_b64", b64(myEphPub))
                        put("nonce_i_b64", b64(nonceI))
                        put("ts_unix_ms", System.currentTimeMillis())
                    },
                )
                val ch = readFrame(inp)
                if (ch.optString("type") == "error") error(ch.optString("message", "Pairing failed."))
                val peerId = ch.optString("device_id")
                require(peerId == cleanId) { "Connected device ID did not match." }
                val peerName = ch.optString("device_name", peerId)
                val peerType = ch.optString("device_type", "windows")
                val peerEdB64 = ch.optString("ed25519_pub_b64")
                val peerEd = b64d(peerEdB64, 32)
                val peerEph = b64d(ch.optString("eph_x25519_pub_b64"), 32)
                val nonceR = b64d(ch.optString("nonce_r_b64"), 32)
                val pinSalt = b64d(ch.optString("pin_salt_b64"), 16)
                val sigR = b64d(ch.optString("sig_r_b64"), 64)

                val tr = pairTranscript(myId, peerId, myPub, peerEd, myEphPub, peerEph, nonceI, nonceR)
                require(edVerify(peerEd, "pair-r".toByteArray() + tr, sigR)) { "Invalid peer signature." }
                val ecdh = x25519(myEphPriv, peerEph)
                val pinSecret = hkdf(pin.trim().toByteArray(StandardCharsets.UTF_8), pinSalt, "IMD-DC-v1-pin-secret".toByteArray())
                val sk = hkdf(ecdh + pinSecret, tr, "IMD-DC-v1-pair-session".toByteArray())
                val proofI = hmac(sk, "client-proof".toByteArray() + tr)
                val sigI = edSign(myPriv, "pair-i".toByteArray() + tr + proofI)

                writeFrame(out, JSONObject().put("type", "pair_proof").put("proof_i_b64", b64(proofI)).put("sig_i_b64", b64(sigI)))
                val pend = readFrame(inp)
                if (pend.optString("type") == "error") error(pend.optString("message", "Authentication failed."))
                val sas = computeSas(tr)
                withContext(Dispatchers.Main) {
                    onSasReady(sas)
                }

                sock.soTimeout = 95_000
                val res = readFrame(inp)
                require(res.optString("type") == "pair_encrypted_result") { "Pairing confirmation failed." }
                val pt = aead(false, sk, 0L, "IMD-DC-v1-pair-result".toByteArray(), Base64.getDecoder().decode(res.optString("ciphertext_b64")))
                val payload = JSONObject(String(pt, StandardCharsets.UTF_8))
                if (!payload.optBoolean("accepted", false)) {
                    writeFrame(out, JSONObject().put("type", "pair_ack").put("accepted", false))
                    error("Pairing rejected on Windows device.")
                }
                val sharedB64 = payload.optString("shared_pairing_secret_b64").trim()
                val sharedBytes = b64d(sharedB64, 32)
                writeFrame(out, JSONObject().put("type", "pair_ack").put("accepted", true))
                val fp = MessageDigest.getInstance("SHA-256").digest(peerEd).take(8).joinToString("") { "%02x".format(it) }
                val dev = PairedWindowsDevice(peerId, peerName, peerType, peerEdB64, fp, b64(sharedBytes), host.trim(), port)
                val list = prefs.loadPaired().filterNot { it.deviceId == peerId }.toMutableList()
                list.add(dev)
                prefs.savePaired(list)
                dev
            }
        }
    }

    suspend fun sendLinkToWindows(device: PairedWindowsDevice, url: String): Result<String> = withContext(Dispatchers.IO) {
        runCatching {
            val host = device.host ?: error("Windows device address missing.")
            val port = device.port ?: 47831
            val secret = b64d(device.sharedSecretB64, 32)
            val peerEd = b64d(device.ed25519PubB64, 32)
            val myId = prefs.deviceId!!
            val myPriv = b64d(prefs.ed25519PrivB64!!, 32)
            val xgen = X25519KeyPairGenerator().apply { init(X25519KeyGenerationParameters(rng)) }
            val xkp = xgen.generateKeyPair()
            val myEphPriv = xkp.private as X25519PrivateKeyParameters
            val myEphPub = (xkp.public as X25519PublicKeyParameters).encoded
            val nonceC = ByteArray(32).also { rng.nextBytes(it) }

            Socket().use { sock ->
                sock.soTimeout = 15_000
                sock.connect(InetSocketAddress(host, port), 15_000)
                val inp = DataInputStream(sock.getInputStream())
                val out = DataOutputStream(sock.getOutputStream())
                writeFrame(
                    out,
                    JSONObject()
                        .put("type", "session_hello")
                        .put("proto", 1)
                        .put("device_id", myId)
                        .put("eph_x25519_pub_b64", b64(myEphPub))
                        .put("nonce_c_b64", b64(nonceC))
                        .put("ts_unix_ms", System.currentTimeMillis()),
                )
                val ch = readFrame(inp)
                if (ch.optString("type") == "error") error(ch.optString("message", "Device offline or untrusted."))
                val peerEph = b64d(ch.optString("eph_x25519_pub_b64"), 32)
                val nonceS = b64d(ch.optString("nonce_s_b64"), 32)
                val sigS = b64d(ch.optString("sig_s_b64"), 64)
                val tr = sessTranscript(myId, device.deviceId, myEphPub, peerEph, nonceC, nonceS)
                require(edVerify(peerEd, "sess-s".toByteArray() + tr, sigS)) { "Invalid peer signature." }
                val ecdh = x25519(myEphPriv, peerEph)
                val c2s = hkdf(ecdh + secret, tr, "IMD-DC-v1-c2s".toByteArray())
                val s2c = hkdf(ecdh + secret, tr, "IMD-DC-v1-s2c".toByteArray())
                val sigC = edSign(myPriv, "sess-c".toByteArray() + tr)

                writeEnc(out, c2s, 0L, JSONObject().put("type", "session_auth").put("sig_c_b64", b64(sigC)))
                val ready = readEnc(inp, s2c, 0L)
                require(ready.optString("type") == "session_ready") { "Session failed." }

                val items = JSONArray().put(
                    JSONObject()
                        .put("item_id", "ps_0")
                        .put("url", url.trim())
                        .put("mode", "auto"),
                )
                writeEnc(
                    out,
                    c2s,
                    1L,
                    JSONObject()
                        .put("type", "queue_transfer")
                        .put("transfer_id", "tx_${UUID.randomUUID().toString().replace("-", "")}")
                        .put("sender_device_id", myId)
                        .put("sender_device_name", prefs.deviceName)
                        .put("created_at", Instant.now().toString())
                        .put("items", items),
                )
                val ack = readEnc(inp, s2c, 1L)
                ack.optString("message", "Sent to ${device.deviceName}. Approve it on Windows.")
            }
        }
    }

    private fun pairTranscript(iId: String, rId: String, iEd: ByteArray, rEd: ByteArray, iEph: ByteArray, rEph: ByteArray, nI: ByteArray, nR: ByteArray): ByteArray =
        MessageDigest.getInstance("SHA-256").run {
            update("IMD-DC-v1-pair".toByteArray()); update(be32(iId.length)); update(iId.toByteArray())
            update(be32(rId.length)); update(rId.toByteArray()); update(iEd); update(rEd); update(iEph); update(rEph); update(nI); update(nR); digest()
        }

    private fun sessTranscript(cId: String, sId: String, cEph: ByteArray, sEph: ByteArray, nC: ByteArray, nS: ByteArray): ByteArray =
        MessageDigest.getInstance("SHA-256").run {
            update("IMD-DC-v1-sess".toByteArray()); update(be32(cId.length)); update(cId.toByteArray())
            update(be32(sId.length)); update(sId.toByteArray()); update(cEph); update(sEph); update(nC); update(nS); digest()
        }

    private fun computeSas(tr: ByteArray): String {
        val d = MessageDigest.getInstance("SHA-256").apply { update("IMD-DC-v1-sas".toByteArray()); update(tr) }.digest()
        val num = ByteBuffer.wrap(d, 0, 4).int.toLong() and 0xffffffffL
        return "%06d".format(num % 1_000_000L)
    }

    private fun x25519(priv: X25519PrivateKeyParameters, pub: ByteArray): ByteArray =
        ByteArray(32).also { out ->
            X25519Agreement().apply { init(priv) }.calculateAgreement(X25519PublicKeyParameters(pub, 0), out, 0)
        }

    private fun hkdf(ikm: ByteArray, salt: ByteArray, info: ByteArray): ByteArray =
        ByteArray(32).also { HKDFBytesGenerator(SHA256Digest()).apply { init(HKDFParameters(ikm, salt, info)) }.generateBytes(it, 0, 32) }

    private fun hmac(key: ByteArray, msg: ByteArray): ByteArray =
        ByteArray(32).also { HMac(SHA256Digest()).apply { init(KeyParameter(key)); update(msg, 0, msg.size) }.doFinal(it, 0) }

    private fun edSign(priv: ByteArray, msg: ByteArray): ByteArray =
        Ed25519Signer().run { init(true, Ed25519PrivateKeyParameters(priv, 0)); update(msg, 0, msg.size); generateSignature() }

    private fun edVerify(pub: ByteArray, msg: ByteArray, sig: ByteArray): Boolean =
        Ed25519Signer().run { init(false, Ed25519PublicKeyParameters(pub, 0)); update(msg, 0, msg.size); verifySignature(sig) }

    private fun aead(encrypt: Boolean, key: ByteArray, counter: Long, prefix: ByteArray, data: ByteArray): ByteArray {
        val cipher = ChaCha20Poly1305()
        val nonce = ByteBuffer.allocate(12).putInt(0).putLong(counter).array()
        val aad = prefix + ByteBuffer.allocate(8).putLong(counter).array()
        cipher.init(encrypt, AEADParameters(KeyParameter(key), 128, nonce, aad))
        val out = ByteArray(cipher.getOutputSize(data.size))
        val n = cipher.processBytes(data, 0, data.size, out, 0)
        val m = cipher.doFinal(out, n)
        return out.copyOf(n + m)
    }

    private fun writeEnc(out: DataOutputStream, key: ByteArray, counter: Long, obj: JSONObject) {
        val ct = aead(true, key, counter, "IMD-DC-v1-frame".toByteArray(), obj.toString().toByteArray(StandardCharsets.UTF_8))
        writeFrame(out, JSONObject().put("type", "encrypted").put("counter", counter).put("ciphertext_b64", b64(ct)))
    }

    private fun readEnc(inp: DataInputStream, key: ByteArray, counter: Long): JSONObject {
        val w = readFrame(inp)
        require(w.optString("type") == "encrypted" && w.optLong("counter", -1L) == counter) { "Invalid encrypted frame." }
        val pt = aead(false, key, counter, "IMD-DC-v1-frame".toByteArray(), Base64.getDecoder().decode(w.optString("ciphertext_b64")))
        return JSONObject(String(pt, StandardCharsets.UTF_8))
    }

    private fun writeFrame(out: DataOutputStream, obj: JSONObject) {
        val bytes = obj.toString().toByteArray(StandardCharsets.UTF_8)
        out.writeInt(bytes.size); out.write(bytes); out.flush()
    }

    private fun readFrame(inp: DataInputStream): JSONObject {
        val len = inp.readInt()
        require(len in 1..1_048_576) { "Invalid frame size." }
        return JSONObject(String(ByteArray(len).also { inp.readFully(it) }, StandardCharsets.UTF_8))
    }

    private fun be32(v: Int): ByteArray = ByteBuffer.allocate(4).putInt(v).array()
    private fun b64(b: ByteArray): String = Base64.getEncoder().encodeToString(b)
    private fun b64d(s: String, n: Int): ByteArray = Base64.getDecoder().decode(s.trim()).also { require(it.size == n) }
}
