package com.intensesoftwares.intensemediadownloader.playstore.engine

import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.Environment
import android.os.IBinder
import androidx.core.content.ContextCompat
import com.intensesoftwares.intensemediadownloader.playstore.PlayStoreApp
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.ResponseBody
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileOutputStream
import java.net.InetAddress
import java.net.URI
import java.util.concurrent.TimeUnit

data class DirectPreview(
    val url: String,
    val fileName: String,
    val contentType: String,
    val contentLength: Long,
    val isDrmHls: Boolean = false,
)

class DirectDownloadEngine(private val context: Context) {
    private val client = OkHttpClient.Builder()
        .connectTimeout(15, TimeUnit.SECONDS)
        .readTimeout(60, TimeUnit.SECONDS)
        .addNetworkInterceptor { chain ->
            val req = chain.request()
            require(req.url.scheme.equals("https", ignoreCase = true)) {
                "Only HTTPS URLs are allowed for local downloads."
            }
            rejectPrivateHost(req.url.host)
            chain.proceed(req)
        }
        .build()

    private fun rejectPrivateHost(host: String) {
        require(host.isNotBlank()) { "Missing host." }
        val addresses = InetAddress.getAllByName(host)
        for (addr in addresses) {
            if (addr.isLoopbackAddress || addr.isSiteLocalAddress || addr.isLinkLocalAddress || addr.isAnyLocalAddress || addr.isMulticastAddress) {
                error("Private or local network URLs cannot be downloaded directly.")
            }
        }
    }

    private fun validateHttpsUrl(url: String): URI {
        val uri = runCatching { URI(url.trim()) }.getOrNull() ?: error("Invalid URL.")
        require(uri.scheme?.equals("https", ignoreCase = true) == true) {
            "Only HTTPS URLs are allowed for local downloads."
        }
        rejectPrivateHost(uri.host.orEmpty())
        return uri
    }

    private fun isHlsUrlOrType(url: String, contentType: String): Boolean {
        val lowerUrl = url.lowercase()
        val lowerType = contentType.lowercase()
        return lowerUrl.substringBefore('?').endsWith(".m3u8") ||
            lowerUrl.contains(".m3u8?") ||
            lowerType.contains("mpegurl")
    }

    private fun isEncryptedHlsPlaylist(text: String): Boolean = HlsPlaylistParser.isEncrypted(text)

    private fun safeFileName(uri: URI): String {
        val raw = uri.path.orEmpty().substringAfterLast('/')
        val cleaned = raw.replace(Regex("""[\\/:*?"<>|]"""), "_").trim().take(100)
        return if (cleaned.isBlank() || cleaned == "." || cleaned == "..") {
            "file_${System.currentTimeMillis()}"
        } else {
            cleaned
        }
    }

    private fun readPlaylistText(body: ResponseBody): String {
        val output = ByteArrayOutputStream()
        val input = body.byteStream()
        val buffer = ByteArray(8 * 1024)
        var total = 0
        while (true) {
            val count = input.read(buffer)
            if (count < 0) break
            total += count
            require(total <= HlsPlaylistParser.MAX_PLAYLIST_BYTES) {
                "The HLS playlist is larger than the supported 1 MB limit."
            }
            output.write(buffer, 0, count)
        }
        return String(output.toByteArray(), Charsets.UTF_8)
    }

    private fun fetchPlaylistText(url: String): String {
        return client.newCall(Request.Builder().url(url).build()).execute().use { response ->
            if (!response.isSuccessful) error("HTTP " + response.code + ": " + response.message)
            val body = response.body ?: error("Empty HLS playlist response.")
            readPlaylistText(body)
        }
    }

    private fun inspectHlsPlaylist(url: String, depth: Int = 0): Boolean {
        require(depth < 5) { "The HLS playlist has too many nested variants." }
        val text = fetchPlaylistText(url)
        if (isEncryptedHlsPlaylist(text)) return true
        return when (val playlist = HlsPlaylistParser.parse(url, text)) {
            is ParsedHlsPlaylist.Master -> inspectHlsPlaylist(playlist.selectedVariantUrl, depth + 1)
            is ParsedHlsPlaylist.Media -> false
        }
    }

    private fun resolveMediaPlaylist(
        initialUrl: String,
        initialText: String,
    ): Pair<String, ParsedHlsPlaylist.Media> {
        var playlistUrl = initialUrl
        var playlistText = initialText
        repeat(5) {
            if (isEncryptedHlsPlaylist(playlistText)) {
                error("Encrypted or DRM-protected HLS streams are not supported.")
            }
            when (val playlist = HlsPlaylistParser.parse(playlistUrl, playlistText)) {
                is ParsedHlsPlaylist.Master -> {
                    playlistUrl = playlist.selectedVariantUrl
                    playlistText = fetchPlaylistText(playlistUrl)
                }
                is ParsedHlsPlaylist.Media -> return playlistUrl to playlist
            }
        }
        error("The HLS playlist has too many nested variants.")
    }

