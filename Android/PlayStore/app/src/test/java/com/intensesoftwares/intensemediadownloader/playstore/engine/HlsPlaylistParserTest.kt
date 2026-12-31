package com.intensesoftwares.intensemediadownloader.playstore.engine

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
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
    fun masterPlaylistSelectsHighestBandwidthVariantAndListsAllOptions() {
        val playlist = HlsPlaylistParser.parse(
            "https://cdn.example.org/master.m3u8",
            """
                #EXTM3U
                #EXT-X-STREAM-INF:BANDWIDTH=128000,RESOLUTION=640x360
                low/index.m3u8
                #EXT-X-STREAM-INF:BANDWIDTH=2560000,RESOLUTION=1920x1080
                high/index.m3u8
            """.trimIndent(),
        ) as ParsedHlsPlaylist.Master

        assertEquals("https://cdn.example.org/high/index.m3u8", playlist.selectedVariantUrl)
        assertEquals(2, playlist.variants.size)
        assertTrue(playlist.variants.first().displayLabel.contains("1920x1080"))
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
    fun byteRangeSegmentsTrackSequentialOffsets() {
        val playlist = HlsPlaylistParser.parse(
            "https://cdn.example.org/vod/index.m3u8",
            """
                #EXTM3U
                #EXT-X-MAP:URI="stream.mp4",BYTERANGE="500@0"
                #EXTINF:4.0,
                #EXT-X-BYTERANGE:1000@500
                stream.mp4
                #EXTINF:4.0,
                #EXT-X-BYTERANGE:1200
                stream.mp4
                #EXT-X-ENDLIST
            """.trimIndent(),
        ) as ParsedHlsPlaylist.Media

        assertEquals(HlsByteRange(0, 500), playlist.initSegment?.byteRange)
        assertEquals(HlsByteRange(500, 1000), playlist.segments[0].byteRange)
        assertEquals(HlsByteRange(1500, 1200), playlist.segments[1].byteRange)
        assertEquals(2699L, playlist.segments[1].byteRange?.endInclusive)
    }

    @Test
    fun separateAudioRenditionIsResolvedForNonDrmMuxing() {
        val playlist = HlsPlaylistParser.parse(
            "https://cdn.example.org/master.m3u8",
            """
                #EXTM3U
                #EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID="audio",NAME="English",DEFAULT=YES,URI="audio.m3u8"
                #EXT-X-STREAM-INF:BANDWIDTH=1200000,RESOLUTION=1280x720,AUDIO="audio"
                video.m3u8
            """.trimIndent(),
        ) as ParsedHlsPlaylist.Master

        assertEquals("https://cdn.example.org/video.m3u8", playlist.selectedVariantUrl)
        assertEquals("https://cdn.example.org/audio.m3u8", playlist.selectedAudioPlaylistUrl)
        assertNotNull(playlist.variants.first().audioPlaylistUrl)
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

    @Test
    fun httpSegmentsAreResolvedWhenUnencrypted() {
        val playlist = HlsPlaylistParser.parse(
            "http://cdn.example.org/vod/index.m3u8",
            """
                #EXTM3U
                #EXTINF:4.0,
                http://cdn.example.org/segment.ts
                #EXT-X-ENDLIST
            """.trimIndent(),
        ) as ParsedHlsPlaylist.Media
        assertEquals(listOf("http://cdn.example.org/segment.ts"), playlist.segmentUrls)
    }

    @Test(expected = IllegalArgumentException::class)
    fun ftpSegmentsAreRejected() {
        HlsPlaylistParser.parse(
            "https://cdn.example.org/vod/index.m3u8",
            """
                #EXTM3U
                #EXTINF:4.0,
                ftp://cdn.example.org/segment.ts
                #EXT-X-ENDLIST
            """.trimIndent(),
        )
    }
}
