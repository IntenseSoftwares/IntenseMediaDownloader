package com.intensesoftwares.intensemediadownloader.engine

import com.intensesoftwares.intensemediadownloader.model.DownloadJob
import com.intensesoftwares.intensemediadownloader.model.JobStatus
import com.intensesoftwares.intensemediadownloader.model.MediaMode
import com.intensesoftwares.intensemediadownloader.model.RouteKind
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
        val res = UrlClassifier.validateDirectAudioUrl("  $exact  ").getOrThrow()
        assertEquals(exact, res.exactUrl)
        assertEquals(RouteKind.YOUTUBE, res.route)
        assertEquals("YouTube Audio (Mashup19Min)", res.fallbackTitle)

        val listRes = UrlClassifier.validateDirectAudioUrl("https://youtu.be/Mashup19Min?si=1&list=PL123").getOrThrow()
        assertEquals("https://youtu.be/Mashup19Min?si=1&list=PL123", listRes.exactUrl)
        assertNotNull(listRes.warning)

        listOf(
            "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT",
            "https://spotify.link/abc123",
            "spotify:track:4cOdK2wGLETKBW3PvgPWqT",
        ).forEach { sp ->
            val err = UrlClassifier.validateDirectAudioUrl(sp).exceptionOrNull()
            assertEquals(UrlClassifier.DIRECT_SPOTIFY_UNSUPPORTED_MESSAGE, err?.message)
        }

        assertTrue(UrlClassifier.validateDirectAudioUrl("search text").isFailure)
        assertTrue(UrlClassifier.validateDirectAudioUrl("/storage/emulated/0/a.mp3").isFailure)
        assertTrue(UrlClassifier.validateDirectAudioUrl("https://www.youtube.com/playlist?list=PL999").isFailure)
        assertTrue(UrlClassifier.validateDirectAudioUrl("https://www.youtube.com/@SomeCreator").isFailure)
    }

    @Test
    fun directAudioYtDlpPlanUsesExactUrlWithNoPlaylistAndNoDurationLimit() {
        val exact = "https://www.youtube.com/watch?v=Mashup19Min&t=12&si=Exact99"
        val job = DownloadJob(
            id = "aj_direct_1",
            url = exact,
            title = "YouTube Audio (Mashup19Min)",
            route = RouteKind.YOUTUBE,
            mode = MediaMode.AUDIO,
            outputFormat = "mp3",
            qualityHint = "320",
            status = JobStatus.QUEUED,
            directAudio = true,
        )
        val plan = YtDlpRequestPlanner.buildPlan(job, File("/tmp/imd"))
        assertEquals(exact, plan.targetInput)
        assertTrue(plan.options.any { it.first == "--no-playlist" })
        assertTrue(plan.options.any { it.first == "-f" && it.second == "bestaudio/best" })
        assertTrue(plan.options.any { it.first == "-x" })
        assertTrue(plan.options.any { it.first == "--audio-format" && it.second == "mp3" })
        assertFalse(plan.options.any { it.first.contains("download-sections") })
    }

    @Test(expected = IllegalStateException::class)
    fun directAudioYtDlpPlanRefusesTamperedSpotifyJob() {
        val job = DownloadJob(
            id = "aj_sp_bad",
            url = "https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT",
            title = "Spotify",
            route = RouteKind.SPOTIFY,
            mode = MediaMode.AUDIO,
            outputFormat = "mp3",
            qualityHint = "320",
            status = JobStatus.QUEUED,
            directAudio = true,
        )
        YtDlpRequestPlanner.buildPlan(job, File("/tmp/imd"))
    }
}
