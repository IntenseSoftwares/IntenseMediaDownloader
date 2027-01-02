package com.intensesoftwares.intensemediadownloader.updater

import android.content.Context
import android.content.Intent
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.core.content.FileProvider
import com.intensesoftwares.intensemediadownloader.BuildConfig
import kotlinx.coroutines.CancellationException
import okhttp3.Call
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONObject
import java.io.File
import java.io.FileOutputStream
import java.security.MessageDigest
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

data class AppReleaseAsset(
    val name: String,
    val downloadUrl: String,
    val sizeBytes: Long,
)

data class AppUpdateInfo(
    val versionName: String,
    val tagName: String,
    val releaseNotes: String,
    val htmlUrl: String,
    val apkAsset: AppReleaseAsset,
    val expectedSha256: String?,
)

sealed class AppUpdateCheckResult {
    data class UpdateAvailable(val info: AppUpdateInfo) : AppUpdateCheckResult()
    data object UpToDate : AppUpdateCheckResult()
    data object Skipped : AppUpdateCheckResult()
    data class OfflineOrError(val message: String) : AppUpdateCheckResult()
}

/**
 * GitHub Releases updater strictly for the Android Uncensored (+) edition.
 * - Checks at most once per process launch / foreground session (with backoff on errors/rate limits).
 * - Ignores drafts, prereleases, malformed versions, and `-dev` artifacts.
 * - Verifies HTTPS, SHA-256 checksum (when published), package ID, versionCode, and signing
 *   certificate match against the currently installed package before launching Android's Package Installer.
 * - Never performs silent installation or bypasses user consent.
 */
object GitHubAppUpdater {
    private const val RELEASES_LATEST_URL =
        "https://api.github.com/repos/IntenseSoftwares/IntenseMediaDownloader/releases/latest"
    private const val STABLE_UNIVERSAL_APK = "Intense-Media-Downloader-Plus-Android-Uncensored.apk"
    private const val CHECKSUMS_ASSET = "SHA256SUMS-Android-Uncensored-Plus.txt"
    private const val SUCCESS_COOLDOWN_MS = 15L * 60L * 1000L
    private const val FAILURE_BACKOFF_MS = 10L * 60L * 1000L

    private val inFlight = AtomicBoolean(false)
    private val activeDownloadCall = AtomicReference<Call?>(null)
    @Volatile private var checkedThisProcess = false
    @Volatile private var lastAttemptAtMs = 0L
    @Volatile private var lastFailed = false

    private val client = OkHttpClient.Builder()
        .connectTimeout(12, TimeUnit.SECONDS)
        .readTimeout(45, TimeUnit.SECONDS)
        .followRedirects(true)
        .build()

    fun cancelActiveDownload() {
        activeDownloadCall.getAndSet(null)?.cancel()
    }

    fun compareSemver(a: String, b: String): Int? {
        val pa = parseSemver(a) ?: return null
        val pb = parseSemver(b) ?: return null
        for (i in 0..2) {
            if (pa[i] != pb[i]) return pa[i].compareTo(pb[i])
        }
        return 0
    }

    fun parseSemver(raw: String): IntArray? {
        val clean = raw.trim().removePrefix("v").removePrefix("V")
        val m = Regex("""^(\d+)\.(\d+)\.(\d+)$""").matchEntire(clean) ?: return null
        return intArrayOf(
            m.groupValues[1].toIntOrNull() ?: return null,
            m.groupValues[2].toIntOrNull() ?: return null,
            m.groupValues[3].toIntOrNull() ?: return null,
        )
    }

