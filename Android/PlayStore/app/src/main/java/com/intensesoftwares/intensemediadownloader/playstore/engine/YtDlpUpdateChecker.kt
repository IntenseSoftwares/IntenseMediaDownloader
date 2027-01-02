package com.intensesoftwares.intensemediadownloader.playstore.engine

import android.content.Context
import com.intensesoftwares.intensemediadownloader.playstore.BuildConfig
import com.intensesoftwares.intensemediadownloader.playstore.data.PlayStorePrefs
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

    fun checkIfNeeded(context: Context, prefs: PlayStorePrefs, ytDlpEngine: YtDlpEngine, force: Boolean = false): YtDlpUpdateState {
        val now = System.currentTimeMillis()
        val appVer = BuildConfig.VERSION_NAME
        if (!force && prefs.ytDlpCheckedAppVersion == appVer && (now - prefs.ytDlpLastCheckAtMs) < RECHECK_INTERVAL_MS) {
            val cachedLatest = prefs.ytDlpLatestVersion
            val cachedInstalled = prefs.ytDlpInstalledVersion
            val avail = cachedInstalled != null && cachedLatest != null && isVersionNewer(cachedLatest, cachedInstalled)
            val dismissed = prefs.ytDlpDismissedVersion == cachedLatest
            return YtDlpUpdateState(cachedInstalled, cachedLatest, avail && !dismissed, cachedInstalled.isNullOrBlank(), dismissed)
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

    fun markUpdateCompleted(context: Context, prefs: PlayStorePrefs) {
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
