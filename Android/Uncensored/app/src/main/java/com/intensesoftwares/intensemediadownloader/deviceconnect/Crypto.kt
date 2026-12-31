package com.intensesoftwares.intensemediadownloader.deviceconnect

import org.bouncycastle.crypto.agreement.X25519Agreement
import org.bouncycastle.crypto.digests.SHA256Digest
import org.bouncycastle.crypto.engines.ChaCha7539Engine
import org.bouncycastle.crypto.generators.Argon2BytesGenerator
import org.bouncycastle.crypto.generators.Ed25519KeyPairGenerator
import org.bouncycastle.crypto.generators.HKDFBytesGenerator
import org.bouncycastle.crypto.generators.X25519KeyPairGenerator
import org.bouncycastle.crypto.macs.HMac
import org.bouncycastle.crypto.modes.ChaCha20Poly1305
import org.bouncycastle.crypto.params.AEADParameters
import org.bouncycastle.crypto.params.Argon2Parameters
import org.bouncycastle.crypto.params.Ed25519KeyGenerationParameters
import org.bouncycastle.crypto.params.Ed25519PrivateKeyParameters
import org.bouncycastle.crypto.params.Ed25519PublicKeyParameters
import org.bouncycastle.crypto.params.HKDFParameters
import org.bouncycastle.crypto.params.KeyParameter
import org.bouncycastle.crypto.params.X25519KeyGenerationParameters
import org.bouncycastle.crypto.params.X25519PrivateKeyParameters
import org.bouncycastle.crypto.params.X25519PublicKeyParameters
import org.bouncycastle.crypto.signers.Ed25519Signer
import java.nio.ByteBuffer
import java.nio.charset.StandardCharsets
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.Base64

/**
 * Exact RFC-compatible cryptographic primitives matching `src-tauri/src/device_connect/crypto.rs`.
 * Wire-compatible with `IMD-DC-v1`.
 */
object DcCrypto {
    val INFO_PIN_SECRET = "IMD-DC-v1-pin-secret".toByteArray(StandardCharsets.UTF_8)
    val INFO_PAIR_SESSION = "IMD-DC-v1-pair-session".toByteArray(StandardCharsets.UTF_8)
    val INFO_SESS_C2S = "IMD-DC-v1-c2s".toByteArray(StandardCharsets.UTF_8)
    val INFO_SESS_S2C = "IMD-DC-v1-s2c".toByteArray(StandardCharsets.UTF_8)
    val AAD_PAIR_RESULT = "IMD-DC-v1-pair-result".toByteArray(StandardCharsets.UTF_8)
    val AAD_FRAME_PREFIX = "IMD-DC-v1-frame".toByteArray(StandardCharsets.UTF_8)

    private val rng = SecureRandom()

    fun randomBytes(len: Int): ByteArray = ByteArray(len).also { rng.nextBytes(it) }

    fun b64Encode(bytes: ByteArray): String = Base64.getEncoder().encodeToString(bytes)

    fun b64DecodeExact(encoded: String, expectedLen: Int, label: String): ByteArray {
        val raw = Base64.getDecoder().decode(encoded.trim())
        require(raw.size == expectedLen) { "Unexpected length for $label (expected $expectedLen)." }
        return raw
    }

    fun generateEd25519Keypair(): Pair<ByteArray, ByteArray> {
        val gen = Ed25519KeyPairGenerator()
        gen.init(Ed25519KeyGenerationParameters(rng))
        val kp = gen.generateKeyPair()
        val priv = (kp.private as Ed25519PrivateKeyParameters).encoded
        val pub = (kp.public as Ed25519PublicKeyParameters).encoded
        return priv to pub
    }

    fun ed25519Sign(privBytes: ByteArray, msg: ByteArray): ByteArray {
        val signer = Ed25519Signer()
        signer.init(true, Ed25519PrivateKeyParameters(privBytes, 0))
        signer.update(msg, 0, msg.size)
        return signer.generateSignature()
    }

    fun ed25519Verify(pubBytes: ByteArray, msg: ByteArray, sigBytes: ByteArray): Boolean {
        val verifier = Ed25519Signer()
        verifier.init(false, Ed25519PublicKeyParameters(pubBytes, 0))
        verifier.update(msg, 0, msg.size)
        return verifier.verifySignature(sigBytes)
    }

