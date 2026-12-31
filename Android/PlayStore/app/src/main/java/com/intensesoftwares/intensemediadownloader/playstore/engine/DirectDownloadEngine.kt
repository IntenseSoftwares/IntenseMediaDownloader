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
import kotlinx.coroutines.launch
import okhttp3.OkHttpClient
import okhttp3.Request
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
        .build()

    private fun rejectPrivateHost(url: String) {
        val host = URI(url).host ?: error("Missing host.")
        val addr = InetAddress.getByName(host)
        if (addr.isLoopbackAddress || addr.isSiteLocalAddress || addr.isLinkLocalAddress) {
            error("Private/local network URLs cannot be downloaded directly.")
        }
    }

    fun inspect(url: String): Result<DirectPreview> = runCatching {
        rejectPrivateHost(url)
        val req = Request.Builder().url(url).head().build()
        client.newCall(req).execute().use { resp ->
            val type = resp.header("Content-Type").orEmpty()
            val len = resp.header("Content-Length")?.toLongOrNull() ?: -1L
            val name = URI(url).path.substringAfterLast('/').ifBlank { "download_${System.currentTimeMillis()}" }
            DirectPreview(url, name, type, len)
        }
    }

    fun download(url: String, onProgress: (Int) -> Unit): File {
        rejectPrivateHost(url)
        val dir = File(context.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS) ?: context.filesDir, "IntenseLinkDownloader")
            .apply { mkdirs() }
        val safeName = URI(url).path.substringAfterLast('/').replace(Regex("""[\\/:*?"<>|]"""), "_").take(100)
            .ifBlank { "file_${System.currentTimeMillis()}" }
        val dest = File(dir, safeName)
        client.newCall(Request.Builder().url(url).build()).execute().use { resp ->
            if (!resp.isSuccessful) error("HTTP ${resp.code}: ${resp.message}")
            val body = resp.body ?: error("Empty response.")
            val total = body.contentLength()
            var written = 0L
            body.byteStream().use { ins ->
                FileOutputStream(dest).use { out ->
                    val buf = ByteArray(16 * 1024)
                    while (true) {
                        val n = ins.read(buf)
                        if (n <= 0) break
                        out.write(buf, 0, n)
                        written += n
                        if (total > 0) onProgress(((written * 100L) / total).toInt().coerceIn(0, 99))
                    }
                }
            }
        }
        onProgress(100)
        return dest
    }
}

class DirectDownloadService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val app = application as PlayStoreApp
        val url = intent?.getStringExtra("url") ?: return START_NOT_STICKY
        val notif = app.notifications.progressNotification("Downloading…", url, 0)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(NOTIF_ID, notif, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        } else {
            startForeground(NOTIF_ID, notif)
        }
        scope.launch {
            app.setDownloadProgress(url, 2, "Downloading…")
            runCatching {
                app.engine.download(url) { pct ->
                    app.setDownloadProgress(url, pct, "$pct%")
                }
            }.onSuccess { file ->
                app.setDownloadProgress(url, 100, "Saved: ${file.name}")
                app.notifications.notifyDone("Download completed", file.name, false)
            }.onFailure { err ->
                app.setDownloadProgress(url, 0, "Failed: ${err.message}")
                app.notifications.notifyDone("Download failed", err.message ?: "Error", true)
            }
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf()
        }
        return START_NOT_STICKY
    }

    override fun onBind(intent: Intent?): IBinder? = null

    companion object {
        private const val NOTIF_ID = 5201
        fun start(context: Context, url: String) {
            ContextCompat.startForegroundService(
                context,
                Intent(context, DirectDownloadService::class.java).putExtra("url", url),
            )
        }
    }
}
