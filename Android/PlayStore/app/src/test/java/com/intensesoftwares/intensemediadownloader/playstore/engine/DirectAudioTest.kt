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
}
