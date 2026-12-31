package com.intensesoftwares.intensemediadownloader.engine

import android.content.Context
import android.os.Environment
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.File
import java.io.FileOutputStream
import java.net.InetAddress
import java.net.URI
import java.util.concurrent.TimeUnit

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

    fun outputRoot(): File {
        val base = context.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS) ?: context.filesDir
        return File(base, "IntenseMediaDownloader").apply { mkdirs() }
    }

    private fun rejectPrivateHost(url: String) {
        val host = URI(url).host ?: error("Missing URL host.")
        val addr = InetAddress.getByName(host)
        if (addr.isLoopbackAddress || addr.isSiteLocalAddress || addr.isLinkLocalAddress) {
            error("Private/local network URLs are blocked by default for safety.")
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

    fun downloadDirect(url: String, preferredName: String?, onProgress: (Int) -> Unit): File {
        rejectPrivateHost(url)
        val name = sanitizeName(
            preferredName?.takeIf { it.isNotBlank() }
                ?: URI(url).path.substringAfterLast('/').ifBlank { "download_${System.currentTimeMillis()}" },
        )
        val dest = uniqueFile(File(outputRoot(), name))
        val part = File(dest.parentFile, "${dest.name}.part")
        val existingBytes = if (part.exists()) part.length() else 0L

        val reqBuilder = Request.Builder().url(url)
        if (existingBytes > 0L) reqBuilder.header("Range", "bytes=$existingBytes-")

        client.newCall(reqBuilder.build()).execute().use { resp ->
            if (!resp.isSuccessful && resp.code != 206) {
                error("HTTP ${resp.code}: ${resp.message}")
            }
            val body = resp.body ?: error("Empty response body.")
            val append = resp.code == 206 && existingBytes > 0L
            val total = if (append) existingBytes + body.contentLength() else body.contentLength()
            var written = if (append) existingBytes else 0L

            body.byteStream().use { ins ->
                FileOutputStream(part, append).use { out ->
                    val buf = ByteArray(16 * 1024)
                    while (true) {
                        val n = ins.read(buf)
                        if (n <= 0) break
                        out.write(buf, 0, n)
                        written += n
                        if (total > 0L) {
                            onProgress(((written * 100L) / total).toInt().coerceIn(0, 99))
                        }
                    }
                }
            }
        }
        if (!part.renameTo(dest)) {
            part.copyTo(dest, overwrite = true)
            part.delete()
        }
        onProgress(100)
        return dest
    }

    fun downloadHls(url: String, onProgress: (Int) -> Unit): File {
        val info = inspectHls(url)
        if (info.isEncryptedDrm) {
            error("DRM or encrypted HLS stream detected. Intense Media Downloader does not bypass DRM.")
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

        val outFile = uniqueFile(File(outputRoot(), "hls_${System.currentTimeMillis()}.ts"))
        FileOutputStream(outFile).use { out ->
            segUrls.forEachIndexed { idx, seg ->
                client.newCall(Request.Builder().url(seg).build()).execute().use { r ->
                    if (!r.isSuccessful) error("Segment ${idx + 1} failed with HTTP ${r.code}.")
                    r.body?.byteStream()?.copyTo(out)
                }
                onProgress((((idx + 1) * 100) / segUrls.size).coerceIn(0, 99))
            }
        }
        onProgress(100)
        return outFile
    }

    private fun resolveRelative(base: String, ref: String): String =
        runCatching { URI(base).resolve(ref).toString() }.getOrDefault(ref)

    private fun sanitizeName(raw: String): String =
        raw.replace(Regex("""[\\/:*?"<>|]"""), "_").take(100).ifBlank { "download" }

    private fun uniqueFile(file: File): File {
        if (!file.exists()) return file
        val stem = file.nameWithoutExtension
        val ext = file.extension
        for (i in 2..999) {
            val name = if (ext.isNotEmpty()) "$stem ($i).$ext" else "$stem ($i)"
            val candidate = File(file.parentFile, name)
            if (!candidate.exists()) return candidate
        }
        return File(file.parentFile, "${stem}_${System.currentTimeMillis()}.$ext")
    }
}