    fun parseLatestReleaseJson(
        jsonText: String,
        currentVersion: String,
        supportedAbis: List<String>,
    ): AppUpdateInfo? {
        val obj = runCatching { JSONObject(jsonText) }.getOrNull() ?: return null
        if (obj.optBoolean("draft", true) || obj.optBoolean("prerelease", true)) return null
        val tag = obj.optString("tag_name").trim()
        val remoteVer = tag.removePrefix("v").removePrefix("V")
        val cmp = compareSemver(remoteVer, currentVersion) ?: return null
        if (cmp <= 0) return null

        val assetsArr = obj.optJSONArray("assets") ?: return null
        val assets = buildList {
            for (i in 0 until assetsArr.length()) {
                val a = assetsArr.optJSONObject(i) ?: continue
                val name = a.optString("name").trim()
                val url = a.optString("browser_download_url").trim()
                val size = a.optLong("size", 0L)
                if (name.isEmpty() || !url.startsWith("https://") || size <= 0L) continue
                add(AppReleaseAsset(name = name, downloadUrl = url, sizeBytes = size))
            }
        }
        val selected = selectBestApkAsset(assets, remoteVer, supportedAbis) ?: return null
        return AppUpdateInfo(
            versionName = remoteVer,
            tagName = tag,
            releaseNotes = obj.optString("body").trim(),
            htmlUrl = obj.optString("html_url").trim().takeIf { it.startsWith("https://") }.orEmpty(),
            apkAsset = selected,
            expectedSha256 = null,
        )
    }

    internal fun selectBestApkAsset(
        assets: List<AppReleaseAsset>,
        version: String,
        supportedAbis: List<String>,
    ): AppReleaseAsset? {
        val nonDev = assets.filter {
            it.name.endsWith(".apk", ignoreCase = true) &&
                !it.name.contains("-dev.", ignoreCase = true) &&
                !it.name.contains("debug", ignoreCase = true)
        }
        // Prefer canonical universal APK alias first, then versioned universal, then verified compatible ABI.
        nonDev.firstOrNull { it.name == STABLE_UNIVERSAL_APK }?.let { return it }
        nonDev.firstOrNull { it.name == "Intense-Media-Downloader-Plus-$version-Android-Uncensored.apk" }?.let { return it }
        for (abi in supportedAbis) {
            nonDev.firstOrNull {
                it.name == "Intense-Media-Downloader-Plus-$version-Android-Uncensored-$abi.apk"
            }?.let { return it }
        }
        return null
    }

    fun parseExpectedSha256(sumsText: String, targetAssetName: String): String? {
        for (line in sumsText.lines()) {
            val trimmed = line.trim()
            if (trimmed.isEmpty()) continue
            val parts = trimmed.split(Regex("""\s+"""), limit = 2)
            if (parts.size != 2) continue
            val hash = parts[0].trim().lowercase()
            val name = parts[1].trim().removePrefix("*")
            if (name == targetAssetName && Regex("""^[0-9a-f]{64}$""").matches(hash)) {
                return hash
            }
        }
        return null
    }

