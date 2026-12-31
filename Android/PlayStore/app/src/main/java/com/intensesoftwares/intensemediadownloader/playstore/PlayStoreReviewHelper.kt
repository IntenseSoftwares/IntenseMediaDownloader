package com.intensesoftwares.intensemediadownloader.playstore

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.util.Log
import com.google.android.play.core.review.ReviewManagerFactory
import com.intensesoftwares.intensemediadownloader.playstore.data.PlayStorePrefs

/**
 * Policy-compliant Google Play In-App Review helper.
 *
 * Prompts occasionally after meaningful completed-download milestones with strict
 * frequency capping and no pre-gate ("Do you like this app?") questions.
 */
object PlayStoreReviewHelper {
    private const val TAG = "ImdPlayReview"
    const val PACKAGE_ID = "com.intensesoftwares.intensemediadownloader"
    const val PLAY_STORE_LISTING_URL =
        "https://play.google.com/store/apps/details?id=$PACKAGE_ID"
    const val PLAY_STORE_GROUP_URL =
        "https://groups.google.com/g/intensemediadownloader"
    const val PLAY_STORE_TESTING_URL =
        "https://play.google.com/apps/testing/$PACKAGE_ID"

    const val FIRST_PROMPT_COMPLETED_DOWNLOADS = 3
    const val REPEAT_MIN_NEW_DOWNLOADS = 10
    const val COOLDOWN_MS = 30L * 24L * 60L * 60L * 1000L // 30 days
    const val MAX_AUTO_PROMPTS = 5

    /**
     * Pure eligibility check so frequency capping can be unit tested directly.
     */
    fun shouldPromptForReview(
        completedDownloads: Int,
        lastPromptAtMs: Long,
        lastPromptDownloadCount: Int,
        promptCount: Int,
        nowMs: Long,
    ): Boolean {
        if (promptCount >= MAX_AUTO_PROMPTS) return false
        if (promptCount == 0) {
            return completedDownloads >= FIRST_PROMPT_COMPLETED_DOWNLOADS
        }
        val cooledDown = nowMs >= lastPromptAtMs && (nowMs - lastPromptAtMs) >= COOLDOWN_MS
        val enoughNewDownloads = (completedDownloads - lastPromptDownloadCount) >= REPEAT_MIN_NEW_DOWNLOADS
        return cooledDown && enoughNewDownloads
    }

    /**
     * Launches Google Play's native In-App Review flow if eligible.
     * Fails silently if Google Play Services is unavailable or quota is exceeded.
     */
    fun maybeRequestInAppReview(activity: Activity, prefs: PlayStorePrefs): Boolean {
        val now = System.currentTimeMillis()
        val completed = prefs.completedDownloadsCount
        val eligible = shouldPromptForReview(
            completedDownloads = completed,
            lastPromptAtMs = prefs.lastReviewPromptAtMs,
            lastPromptDownloadCount = prefs.lastReviewPromptDownloadCount,
            promptCount = prefs.reviewPromptCount,
            nowMs = now,
        )
        if (!eligible || activity.isFinishing || activity.isDestroyed) {
            return false
        }

        // Persist prompt metadata before calling the API so we never spam retries on errors/quotas.
        prefs.recordReviewPrompt(nowMs = now, completedCount = completed)

        runCatching {
            val manager = ReviewManagerFactory.create(activity)
            manager.requestReviewFlow().addOnCompleteListener { requestTask ->
                if (!requestTask.isSuccessful) {
                    Log.d(TAG, "In-App Review request skipped: ${requestTask.exception?.javaClass?.simpleName}")
                    return@addOnCompleteListener
                }
                if (activity.isFinishing || activity.isDestroyed) return@addOnCompleteListener
                val reviewInfo = requestTask.result ?: return@addOnCompleteListener
                manager.launchReviewFlow(activity, reviewInfo).addOnCompleteListener {
                    Log.d(TAG, "In-App Review flow finished.")
                }
            }
        }.onFailure { err ->
            Log.d(TAG, "In-App Review unavailable: ${err.javaClass.simpleName}")
        }
        return true
    }

    /**
     * Opens the app's Google Play Store listing so the user can manually rate or review anytime.
     */
    fun openPlayStoreListing(context: Context): Result<Unit> = runCatching {
        val marketIntent = Intent(Intent.ACTION_VIEW, Uri.parse("market://details?id=$PACKAGE_ID")).apply {
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        try {
            context.startActivity(marketIntent)
        } catch (_: ActivityNotFoundException) {
            val webIntent = Intent(Intent.ACTION_VIEW, Uri.parse(PLAY_STORE_LISTING_URL)).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            context.startActivity(webIntent)
        }
    }
}
