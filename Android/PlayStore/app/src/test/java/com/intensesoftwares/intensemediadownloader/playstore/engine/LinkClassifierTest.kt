package com.intensesoftwares.intensemediadownloader.playstore.engine

import org.junit.Assert.assertEquals
import org.junit.Test

class LinkClassifierTest {
    @Test
    fun directHttpsFileIsAllowedLocally() {
        val result = LinkClassifier.analyze("https://example.org/files/sample.pdf")
        assertEquals(LocalSupportStatus.DIRECT_FILE, result.status)
    }

    @Test
    fun openHlsPlaylistIsDetected() {
        val result = LinkClassifier.analyze("https://cdn.example.org/stream/index.m3u8?token=abc")
        assertEquals(LocalSupportStatus.OPEN_HLS_STREAM, result.status)
    }

    @Test
    fun httpLinkRoutesToWindowsOnly() {
        val result = LinkClassifier.analyze("http://example.org/archive.zip")
        assertEquals(LocalSupportStatus.SEND_TO_WINDOWS_ONLY, result.status)
    }

    @Test
    fun platformHostsRouteToWindowsOnly() {
        val urls = listOf(
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://youtu.be/dQw4w9WgXcQ",
            "https://open.spotify.com/track/123",
            "https://www.instagram.com/reel/abc/",
            "https://www.facebook.com/watch/?v=123",
        )
        for (url in urls) {
            assertEquals(url, LocalSupportStatus.SEND_TO_WINDOWS_ONLY, LinkClassifier.analyze(url).status)
        }
    }

    @Test
    fun invalidAndControlCharUrlsAreRejected() {
        assertEquals(LocalSupportStatus.UNSUPPORTED, LinkClassifier.analyze("").status)
        assertEquals(LocalSupportStatus.UNSUPPORTED, LinkClassifier.analyze("ftp://example.org/file").status)
        assertEquals(LocalSupportStatus.UNSUPPORTED, LinkClassifier.analyze("https://example.org/a\nb").status)
        assertEquals(LocalSupportStatus.UNSUPPORTED, LinkClassifier.analyze("https://").status)
    }
}