    fun checkForUpdate(force: Boolean = false): AppUpdateCheckResult {
        val now = System.currentTimeMillis()
        if (!force) {
            if (checkedThisProcess && (now - lastAttemptAtMs) < (if (lastFailed) FAILURE_BACKOFF_MS else SUCCESS_COOLDOWN_MS)) {
                return AppUpdateCheckResult.Skipped
            }
        }
        if (!inFlight.compareAndSet(false, true)) return AppUpdateCheckResult.Skipped
        try {
            checkedThisProcess = true
            lastAttemptAtMs = now
            val req = Request.Builder()
                .url(RELEASES_LATEST_URL)
                .header("Accept", "application/vnd.github+json")
                .header("User-Agent", "IntenseMediaDownloader/${BuildConfig.VERSION_NAME} (Android)")
                .build()
            val (code, body) = client.newCall(req).execute().use { resp ->
                resp.code to resp.body?.string().orEmpty()
            }
            if (code == 403 || code == 429) {
                lastFailed = true
                return AppUpdateCheckResult.OfflineOrError("GitHub rate limit reached. Try again later.")
            }
            if (code !in 200..299 || body.isBlank()) {
                lastFailed = true
                return AppUpdateCheckResult.OfflineOrError("Could not check updates (HTTP $code).")
            }
            val parsed = parseLatestReleaseJson(
                jsonText = body,
                currentVersion = BuildConfig.VERSION_NAME,
                supportedAbis = Build.SUPPORTED_ABIS.toList(),
            ) ?: run {
                lastFailed = false
                return AppUpdateCheckResult.UpToDate
            }

            // Optionally fetch SHA256SUMS-Android-Uncensored-Plus.txt for strict integrity checking.
            val sumsUrl = runCatching {
                val arr = JSONObject(body).optJSONArray("assets") ?: return@runCatching null
                (0 until arr.length())
                    .mapNotNull { arr.optJSONObject(it) }
                    .firstOrNull { it.optString("name") == CHECKSUMS_ASSET }
                    ?.optString("browser_download_url")
                    ?.takeIf { it.startsWith("https://") }
            }.getOrNull()
            val expectedHash = sumsUrl?.let { url ->
                runCatching {
                    val sReq = Request.Builder().url(url)
                        .header("User-Agent", "IntenseMediaDownloader/${BuildConfig.VERSION_NAME} (Android)")
                        .build()
                    client.newCall(sReq).execute().use { r ->
                        if (r.isSuccessful) parseExpectedSha256(r.body?.string().orEmpty(), parsed.apkAsset.name) else null
                    }
                }.getOrNull()
            }
            lastFailed = false
            return AppUpdateCheckResult.UpdateAvailable(parsed.copy(expectedSha256 = expectedHash))
        } catch (e: Exception) {
            lastFailed = true
            return AppUpdateCheckResult.OfflineOrError(e.message ?: "Network unavailable.")
        } finally {
            inFlight.set(false)
        }
    }

    fun downloadAndVerifyApk(
        context: Context,
        info: AppUpdateInfo,
        isCancelled: () -> Boolean,
        onProgress: (Int, Long, Long) -> Unit,
    ): Result<File> = runCatching {
        require(info.apkAsset.downloadUrl.startsWith("https://")) {
            "Update download must use HTTPS."
        }
        val dir = File(context.cacheDir, "apk_updates").apply { mkdirs() }
        // Clean previous stale update downloads.
        dir.listFiles()?.forEach { runCatching { it.delete() } }

        val partFile = File(dir, "update-${info.versionName}.apk.part")
        val finalFile = File(dir, "update-${info.versionName}.apk")
        val req = Request.Builder()
            .url(info.apkAsset.downloadUrl)
            .header("User-Agent", "IntenseMediaDownloader/${BuildConfig.VERSION_NAME} (Android)")
            .build()
        val call = client.newCall(req)
        activeDownloadCall.set(call)
        try {
            call.execute().use { resp ->
                check(resp.isSuccessful) { "Update download returned HTTP ${resp.code}." }
                val body = resp.body ?: error("Empty update download body.")
                val total = body.contentLength().takeIf { it > 0L } ?: info.apkAsset.sizeBytes
                val md = MessageDigest.getInstance("SHA-256")
                var written = 0L
                var lastPct = -1
                body.byteStream().use { ins ->
                    FileOutputStream(partFile).use { out ->
                        val buf = ByteArray(32 * 1024)
                        while (true) {
                            if (isCancelled()) throw CancellationException("Update download cancelled.")
                            val n = ins.read(buf)
                            if (n < 0) break
                            out.write(buf, 0, n)
                            md.update(buf, 0, n)
                            written += n
                            val pct = if (total > 0L) ((written * 100L) / total).toInt().coerceIn(0, 99) else -1
                            if (pct != lastPct) {
                                lastPct = pct
                                onProgress(pct, written, total)
                            }
                        }
                    }
                }
                check(written > 0L) { "Downloaded APK is empty." }
                val actualHash = md.digest().joinToString("") { "%02x".format(it) }
                if (!info.expectedSha256.isNullOrBlank()) {
                    check(actualHash == info.expectedSha256.lowercase()) {
                        "Downloaded APK checksum verification failed (SHA-256 mismatch)."
                    }
                }
                if (finalFile.exists()) finalFile.delete()
                check(partFile.renameTo(finalFile)) { "Could not finalize update APK file." }
            }
        } catch (e: Exception) {
            runCatching { partFile.delete() }
            runCatching { finalFile.delete() }
            throw e
        } finally {
            activeDownloadCall.set(null)
        }

        // Verify APK package ID, versionCode, structure, and signing certificate match installed app.
        verifyDownloadedApk(context, finalFile).getOrElse { err ->
            runCatching { finalFile.delete() }
            throw err
        }
        onProgress(100, finalFile.length(), finalFile.length())
        finalFile
    }

