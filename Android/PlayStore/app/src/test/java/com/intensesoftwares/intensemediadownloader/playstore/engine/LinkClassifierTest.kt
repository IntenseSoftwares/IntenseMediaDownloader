package com.intensesoftwares.intensemediadownloader.playstore.engine

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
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
    fun httpLinkUsesNeutralUnsupportedLabelAndOptionalDesktopForward() {
        val result = LinkClassifier.analyze("http://example.org/archive.zip")
        assertEquals(LocalSupportStatus.SEND_TO_WINDOWS_ONLY, result.status)
        assertEquals("Unsupported link", result.label)
    }

    @Test
    fun desktopOnlyHostsAreReportedNeutrallyAsUnsupportedForDirectDownload() {
        val urls = listOf(
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://youtu.be/dQw4w9WgXcQ",
            "https://open.spotify.com/track/123",
            "https://www.instagram.com/reel/abc/",
            "https://www.facebook.com/watch/?v=123",
        )
        for (url in urls) {
            val res = LinkClassifier.analyze(url)
            assertEquals(url, LocalSupportStatus.SEND_TO_WINDOWS_ONLY, res.status)
            assertEquals("Unsupported link", res.label)
            assertFalse(res.explanation.contains("YouTube", ignoreCase = true))
            assertFalse(res.explanation.contains("Spotify", ignoreCase = true))
        }
    }

    @Test
    fun embeddedCredentialsAndInvalidUrlsAreRejected() {
        assertEquals(LocalSupportStatus.UNSUPPORTED, LinkClassifier.analyze("").status)
        assertEquals(LocalSupportStatus.UNSUPPORTED, LinkClassifier.analyze("ftp://example.org/file").status)
        assertEquals(LocalSupportStatus.UNSUPPORTED, LinkClassifier.analyze("https://example.org/a\nb").status)
        assertEquals(LocalSupportStatus.UNSUPPORTED, LinkClassifier.analyze("https://").status)
        assertEquals(LocalSupportStatus.UNSUPPORTED, LinkClassifier.analyze("https://user:pass@example.org/file.mp4").status)
    }

    @Test
    fun extractUrlsFindsMultipleLinksAndTrimsPunctuation() {
        val found = BulkImportParser.extractFromText(
            "Files: https://example.org/a.pdf, (https://example.org/b.mp4); and https://example.org/a.pdf!",
        )
        assertEquals(
            listOf("https://example.org/a.pdf", "https://example.org/b.mp4"),
            found,
        )
    }
}
