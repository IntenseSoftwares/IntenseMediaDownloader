package com.intensesoftwares.intensemediadownloader.playstore.engine

import com.intensesoftwares.intensemediadownloader.playstore.model.RouteKind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class LinkClassifierTest {
    @Test
    fun directHttpAndHttpsFilesAreAllowedLocally() {
        val https = LinkClassifier.analyze("https://example.org/files/sample.pdf")
        assertEquals(LocalSupportStatus.DIRECT_FILE, https.status)
        assertEquals(RouteKind.DIRECT, https.route)

        val http = LinkClassifier.analyze("http://example.org/archive.zip")
        assertEquals(LocalSupportStatus.DIRECT_FILE, http.status)
        assertEquals(RouteKind.DIRECT, http.route)
    }

    @Test
    fun openHlsPlaylistIsDetected() {
        val result = LinkClassifier.analyze("https://cdn.example.org/stream/index.m3u8?token=abc")
        assertEquals(LocalSupportStatus.OPEN_HLS_STREAM, result.status)
        assertEquals(RouteKind.M3U8, result.route)
    }

    @Test
    fun allPlatformRoutesMatchUncensoredEdition() {
        val cases = listOf(
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ" to RouteKind.YOUTUBE,
            "https://youtu.be/dQw4w9WgXcQ" to RouteKind.YOUTUBE,
            "https://music.youtube.com/watch?v=abc" to RouteKind.YOUTUBE_MUSIC,
            "https://open.spotify.com/track/123" to RouteKind.SPOTIFY,
            "https://www.instagram.com/reel/abc/" to RouteKind.INSTAGRAM,
            "https://www.threads.net/@user/post/123" to RouteKind.THREADS,
            "https://www.threads.com/@user/post/123" to RouteKind.THREADS,
            "https://www.facebook.com/watch/?v=123" to RouteKind.FACEBOOK,
            "https://fb.watch/abc/" to RouteKind.FACEBOOK,
        )
        for ((url, expectedRoute) in cases) {
            val res = LinkClassifier.analyze(url)
            assertEquals(url, LocalSupportStatus.PLATFORM_EXTRACTION, res.status)
            assertEquals(url, expectedRoute, res.route)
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

    @Test
    fun legacyRouteWiresStillMapSafely() {
        assertEquals(RouteKind.M3U8, RouteKind.fromWire("hls"))
        assertEquals(RouteKind.UNSUPPORTED, RouteKind.fromWire("paired_only"))
        assertTrue(LinkClassifier.classify("https://open.spotify.com/track/1") == RouteKind.SPOTIFY)
    }
}