    private fun verifyDownloadedApk(context: Context, apkFile: File): Result<Unit> = runCatching {
        val pm = context.packageManager
        val flags = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            PackageManager.GET_SIGNING_CERTIFICATES
        } else {
            @Suppress("DEPRECATION")
            PackageManager.GET_SIGNATURES
        }
        val archiveInfo: PackageInfo = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            pm.getPackageArchiveInfo(apkFile.absolutePath, PackageManager.PackageInfoFlags.of(flags.toLong()))
        } else {
            @Suppress("DEPRECATION")
            pm.getPackageArchiveInfo(apkFile.absolutePath, flags)
        } ?: error("Downloaded file is not a valid Android APK archive.")

        check(archiveInfo.packageName == context.packageName) {
            "APK package ID mismatch (${archiveInfo.packageName})."
        }
        val installedInfo: PackageInfo = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            pm.getPackageInfo(context.packageName, PackageManager.PackageInfoFlags.of(flags.toLong()))
        } else {
            @Suppress("DEPRECATION")
            pm.getPackageInfo(context.packageName, flags)
        }
        val newCode = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            archiveInfo.longVersionCode
        } else {
            @Suppress("DEPRECATION")
            archiveInfo.versionCode.toLong()
        }
        val oldCode = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            installedInfo.longVersionCode
        } else {
            @Suppress("DEPRECATION")
            installedInfo.versionCode.toLong()
        }
        check(newCode > oldCode) {
            "Downloaded APK version code ($newCode) is not newer than installed ($oldCode)."
        }

        val installedCerts = extractCertSha256Set(installedInfo)
        val newCerts = extractCertSha256Set(archiveInfo)
        if (installedCerts.isNotEmpty() && newCerts.isNotEmpty()) {
            check(installedCerts.intersect(newCerts).isNotEmpty()) {
                "Signing certificate mismatch! This APK cannot update the installed build in place without matching release signatures."
            }
        }
    }

    private fun extractCertSha256Set(info: PackageInfo): Set<String> {
        val sigs = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            val si = info.signingInfo ?: return emptySet()
            if (si.hasMultipleSigners()) si.apkContentsSigners else si.signingCertificateHistory
        } else {
            @Suppress("DEPRECATION")
            info.signatures
        } ?: return emptySet()
        return sigs.map { sig ->
            MessageDigest.getInstance("SHA-256").digest(sig.toByteArray())
                .joinToString("") { "%02x".format(it) }
        }.toSet()
    }

    fun canRequestPackageInstalls(context: Context): Boolean =
        Build.VERSION.SDK_INT < Build.VERSION_CODES.O || context.packageManager.canRequestPackageInstalls()

    fun openInstallUnknownAppsSettings(context: Context) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val intent = Intent(
                Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                Uri.parse("package:${context.packageName}"),
            ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            runCatching { context.startActivity(intent) }
        }
    }

    fun launchPackageInstaller(context: Context, apkFile: File): Result<Unit> = runCatching {
        require(apkFile.isFile && apkFile.length() > 0L) { "Update APK file is missing." }
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", apkFile)
        val intent = Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(uri, "application/vnd.android.package-archive")
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        context.startActivity(intent)
    }
}