    private fun downloadHls(
        initialUrl: String,
        initialText: String,
        directory: File,
        onProgress: (Int) -> Unit,
    ): File {
        val (_, playlist) = resolveMediaPlaylist(initialUrl, initialText)
        val originalName = safeFileName(URI(initialUrl))
        val baseName = originalName.substringBeforeLast('.', originalName).ifBlank { "download" }
        val destination = File(directory, baseName + "." + playlist.outputExtension)
        val temporary = File(directory, destination.name + ".part")
        val resources = buildList {
            playlist.initSegmentUrl?.let(::add)
            addAll(playlist.segmentUrls)
        }

        try {
            FileOutputStream(temporary).use { output ->
                resources.forEachIndexed { index, resourceUrl ->
                    client.newCall(Request.Builder().url(resourceUrl).build()).execute().use { response ->
                        if (!response.isSuccessful) error("HTTP " + response.code + ": " + response.message)
                        val body = response.body ?: error("Empty HLS media segment.")
                        body.byteStream().use { input -> input.copyTo(output, 64 * 1024) }
                    }
                    onProgress((2 + ((index + 1) * 96 / resources.size)).coerceAtMost(99))
                }
            }

            if (destination.exists() && !destination.delete()) {
                error("Could not replace the existing download.")
            }
            if (!temporary.renameTo(destination)) {
                error("Could not finalize the HLS download.")
            }
            onProgress(100)
            return destination
        } catch (error: Exception) {
            temporary.delete()
            throw error
        }
    }

    fun inspect(url: String): Result<DirectPreview> = runCatching {
        val uri = validateHttpsUrl(url)
        val headReq = Request.Builder().url(url).head().build()
        val (type, len, code) = client.newCall(headReq).execute().use { resp ->
            Triple(
                resp.header("Content-Type").orEmpty(),
                resp.header("Content-Length")?.toLongOrNull() ?: -1L,
                resp.code,
            )
        }
        val finalType = if (code == 405 && type.isBlank()) "" else type
        val isDrmHls = if (isHlsUrlOrType(url, finalType)) {
            inspectHlsPlaylist(url)
        } else {
            false
        }
        DirectPreview(url, safeFileName(uri), finalType, len, isDrmHls)
    }

    fun download(url: String, onProgress: (Int) -> Unit): File {
        val uri = validateHttpsUrl(url)
        val directory = File(
            context.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS) ?: context.filesDir,
            "IntenseLinkDownloader",
        ).apply { mkdirs() }
        val destination = File(directory, safeFileName(uri))

        client.newCall(Request.Builder().url(url).build()).execute().use { response ->
            if (!response.isSuccessful) error("HTTP " + response.code + ": " + response.message)
            val contentType = response.header("Content-Type").orEmpty()
            val body = response.body ?: error("Empty response.")
            if (isHlsUrlOrType(url, contentType)) {
                val playlistText = readPlaylistText(body)
                return downloadHls(url, playlistText, directory, onProgress)
            }

            val total = body.contentLength()
            var written = 0L
            body.byteStream().use { input ->
                FileOutputStream(destination).use { output ->
                    val buffer = ByteArray(16 * 1024)
                    while (true) {
                        val count = input.read(buffer)
                        if (count < 0) break
                        output.write(buffer, 0, count)
                        written += count
                        if (total > 0) {
                            onProgress(((written * 100L) / total).toInt().coerceIn(0, 99))
                        }
                    }
                }
            }
        }
        onProgress(100)
        return destination
    }
}

class DirectDownloadService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val app = application as PlayStoreApp
        val url = intent?.getStringExtra("url")?.trim().orEmpty()
        val notif = app.notifications.progressNotification("Downloading…", url.ifBlank { "Preparing…" }, 0)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(NOTIF_ID, notif, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        } else {
            startForeground(NOTIF_ID, notif)
        }
        if (url.isBlank() || !url.startsWith("https://", ignoreCase = true)) {
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf(startId)
            return START_NOT_STICKY
        }
        scope.launch {
            var lastNotifiedPct = -1
            app.setDownloadProgress(url, 2, "Downloading…")
            runCatching {
                app.engine.download(url) { pct ->
                    app.setDownloadProgress(url, pct, "$pct%")
                    if (pct == 100 || pct - lastNotifiedPct >= 5) {
                        lastNotifiedPct = pct
                        app.notifications.updateProgress(NOTIF_ID, "Downloading…", "$pct%", pct)
                    }
                }
            }.onSuccess { file ->
                app.setDownloadProgress(url, 100, "Saved: ${file.name}")
                app.notifications.notifyDone("Download completed", file.name, false)
            }.onFailure { err ->
                app.setDownloadProgress(url, 0, "Failed: ${err.message}")
                app.notifications.notifyDone("Download failed", err.message ?: "Error", true)
            }
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf(startId)
        }
        return START_NOT_STICKY
    }

    override fun onTimeout(startId: Int, fgsType: Int) {
        scope.cancel()
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf(startId)
    }

    override fun onDestroy() {
        scope.cancel()
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    companion object {
        private const val NOTIF_ID = 5201
        fun start(context: Context, url: String) {
            val clean = url.trim()
            if (!clean.startsWith("https://", ignoreCase = true)) return
            ContextCompat.startForegroundService(
                context,
                Intent(context, DirectDownloadService::class.java).putExtra("url", clean),
            )
        }
    }
}
