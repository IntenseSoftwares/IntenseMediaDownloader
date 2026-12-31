package com.intensesoftwares.intensemediadownloader.playstore.engine

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class HlsPlaylistParserTest {
    @Test
    fun mediaPlaylistResolvesRelativeSegmentsAndKeepsTransportStreamExtension() {
        val playlist = HlsPlaylistParser.parse(
            "https://cdn.example.org/live/index.m3u8?token=example",
            """
                #EXTM3U
                #EXT-X-VERSION:3
                #EXT-X-TARGETDURATION:6
                #EXTINF:6.0,
                segments/0001.ts
                #EXTINF:6.0,
                segments/0002.ts
                #EXT-X-ENDLIST
            """.trimIndent(),
        ) as ParsedHlsPlaylist.Media

        assertEquals(
            listOf(
                "https://cdn.example.org/live/segments/0001.ts",
                "https://cdn.example.org/live/segments/0002.ts",
            ),
            playlist.segmentUrls,
        )
        assertEquals("ts", playlist.outputExtension)
    }

    @Test
    fun masterPlaylistSelectsHighestBandwidthVariant() {
        val playlist = HlsPlaylistParser.parse(
            "https://cdn.example.org/master.m3u8",
            """
                #EXTM3U
                #EXT-X-STREAM-INF:BANDWIDTH=128000
                low/index.m3u8
                #EXT-X-STREAM-INF:BANDWIDTH=2560000
                high/index.m3u8
            """.trimIndent(),
        ) as ParsedHlsPlaylist.Master

        assertEquals("https://cdn.example.org/high/index.m3u8", playlist.selectedVariantUrl)
    }

    @Test
    fun initializationSegmentSelectsMp4Output() {
        val playlist = HlsPlaylistParser.parse(
            "https://cdn.example.org/vod/index.m3u8",
            """
                #EXTM3U
                #EXT-X-MAP:URI="init.mp4"
                #EXTINF:4.0,
                segment-1.m4s
                #EXT-X-ENDLIST
            """.trimIndent(),
        ) as ParsedHlsPlaylist.Media

        assertEquals("https://cdn.example.org/vod/init.mp4", playlist.initSegmentUrl)
        assertEquals("mp4", playlist.outputExtension)
    }

    @Test
    fun unencryptedKeyTagIsNotReportedAsEncrypted() {
        assertFalse(
            HlsPlaylistParser.isEncrypted(
                """
                    #EXTM3U
                    #EXT-X-KEY:METHOD=NONE
                    #EXT-X-ENDLIST
                """.trimIndent(),
            ),
        )
    }

    @Test
    fun encryptedPlaylistsAreRejected() {
        assertTrue(
            HlsPlaylistParser.isEncrypted(
                """
                    #EXTM3U
                    #EXT-X-KEY:METHOD=AES-128,URI="key.bin"
                """.trimIndent(),
            ),
        )
    }

    @Test(expected = IllegalArgumentException::class)
    fun encryptedPlaylistCannotBeParsed() {
        HlsPlaylistParser.parse(
            "https://cdn.example.org/vod/index.m3u8",
            """
                #EXTM3U
                #EXT-X-KEY:METHOD=AES-128,URI="key.bin"
                #EXTINF:4.0,
                segment.ts
                #EXT-X-ENDLIST
            """.trimIndent(),
        )
    }

    @Test(expected = IllegalArgumentException::class)
    fun livePlaylistIsRejectedAsIncomplete() {
        HlsPlaylistParser.parse(
            "https://cdn.example.org/live/index.m3u8",
            """
                #EXTM3U
                #EXTINF:6.0,
                segment.ts
            """.trimIndent(),
        )
    }

    @Test(expected = IllegalArgumentException::class)
    fun httpSegmentsAreRejected() {
        HlsPlaylistParser.parse(
            "https://cdn.example.org/vod/index.m3u8",
            """
                #EXTM3U
                #EXTINF:4.0,
                http://cdn.example.org/segment.ts
                #EXT-X-ENDLIST
            """.trimIndent(),
        )
    }

    @Test(expected = IllegalArgumentException::class)
    fun separateAudioRenditionsAreRejected() {
        HlsPlaylistParser.parse(
            "https://cdn.example.org/master.m3u8",
            """
                #EXTM3U
                #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="audio",NAME="English",URI="audio.m3u8"
                #EXT-X-STREAM-INF:BANDWIDTH=100000,AUDIO="audio"
                video.m3u8
            """.trimIndent(),
        )
    }
}
