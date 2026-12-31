package com.intensesoftwares.intensemediadownloader.playstore.deviceconnect

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.InetAddress

class DcValidationTest {
    @Test
    fun validatesLocalAndPublicAddresses() {
        assertTrue(DcValidation.isLocalNetworkIp(InetAddress.getByName("127.0.0.1")))
        assertTrue(DcValidation.isLocalNetworkIp(InetAddress.getByName("192.168.1.42")))
        assertTrue(DcValidation.isLocalNetworkIp(InetAddress.getByName("10.0.0.5")))
        assertFalse(DcValidation.isLocalNetworkIp(InetAddress.getByName("8.8.8.8")))
    }

    @Test
    fun validatesPinsAndRejectsRepeatedDigits() {
        assertEquals("482910", DcValidation.validatePin("482910"))
        var failed = false
        try {
            DcValidation.validatePin("111111")
        } catch (_: IllegalArgumentException) {
            failed = true
        }
        assertTrue(failed)
    }

    @Test
    fun sanitizesDestinationHintsAgainstTraversal() {
        assertEquals("Music/Saved", DcValidation.sanitizeDestinationHint("Music\\Saved"))
        var failed = false
        try {
            DcValidation.sanitizeDestinationHint("../secrets")
        } catch (_: IllegalArgumentException) {
            failed = true
        }
        assertTrue(failed)
    }

    @Test
    fun cryptoRoundTripWorks() {
        val (priv, pub) = DcCrypto.generateEd25519Keypair()
        val msg = "IMD-DC-v1-test".toByteArray()
        val sig = DcCrypto.ed25519Sign(priv, msg)
        assertTrue(DcCrypto.ed25519Verify(pub, msg, sig))
        val key = DcCrypto.randomBytes(32)
        val ct = DcCrypto.aeadEncrypt(key, 0L, DcCrypto.AAD_FRAME_PREFIX, msg)
        val pt = DcCrypto.aeadDecrypt(key, 0L, DcCrypto.AAD_FRAME_PREFIX, ct)
        assertEquals("IMD-DC-v1-test", String(pt))
    }
}
