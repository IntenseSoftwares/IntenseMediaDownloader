package com.intensesoftwares.intensemediadownloader.engine

import android.content.Context
import com.intensesoftwares.intensemediadownloader.BuildConfig
import com.intensesoftwares.intensemediadownloader.data.PreferencesStore
import com.yausername.youtubedl_android.YoutubeDL
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONObject
import java.util.concurrent.TimeUnit

data class YtDlpUpdateState(
    val installedVersion: String? = null,
    val latestVersion: String? = null,
    val updateAvailable: Boolean = false,
    val isMissing: Boolean = false,
    val dismissed: Boolean = false,
    val error: String? = null,
)

/**
 * Checks whether the bundled yt-dlp engine is installed and up to date on first launch /
 * app upgrade, persisting the check timestamp and dismissed/completed version so users are
 * not repeatedly nagged after updating or choosing to continue with the current version.
 */
object YtDlpUpdateChecker {
    private const val YTDLP_LATEST_API =
        "https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest"
    private const val RECHECK_INTERVAL_MS = 7L * 24L * 60L * 60L * 1000L

    private val client = OkHttpClient.Builder()
        .connectTimeout(10, TimeUnit.SECONDS)
        .readTimeout(15, TimeUnit.SECONDS)
        .build()

    fun isVersionNewer(latest: String, installed: String): Boolean {
        val la = latest.trim().removePrefix("v").split('.').map { it.toIntOrNull() ?: return false }
        val ia = installed.trim().removePrefix("v").split('.').map { it.toIntOrNull() ?: return false }
        val len = maxOf(la.size, ia.size)
        for (i in 0 until len) {
            val l = la.getOrElse(i) { 0 }
            val r = ia.getOrElse(i) { 0 }
            if (l != r) return l > r
        }
        return false
    }

    fun checkIfNeeded(context: Context, prefs: PreferencesStore, ytDlpEngine: YtDlpEngine, force: Boolean = false): YtDlpUpdateState {
        val now = System.currentTimeMillis()
        val appVer = BuildConfig.VERSION_NAME
        val lastAppVer = prefs.ytDlpCheckedAppVersion
        val lastCheckAt = prefs.ytDlpLastCheckAtMs
        if (!force && lastAppVer == appVer && (now - lastCheckAt) < RECHECK_INTERVAL_MS) {
            val cachedLatest = prefs.ytDlpLatestVersion
            val cachedInstalled = prefs.ytDlpInstalledVersion
            val avail = cachedInstalled != null && cachedLatest != null && isVersionNewer(cachedLatest, cachedInstalled)
            val dismissed = prefs.ytDlpDismissedVersion == cachedLatest
            return YtDlpUpdateState(
                installedVersion = cachedInstalled,
                latestVersion = cachedLatest,
                updateAvailable = avail && !dismissed,
                isMissing = cachedInstalled.isNullOrBlank(),
                dismissed = dismissed,
            )
        }

        val installed = runCatching {
            ytDlpEngine.ensureInitialized()
            YoutubeDL.getInstance().version(context.applicationContext)?.trim()
        }.getOrNull()
        val missing = installed.isNullOrBlank()

        val latest = runCatching {
            val req = Request.Builder()
                .url(YTDLP_LATEST_API)
                .header("Accept", "application/vnd.github+json")
                .header("User-Agent", "IntenseMediaDownloader/${BuildConfig.VERSION_NAME} (Android)")
                .build()
            client.newCall(req).execute().use { resp ->
                if (!resp.isSuccessful) return@use null
                val obj = JSONObject(resp.body?.string().orEmpty())
                if (obj.optBoolean("draft", false) || obj.optBoolean("prerelease", false)) null
                else obj.optString("tag_name").trim().ifBlank { null }
            }
        }.getOrNull()

        prefs.ytDlpCheckedAppVersion = appVer
        prefs.ytDlpLastCheckAtMs = now
        if (!installed.isNullOrBlank()) prefs.ytDlpInstalledVersion = installed
        if (!latest.isNullOrBlank()) prefs.ytDlpLatestVersion = latest

        val avail = missing || (latest != null && isVersionNewer(latest, installed))
        val dismissed = !missing && latest != null && prefs.ytDlpDismissedVersion == latest
        return YtDlpUpdateState(
            installedVersion = installed,
            latestVersion = latest,
            updateAvailable = avail && !dismissed,
            isMissing = missing,
            dismissed = dismissed,
            error = if (latest == null) "Could not check latest yt-dlp version (offline or rate limited)." else null,
        )
    }

    fun markUpdateCompleted(context: Context, prefs: PreferencesStore) {
        val ver = runCatching { YoutubeDL.getInstance().version(context.applicationContext)?.trim() }.getOrNull()
        if (!ver.isNullOrBlank()) {
            prefs.ytDlpInstalledVersion = ver
            prefs.ytDlpDismissedVersion = ver
        } else {
            prefs.ytDlpDismissedVersion = prefs.ytDlpLatestVersion
        }
        prefs.ytDlpLastCheckAtMs = System.currentTimeMillis()
        prefs.ytDlpCheckedAppVersion = BuildConfig.VERSION_NAME
    }
}