    fun publicKeyFingerprint(edPub: ByteArray): String {
        val hash = MessageDigest.getInstance("SHA-256").digest(edPub)
        return hash.take(8).joinToString("") { "%02x".format(it) }
    }

    fun generateEphemeralX25519(): Pair<X25519PrivateKeyParameters, ByteArray> {
        val gen = X25519KeyPairGenerator()
        gen.init(X25519KeyGenerationParameters(rng))
        val kp = gen.generateKeyPair()
        val priv = kp.private as X25519PrivateKeyParameters
        val pub = (kp.public as X25519PublicKeyParameters).encoded
        return priv to pub
    }

    fun x25519SharedSecret(myPriv: X25519PrivateKeyParameters, peerPubBytes: ByteArray): ByteArray {
        val peerPub = X25519PublicKeyParameters(peerPubBytes, 0)
        val agreement = X25519Agreement()
        agreement.init(myPriv)
        val out = ByteArray(agreement.agreementSize)
        agreement.calculateAgreement(peerPub, out, 0)
        require(!constantTimeEquals(out, ByteArray(32))) { "Rejected weak ephemeral key." }
        return out
    }

    fun hkdfSha256(ikm: ByteArray, salt: ByteArray, info: ByteArray): ByteArray {
        val hkdf = HKDFBytesGenerator(SHA256Digest())
        hkdf.init(HKDFParameters(ikm, salt, info))
        return ByteArray(32).also { hkdf.generateBytes(it, 0, 32) }
    }

    fun derivePinSecret(pin: String, pinSalt: ByteArray): ByteArray =
        hkdfSha256(pin.trim().toByteArray(StandardCharsets.UTF_8), pinSalt, INFO_PIN_SECRET)

    fun derivePairSessionKey(ecdh: ByteArray, pinSecret: ByteArray, transcript: ByteArray): ByteArray =
        hkdfSha256(ecdh + pinSecret, transcript, INFO_PAIR_SESSION)

    fun deriveSessionKeys(ecdh: ByteArray, pairingSecret: ByteArray, transcript: ByteArray): Pair<ByteArray, ByteArray> {
        val ikm = ecdh + pairingSecret
        return hkdfSha256(ikm, transcript, INFO_SESS_C2S) to hkdfSha256(ikm, transcript, INFO_SESS_S2C)
    }

    fun hmacSha256(key: ByteArray, data: ByteArray): ByteArray {
        val mac = HMac(SHA256Digest())
        mac.init(KeyParameter(key))
        mac.update(data, 0, data.size)
        return ByteArray(mac.macSize).also { mac.doFinal(it, 0) }
    }

    fun constantTimeEquals(a: ByteArray, b: ByteArray): Boolean = MessageDigest.isEqual(a, b)

    fun hashPinArgon2id(pin: String): String {
        val salt = randomBytes(16)
        val params = Argon2Parameters.Builder(Argon2Parameters.ARGON2_id)
            .withVersion(Argon2Parameters.ARGON2_VERSION_13)
            .withIterations(2)
            .withMemoryAsKB(19456)
            .withParallelism(1)
            .withSalt(salt)
            .build()
        val gen = Argon2BytesGenerator()
        gen.init(params)
        val hash = ByteArray(32)
        gen.generateBytes(pin.trim().toByteArray(StandardCharsets.UTF_8), hash, 0, hash.size)
        return "argon2id_v1:${b64Encode(salt)}:${b64Encode(hash)}"
    }

    fun verifyPinArgon2id(pin: String, stored: String): Boolean {
        val parts = stored.split(":")
        if (parts.size != 3 || parts[0] != "argon2id_v1") return false
        val salt = runCatching { Base64.getDecoder().decode(parts[1]) }.getOrNull() ?: return false
        val expected = runCatching { Base64.getDecoder().decode(parts[2]) }.getOrNull() ?: return false
        val params = Argon2Parameters.Builder(Argon2Parameters.ARGON2_id)
            .withVersion(Argon2Parameters.ARGON2_VERSION_13)
            .withIterations(2)
            .withMemoryAsKB(19456)
            .withParallelism(1)
            .withSalt(salt)
            .build()
        val gen = Argon2BytesGenerator()
        gen.init(params)
        val actual = ByteArray(expected.size)
        gen.generateBytes(pin.trim().toByteArray(StandardCharsets.UTF_8), actual, 0, actual.size)
        return constantTimeEquals(actual, expected)
    }

