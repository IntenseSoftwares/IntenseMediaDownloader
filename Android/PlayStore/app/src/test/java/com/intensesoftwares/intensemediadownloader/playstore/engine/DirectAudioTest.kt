package com.intensesoftwares.intensemediadownloader.playstore.engine

import com.intensesoftwares.intensemediadownloader.playstore.model.DownloadJob
import com.intensesoftwares.intensemediadownloader.playstore.model.JobStatus
import com.intensesoftwares.intensemediadownloader.playstore.model.MediaMode
import com.intensesoftwares.intensemediadownloader.playstore.model.RouteKind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class DirectAudioTest {
    @Test
    fun validatesExactUrlWithoutRewritingAndRejectsSpotifyOrInvalidInputs() {
        val exact = "https://www.youtube.com/watch?v=Mashup19Min&t=42&si=KeepMe99"
        val res = LinkClassifier.validateDirectAudioUrl("  $exact  ").getOrThrow()
        assertEquals(exact, res.exactUrl)
        assertEquals(RouteKind.YOUTUBE, res.route)
        assertEquals("YouTube Audio (Mashup19Min)", res.fallbackTitle)

        val listRes = LinkClassifier.validateDirectAudioUrl("https://youtu.be/Mashup19Min?si=1&list=PL123").getOrThrow()
        assertEquals("https://youtu.be/Mashup19Min?si=1&list=PL123", listRes.exactUrl)
        assertNotNull(listRes.warning)

        listOf(
            "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT",
            "https://spotify.link/abc123",
            "spotify:track:4cOdK2wGLETKBW3PvgPWqT",
        ).forEach { sp ->
            val err = LinkClassifier.validateDirectAudioUrl(sp).exceptionOrNull()
            assertEquals(LinkClassifier.DIRECT_SPOTIFY_UNSUPPORTED_MESSAGE, err?.message)
        }

        assertTrue(LinkClassifier.validateDirectAudioUrl("search text").isFailure)
        assertTrue(LinkClassifier.validateDirectAudioUrl("/storage/emulated/0/a.mp3").isFailure)
        assertTrue(LinkClassifier.validateDirectAudioUrl("https://www.youtube.com/playlist?list=PL999").isFailure)
        assertTrue(LinkClassifier.validateDirectAudioUrl("https://www.youtube.com/@SomeCreator").isFailure)
    }

    @Test
    fun directAudioYtDlpPlanUsesExactUrlWithNoPlaylistBitrateAndNoDurationLimit() {
        val exact = "https://www.youtube.com/watch?v=Mashup19Min&t=12&si=Exact99"
        val job = DownloadJob(
            id = "ps_direct_1",
            url = exact,
            title = "YouTube Audio (Mashup19Min)",
            route = RouteKind.YOUTUBE,
            mode = MediaMode.AUDIO,
            outputFormat = "m4a",
            qualityHint = "192",
            status = JobStatus.QUEUED,
            directAudio = true,
        )
        val plan = YtDlpRequestPlanner.buildPlan(job, File("/tmp/imd_ps"))
        assertEquals(exact, plan.targetInput)
        assertTrue(plan.options.any { it.first == "--no-playlist" })
        assertTrue(plan.options.any { it.first == "-f" && it.second == "bestaudio/best" })
        assertTrue(plan.options.any { it.first == "-x" })
        assertTrue(plan.options.any { it.first == "--audio-format" && it.second == "m4a" })
        assertTrue(plan.options.any { it.first == "--audio-quality" && it.second == "192K" })
        assertFalse(plan.options.any { it.first.contains("download-sections") })
    }

    @Test(expected = IllegalStateException::class)
    fun directAudioYtDlpPlanRefusesTamperedSpotifyJob() {
        val job = DownloadJob(
            id = "ps_sp_bad",
            url = "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT",
            title = "Spotify",
            route = RouteKind.SPOTIFY,
            mode = MediaMode.AUDIO,
            outputFormat = "mp3",
            qualityHint = "320",
            status = JobStatus.QUEUED,
            directAudio = true,
        )
        YtDlpRequestPlanner.buildPlan(job, File("/tmp/imd_ps"))
    }

    @Test
    fun parsesSourceMetadataSelectsBestThumbnailAndIgnoresRewrittenUrls() {
        val json = """
            {"title":"Exact Video Title: Live Session #4","track":"Wrong Catalogue Track","webpage_url":"https://music.youtube.com/watch?v=REWRITE","original_url":"https://www.youtube.com/watch?v=OTHER","duration":1142.5,"uploader":"Creator Ch","thumbnail":"https://i.ytimg.com/vi/abc/hqdefault.jpg","thumbnails":[{"url":"https://i.ytimg.com/vi/abc/default.jpg","width":120,"height":90},{"url":"https://i.ytimg.com/vi/abc/maxresdefault.webp","width":1280,"height":720},{"url":"https://i.ytimg.com/vi/abc/maxresdefault.jpg","width":1280,"height":720},{"url":"https://user:pass@example.com/huge.jpg","width":4000,"height":3000}]}
        """.trimIndent()
        val meta = DirectAudioMetadata.parseYtDlpMetadataJson(json)
        assertNotNull(meta)
        assertEquals("Exact Video Title: Live Session #4", meta!!.title)
        assertEquals("https://i.ytimg.com/vi/abc/maxresdefault.jpg", meta.thumbnailUrl)
        assertEquals(1142.5, meta.durationSeconds!!, 0.01)
        assertEquals("Creator Ch", meta.uploader)
        assertEquals(null, meta.artist)
    }

    @Test
    fun sanitizesTitleOnlyFilenameEscapesPercentAndVerifiesDuration() {
        assertEquals("CON Live Mix #1", DirectAudioMetadata.sanitizeTitleOnlyStem("CON: Live Mix? *#1*", "fallback"))
        assertEquals("_CON", DirectAudioMetadata.sanitizeTitleOnlyStem("CON", "fallback"))
        assertEquals("100%% Chill Mix", DirectAudioMetadata.escapeYtDlpTemplate("100% Chill Mix"))

        val job = DownloadJob(
            id = "ps_direct_art",
            url = "https://www.youtube.com/watch?v=Mashup19Min&t=12",
            title = "100% Real Title: Mix",
            route = RouteKind.YOUTUBE,
            mode = MediaMode.AUDIO,
            outputFormat = "m4a",
            qualityHint = "192",
            status = JobStatus.QUEUED,
            directAudio = true,
            thumbnailUrl = "https://i.ytimg.com/vi/Mashup19Min/maxresdefault.jpg",
            durationSeconds = 1140.0,
        )
        val plan = YtDlpRequestPlanner.buildPlan(job, File("/tmp/imd_ps"), embedThumbnail = true)
        assertEquals(job.url, plan.targetInput)
        val outOpt = plan.options.first { it.first == "-o" }.second!!
        assertTrue(outOpt.contains("100%% Real Title Mix.%(ext)s"))
        assertTrue(plan.options.any { it.first == "--embed-thumbnail" })
        assertTrue(plan.options.any { it.first == "--convert-thumbnails" && it.second == "jpg" })

        assertTrue(DirectAudioMetadata.verifyDurationPreserved(1140.0, 1138.0, "m4a").isSuccess)
        assertTrue(DirectAudioMetadata.verifyDurationPreserved(1140.0, 240.0, "m4a").isFailure)

        assertFalse(DirectAudioMetadata.looksLikeRasterImage("<!doctype html><html><body>Error page padded well past 128 bytes --------------------------------------------------------------------------------</body></html>".toByteArray(), "text/html"))
        assertFalse(DirectAudioMetadata.isPublicAddress("127.0.0.1"))
        assertFalse(DirectAudioMetadata.isPublicAddress("localhost"))
        assertTrue(DirectAudioMetadata.isPublicAddress("i.ytimg.com"))
    }
}
