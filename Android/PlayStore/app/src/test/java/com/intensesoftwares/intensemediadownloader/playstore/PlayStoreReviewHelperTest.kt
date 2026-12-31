package com.intensesoftwares.intensemediadownloader.playstore

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PlayStoreReviewHelperTest {
    private val dayMs = 24L * 60L * 60L * 1000L

    @Test
    fun firstPromptWaitsUntilMilestoneDownloads() {
        assertFalse(PlayStoreReviewHelper.shouldPromptForReview(0, 0L, 0, 0, 1000L))
        assertFalse(PlayStoreReviewHelper.shouldPromptForReview(2, 0L, 0, 0, 1000L))
        assertTrue(PlayStoreReviewHelper.shouldPromptForReview(3, 0L, 0, 0, 1000L))
    }

    @Test
    fun repeatPromptsEnforceCooldownAndNewDownloadThreshold() {
        val t0 = 1_700_000_000_000L
        // Too soon even with many downloads
        assertFalse(
            PlayStoreReviewHelper.shouldPromptForReview(
                completedDownloads = 20,
                lastPromptAtMs = t0,
                lastPromptDownloadCount = 3,
                promptCount = 1,
                nowMs = t0 + 10L * dayMs,
            ),
        )
        // Enough time elapsed, but not enough new downloads
        assertFalse(
            PlayStoreReviewHelper.shouldPromptForReview(
                completedDownloads = 12,
                lastPromptAtMs = t0,
                lastPromptDownloadCount = 3,
                promptCount = 1,
                nowMs = t0 + 31L * dayMs,
            ),
        )
        // Both cooldown and download threshold met
        assertTrue(
            PlayStoreReviewHelper.shouldPromptForReview(
                completedDownloads = 13,
                lastPromptAtMs = t0,
                lastPromptDownloadCount = 3,
                promptCount = 1,
                nowMs = t0 + 30L * dayMs,
            ),
        )
    }

    @Test
    fun stopsAfterMaxAutoPrompts() {
        val t0 = 1_700_000_000_000L
        assertFalse(
            PlayStoreReviewHelper.shouldPromptForReview(
                completedDownloads = 500,
                lastPromptAtMs = t0,
                lastPromptDownloadCount = 50,
                promptCount = PlayStoreReviewHelper.MAX_AUTO_PROMPTS,
                nowMs = t0 + 365L * dayMs,
            ),
        )
    }
}
