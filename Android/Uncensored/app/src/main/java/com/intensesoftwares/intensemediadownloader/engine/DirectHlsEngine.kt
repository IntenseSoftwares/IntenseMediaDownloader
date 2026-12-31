package com.intensesoftwares.intensemediadownloader.engine

import android.content.Context
import com.intensesoftwares.intensemediadownloader.model.RouteKind
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.File
import java.io.FileOutputStream
import java.net.InetAddress
import java.net.URI
import java.util.concurrent.TimeUnit
import kotlin.coroutines.cancellation.CancellationException

data class HlsInspectInfo(
    val isMaster: Boolean,
    val isEncryptedDrm: Boolean,
    val variants: List<String>,
    val segmentCount: Int,
)

class DirectHlsEngine(private val context: Context) {
    private val client = OkHttpClient.Builder()
        .connectTimeout(20, TimeUnit.SECONDS)
        .readTimeout(60, TimeUnit.SECONDS)
        .followRedirects(true)
        .build()

    private fun rejectPrivateHost(url: String) {
        val host = URI(url).host ?: error("Missing URL host.")
        val addresses = InetAddress.getAllByName(host)
        for (addr in addresses) {
            if (addr.isLoopbackAddress || addr.isSiteLocalAddress || addr.isLinkLocalAddress || addr.isAnyLocalAddress) {
                error("Private/local network URLs are blocked by default for safety.")
            }
        }
    }

    fun inspectHls(url: String): HlsInspectInfo {
        rejectPrivateHost(url)
        val req = Request.Builder().url(url).build()
        val body = client.newCall(req).execute().use { resp ->
            if (!resp.isSuccessful) error("HTTP ${resp.code} fetching HLS playlist.")
            resp.body?.string().orEmpty()
        }
        val drm = body.contains("METHOD=SAMPLE-AES", true) ||
            body.contains("com.widevine", true) ||
            body.contains("com.apple.streamingkeydelivery", true) ||
            body.contains("METHOD=AES-128", true)
        val isMaster = body.contains("#EXT-X-STREAM-INF", true)
        val lines = body.lines().map { it.trim() }
        val variants = mutableListOf<String>()
        val segments = mutableListOf<String>()
        for (i in lines.indices) {
            val l = lines[i]
            if (isMaster && l.startsWith("#EXT-X-STREAM-INF", true)) {
                val next = lines.getOrNull(i + 1)
                if (!next.isNullOrBlank() && !next.startsWith("#")) {
                    variants.add(resolveRelative(url, next))
                }
            } else if (!isMaster && l.isNotEmpty() && !l.startsWith("#")) {
                segments.add(resolveRelative(url, l))
            }
        }
        return HlsInspectInfo(isMaster, drm, variants, segments.size)
    }

    fun downloadDirect(
        jobId: String,
        url: String,
        preferredName: String?,
        isCancelled: () -> Boolean = { false },
        onProgress: (Int) -> Unit,
    ): PublishedMedia {
        rejectPrivateHost(url)
        val urlLeaf = runCatching { URI(url).path.orEmpty().substringAfterLast('/') }.getOrDefault("")
        val baseName = preferredName?.takeIf { it.isNotBlank() && !it.endsWith(" item") }
            ?: urlLeaf.ifBlank { "download_${System.currentTimeMillis()}" }
        val tempDir = MediaStorageHelper.tempWorkDir(context, jobId)
        val name = MediaStorageHelper.sanitizeFileName(baseName)
        val part = File(tempDir, "$name.part")
        val existingBytes = if (part.exists()) part.length() else 0L

        val reqBuilder = Request.Builder().url(url)
        if (existingBytes > 0L) reqBuilder.header("Range", "bytes=$existingBytes-")

        var contentTypeHint: String? = null
        try {
            client.newCall(reqBuilder.build()).execute().use { resp ->
                if (!resp.isSuccessful && resp.code != 206) {
                    error("HTTP ${resp.code}: ${resp.message}")
                }
                contentTypeHint = resp.header("Content-Type")
                val body = resp.body ?: error("Empty response body.")
                val append = resp.code == 206 && existingBytes > 0L
                val total = if (append) existingBytes + body.contentLength() else body.contentLength()
                var written = if (append) existingBytes else 0L

                body.byteStream().use { ins ->
                    FileOutputStream(part, append).use { out ->
                        val buf = ByteArray(16 * 1024)
                        while (true) {
                            if (isCancelled()) throw CancellationException("Download cancelled.")
                            val n = ins.read(buf)
                            if (n <= 0) break
                            out.write(buf, 0, n)
                            written += n
                            if (total > 0L) {
                                onProgress(((written * 100L) / total).toInt().coerceIn(0, 95))
                            }
                        }
                    }
                }
            }
            if (isCancelled()) throw CancellationException("Download cancelled.")
            val published = MediaStorageHelper.publishFile(
                context = context,
                sourceFile = part,
                subfolder = MediaStorageHelper.categoryFolder(RouteKind.DIRECT),
                preferredName = name,
                mimeHint = contentTypeHint,
            )
            onProgress(100)
            return published
        } finally {
            runCatching { tempDir.deleteRecursively() }
        }
    }

    fun downloadHls(
        jobId: String,
        url: String,
        isCancelled: () -> Boolean = { false },
        onProgress: (Int) -> Unit,
    ): PublishedMedia {
        val info = inspectHls(url)
        if (info.isEncryptedDrm) {
            error("DRM or encrypted HLS stream detected. Intense Media Downloader + does not bypass DRM.")
        }
        val mediaUrl = if (info.isMaster) {
            info.variants.firstOrNull() ?: error("No playable variant found in HLS master playlist.")
        } else {
            url
        }
        val mediaText = client.newCall(Request.Builder().url(mediaUrl).build()).execute().use { r ->
            if (!r.isSuccessful) error("HTTP ${r.code} loading HLS media playlist.")
            r.body?.string().orEmpty()
        }
        val segUrls = mediaText.lines()
            .map { it.trim() }
            .filter { it.isNotEmpty() && !it.startsWith("#") }
            .map { resolveRelative(mediaUrl, it) }
        if (segUrls.isEmpty()) error("No media segments found in HLS playlist.")

        val tempDir = MediaStorageHelper.tempWorkDir(context, jobId)
        val fileName = "hls_${System.currentTimeMillis()}.ts"
        val tempFile = File(tempDir, fileName)
        try {
            FileOutputStream(tempFile).use { out ->
                segUrls.forEachIndexed { idx, seg ->
                    if (isCancelled()) throw CancellationException("Download cancelled.")
                    client.newCall(Request.Builder().url(seg).build()).execute().use { r ->
                        if (!r.isSuccessful) error("Segment ${idx + 1} failed with HTTP ${r.code}.")
                        r.body?.byteStream()?.copyTo(out)
                    }
                    onProgress((((idx + 1) * 95) / segUrls.size).coerceIn(0, 95))
                }
            }
            if (isCancelled()) throw CancellationException("Download cancelled.")
            val published = MediaStorageHelper.publishFile(
                context = context,
                sourceFile = tempFile,
                subfolder = MediaStorageHelper.categoryFolder(RouteKind.M3U8),
                preferredName = fileName,
                mimeHint = "video/mp2t",
            )
            onProgress(100)
            return published
        } finally {
            runCatching { tempDir.deleteRecursively() }
        }
    }

    private fun resolveRelative(base: String, ref: String): String =
        runCatching { URI(base).resolve(ref).toString() }.getOrDefault(ref)
}