    fun pairTranscriptHash(
        iDeviceId: String,
        rDeviceId: String,
        iEdPub: ByteArray,
        rEdPub: ByteArray,
        iEphPub: ByteArray,
        rEphPub: ByteArray,
        nonceI: ByteArray,
        nonceR: ByteArray,
    ): ByteArray {
        val md = MessageDigest.getInstance("SHA-256")
        md.update("IMD-DC-v1-pair".toByteArray(StandardCharsets.UTF_8))
        md.update(be32(iDeviceId.toByteArray(StandardCharsets.UTF_8).size))
        md.update(iDeviceId.toByteArray(StandardCharsets.UTF_8))
        md.update(be32(rDeviceId.toByteArray(StandardCharsets.UTF_8).size))
        md.update(rDeviceId.toByteArray(StandardCharsets.UTF_8))
        md.update(iEdPub)
        md.update(rEdPub)
        md.update(iEphPub)
        md.update(rEphPub)
        md.update(nonceI)
        md.update(nonceR)
        return md.digest()
    }

    fun sessionTranscriptHash(
        cDeviceId: String,
        sDeviceId: String,
        cEphPub: ByteArray,
        sEphPub: ByteArray,
        nonceC: ByteArray,
        nonceS: ByteArray,
    ): ByteArray {
        val md = MessageDigest.getInstance("SHA-256")
        md.update("IMD-DC-v1-sess".toByteArray(StandardCharsets.UTF_8))
        md.update(be32(cDeviceId.toByteArray(StandardCharsets.UTF_8).size))
        md.update(cDeviceId.toByteArray(StandardCharsets.UTF_8))
        md.update(be32(sDeviceId.toByteArray(StandardCharsets.UTF_8).size))
        md.update(sDeviceId.toByteArray(StandardCharsets.UTF_8))
        md.update(cEphPub)
        md.update(sEphPub)
        md.update(nonceC)
        md.update(nonceS)
        return md.digest()
    }

    fun computeSasCode(transcriptHash: ByteArray): String {
        val md = MessageDigest.getInstance("SHA-256")
        md.update("IMD-DC-v1-sas".toByteArray(StandardCharsets.UTF_8))
        md.update(transcriptHash)
        val digest = md.digest()
        val num = ByteBuffer.wrap(digest, 0, 4).int.toLong() and 0xffffffffL
        return "%06d".format(num % 1_000_000L)
    }

    private fun counterNonce(counter: Long): ByteArray =
        ByteBuffer.allocate(12).putInt(0).putLong(counter).array()

    private fun frameAad(prefix: ByteArray, counter: Long): ByteArray =
        prefix + ByteBuffer.allocate(8).putLong(counter).array()

    fun aeadEncrypt(key: ByteArray, counter: Long, aadPrefix: ByteArray, plaintext: ByteArray): ByteArray {
        val cipher = ChaCha20Poly1305()
        val nonce = counterNonce(counter)
        val aad = frameAad(aadPrefix, counter)
        cipher.init(true, AEADParameters(KeyParameter(key), 128, nonce, aad))
        val out = ByteArray(cipher.getOutputSize(plaintext.size))
        val len = cipher.processBytes(plaintext, 0, plaintext.size, out, 0)
        cipher.doFinal(out, len)
        return out
    }

    fun aeadDecrypt(key: ByteArray, counter: Long, aadPrefix: ByteArray, ciphertext: ByteArray): ByteArray {
        val cipher = ChaCha20Poly1305()
        val nonce = counterNonce(counter)
        val aad = frameAad(aadPrefix, counter)
        cipher.init(false, AEADParameters(KeyParameter(key), 128, nonce, aad))
        val out = ByteArray(cipher.getOutputSize(ciphertext.size))
        val len = cipher.processBytes(ciphertext, 0, ciphertext.size, out, 0)
        val finalLen = cipher.doFinal(out, len)
        return out.copyOf(len + finalLen)
    }

    private fun be32(v: Int): ByteArray = ByteBuffer.allocate(4).putInt(v).array()
}
