package com.intensesoftwares.intensemediadownloader.engine

import android.content.Context
import android.graphics.BitmapFactory
import android.media.MediaMetadataRetriever
import com.intensesoftwares.intensemediadownloader.model.DownloadJob
import com.intensesoftwares.intensemediadownloader.model.MediaMode
import com.intensesoftwares.intensemediadownloader.model.RouteKind
import com.yausername.ffmpeg.FFmpeg
import com.yausername.youtubedl_android.YoutubeDL
import com.yausername.youtubedl_android.YoutubeDLRequest
import okhttp3.OkHttpClient
import okhttp3.Request
import java.io.File
import java.util.concurrent.TimeUnit
import kotlin.coroutines.cancellation.CancellationException

internal data class YtDlpCommandPlan(
    val targetInput: String,
    val options: List<Pair<String, String?>>,
)

internal data class DirectDownloadResult(
    val published: PublishedMedia,
    val artworkWarning: String? = null,
)

internal object YtDlpRequestPlanner {
    private val COVER_ART_FORMATS = setOf("mp3", "m4a", "opus", "flac")

    fun buildPlan(
        job: DownloadJob,
        tempDir: File,
        embedThumbnail: Boolean = false,
    ): YtDlpCommandPlan {
        if (job.directAudio) {
            if (job.route == RouteKind.SPOTIFY) {
                error(UrlClassifier.DIRECT_SPOTIFY_UNSUPPORTED_MESSAGE)
            }
            val fmt = job.outputFormat.lowercase().ifBlank { "mp3" }
            val safeFmt = if (fmt in setOf("mp3", "m4a", "opus", "flac", "wav")) fmt else "mp3"
            val titleStem = DirectAudioMetadata.escapeYtDlpTemplate(
                DirectAudioMetadata.sanitizeTitleOnlyStem(job.title, "Direct Audio"),
            )
            val opts = mutableListOf<Pair<String, String?>>(
                "--no-playlist" to null,
                "--no-mtime" to null,
                "-f" to "bestaudio/best",
                "-o" to File(tempDir, "$titleStem.%(ext)s").absolutePath,
                "-x" to null,
                "--audio-format" to safeFmt,
                "--audio-quality" to "0",
                "--embed-metadata" to null,
            )
            if (embedThumbnail && safeFmt in COVER_ART_FORMATS) {
                opts.add("--embed-thumbnail" to null)
                opts.add("--convert-thumbnails" to "jpg")
            }
            return YtDlpCommandPlan(targetInput = job.url, options = opts)
        }

        val targetInput = if (job.route == RouteKind.SPOTIFY) {
            SpotifyResolver.resolvePublicTrack(job.url).getOrThrow().ytmSearchQuery
        } else {
            job.url
        }
        val opts = mutableListOf<Pair<String, String?>>(
            "--no-mtime" to null,
            "-o" to File(tempDir, "%(title).120s.%(ext)s").absolutePath,
        )
        if (job.mode == MediaMode.AUDIO || job.route == RouteKind.SPOTIFY || job.route == RouteKind.YOUTUBE_MUSIC) {
            val fmt = job.outputFormat.lowercase().ifBlank { "mp3" }
            opts.add("-x" to null)
            opts.add("--audio-format" to if (fmt in setOf("mp3", "m4a", "opus", "flac", "wav")) fmt else "mp3")
            opts.add("--audio-quality" to "0")
            opts.add("--embed-metadata" to null)
        } else {
            val q = job.qualityHint.toIntOrNull()
            if (q != null && q > 0) {
                opts.add("-f" to "bv*[height<=$q]+ba/b[height<=$q]/best")
            } else {
                opts.add("-f" to "bv*+ba/best")
            }
            val container = job.outputFormat.lowercase()
            if (container in setOf("mp4", "mkv", "webm")) {
                opts.add("--merge-output-format" to container)
            }
        }
        return YtDlpCommandPlan(targetInput = targetInput, options = opts)
    }
}

class YtDlpEngine(private val context: Context) {
    @Volatile
    private var initialized = false
    private val thumbClient: OkHttpClient = OkHttpClient.Builder()
        .connectTimeout(15, TimeUnit.SECONDS)
        .readTimeout(20, TimeUnit.SECONDS)
        .followRedirects(true)
        .addNetworkInterceptor { chain ->
            val req = chain.request()
            if (!DirectAudioMetadata.isPublicAddress(req.url.host)) {
                throw java.io.IOException("Blocked non-public thumbnail host.")
            }
            chain.proceed(req)
        }
        .build()

    fun ensureInitialized() {
        if (initialized) return
        synchronized(this) {
            if (!initialized) {
                YoutubeDL.getInstance().init(context.applicationContext)
                runCatching { FFmpeg.getInstance().init(context.applicationContext) }
                initialized = true
            }
        }
    }

    fun updateYtDlp(): Result<String> = runCatching {
        ensureInitialized()
        val status = YoutubeDL.getInstance().updateYoutubeDL(
            context.applicationContext,
            YoutubeDL.UpdateChannel._STABLE,
        )
        status?.name ?: "ALREADY_UP_TO_DATE"
    }

    fun cancel(jobId: String) {
        runCatching { YoutubeDL.getInstance().destroyProcessById(jobId) }
    }

    /**
     * Metadata-only inspection against the exact user-submitted URL (`--no-playlist`, `--skip-download`).
     * Never performs song matching, search, or URL replacement.
     */
    fun inspectDirectAudioMetadata(jobId: String, exactUrl: String): Result<DirectSourceMetadata> = runCatching {
        ensureInitialized()
        val req = YoutubeDLRequest(exactUrl).apply {
            addOption("--dump-single-json")
            addOption("--skip-download")
            addOption("--no-playlist")
            addOption("--no-warnings")
            addOption("--no-color")
            addOption("--socket-timeout", "15")
        }
        val response = YoutubeDL.getInstance().execute(req, "${jobId}_meta")
        check(response.exitCode == 0 && !response.out.isNullOrBlank()) {
            val detail = DirectAudioMetadata.redactUrlForLog(response.err?.take(180).orEmpty())
            if (detail.isNotBlank()) "Metadata inspection failed: $detail" else "Metadata inspection returned no data."
        }
        DirectAudioMetadata.parseYtDlpMetadataJson(response.out.orEmpty())
            ?: error("Could not parse source metadata JSON.")
    }

    /**
     * Fetch, validate, and cache the exact source thumbnail image for UI display and cover art.
     * Preserves landscape aspect ratio without cropping. Enforces a 15 MB size limit and SSRF safety.
     */
    fun cacheDirectAudioThumbnail(jobId: String, thumbnailUrl: String): Result<File> = runCatching {
        require(DirectAudioMetadata.isValidThumbnailHttpUrl(thumbnailUrl)) {
            "Source thumbnail URL is invalid."
        }
        val host = java.net.URI(thumbnailUrl).host.orEmpty()
        require(DirectAudioMetadata.isPublicAddress(host)) {
            "Blocked non-public source thumbnail host."
        }
        val req = Request.Builder()
            .url(thumbnailUrl)
            .header("Accept", "image/jpeg,image/png,image/webp,image/*;q=0.8")
            .build()
        val bytes = thumbClient.newCall(req).execute().use { resp ->
            check(resp.isSuccessful) { "Thumbnail returned HTTP ${resp.code}." }
            val ct = resp.header("Content-Type")
            val body = resp.body ?: error("Thumbnail body was empty.")
            val maxBytes = 15L * 1024L * 1024L
            if (body.contentLength() > maxBytes) error("Source thumbnail exceeds 15 MB limit.")
            val out = java.io.ByteArrayOutputStream()
            body.byteStream().use { ins ->
                val buf = ByteArray(16 * 1024)
                var total = 0L
                while (true) {
                    val n = ins.read(buf)
                    if (n < 0) break
                    total += n
                    check(total <= maxBytes) { "Source thumbnail exceeds 15 MB limit." }
                    out.write(buf, 0, n)
                }
            }
            val raw = out.toByteArray()
            check(DirectAudioMetadata.looksLikeRasterImage(raw, ct)) {
                "Source thumbnail response was not a valid raster image."
            }
            raw
        }
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
        check(bounds.outWidth >= 64 && bounds.outHeight >= 64) {
            "Source thumbnail dimensions are too small (${bounds.outWidth}x${bounds.outHeight})."
        }
        val dir = File(context.filesDir, "direct_artwork").apply { mkdirs() }
        val safeId = jobId.replace(Regex("""[^a-zA-Z0-9_-]"""), "_").take(48)
        val outFile = File(dir, "$safeId.img")
        outFile.writeBytes(bytes)
        outFile
    }

    internal fun downloadWithOptions(
        job: DownloadJob,
        embedThumbnail: Boolean,
        isCancelled: () -> Boolean = { false },
        onProgress: (Int, String) -> Unit,
    ): DirectDownloadResult {
        ensureInitialized()
        val tempDir = MediaStorageHelper.tempWorkDir(context, job.id)
        try {
            var artworkWarning: String? = null
            var response = runExecute(job, tempDir, embedThumbnail, onProgress)
            if (isCancelled()) throw CancellationException("Download cancelled.")
            if (response.exitCode != 0 && job.directAudio && embedThumbnail) {
                val errLow = response.err.orEmpty().lowercase()
                if (errLow.contains("thumbnail") || errLow.contains("cover") || errLow.contains("embed")) {
                    artworkWarning = "Audio downloaded, but cover artwork could not be embedded."
                    tempDir.listFiles()?.forEach { f ->
                        if (f.name.endsWith(".jpg", true) || f.name.endsWith(".webp", true) || f.name.endsWith(".png", true)) {
                            runCatching { f.delete() }
                        }
                    }
                    response = runExecute(job, tempDir, embedThumbnail = false, onProgress = onProgress)
                    if (isCancelled()) throw CancellationException("Download cancelled.")
                }
            }
            check(response.exitCode == 0) {
                response.err?.take(300)?.ifBlank { null } ?: "yt-dlp failed (exit ${response.exitCode})."
            }
            val produced = tempDir.listFiles()
                ?.filter {
                    it.isFile &&
                        !it.name.endsWith(".part") &&
                        !it.name.endsWith(".ytdl") &&
                        !it.name.endsWith(".temp") &&
                        !it.name.endsWith(".jpg", true) &&
                        !it.name.endsWith(".jpeg", true) &&
                        !it.name.endsWith(".png", true) &&
                        !it.name.endsWith(".webp", true)
                }
                ?.maxByOrNull { it.lastModified() }
                ?: error("Download finished but no output file was produced.")

            // Verify converted audio duration was preserved against source duration when known.
            if (job.directAudio && job.durationSeconds != null) {
                val outDurSec = probeDurationSeconds(produced)
                DirectAudioMetadata.verifyDurationPreserved(job.durationSeconds, outDurSec, job.outputFormat).getOrThrow()
            }

            val published = MediaStorageHelper.publishFile(
                context = context,
                sourceFile = produced,
                subfolder = MediaStorageHelper.categoryFolder(job.route),
                preferredName = produced.name,
            )
            onProgress(100, "Saved to ${published.relativePath}")
            return DirectDownloadResult(published = published, artworkWarning = artworkWarning)
        } finally {
            runCatching { tempDir.deleteRecursively() }
        }
    }

    fun download(
        job: DownloadJob,
        isCancelled: () -> Boolean = { false },
        onProgress: (Int, String) -> Unit,
    ): PublishedMedia = downloadWithOptions(job, embedThumbnail = false, isCancelled = isCancelled, onProgress = onProgress).published

    private fun runExecute(
        job: DownloadJob,
        tempDir: File,
        embedThumbnail: Boolean,
        onProgress: (Int, String) -> Unit,
    ): com.yausername.youtubedl_android.YoutubeDLResponse {
        val plan = YtDlpRequestPlanner.buildPlan(job, tempDir, embedThumbnail = embedThumbnail)
        val req = YoutubeDLRequest(plan.targetInput).apply {
            for ((flag, value) in plan.options) {
                if (value != null) addOption(flag, value) else addOption(flag)
            }
        }
        return YoutubeDL.getInstance().execute(req, job.id) { progress, _, line ->
            val pct = progress.toInt().coerceIn(0, 95)
            onProgress(pct, line ?: "Downloading…")
        }
    }

    private fun probeDurationSeconds(file: File): Double? = runCatching {
        val mmr = MediaMetadataRetriever()
        try {
            mmr.setDataSource(file.absolutePath)
            mmr.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)?.toLongOrNull()?.div(1000.0)
        } finally {
            mmr.release()
        }
    }.getOrNull()

    companion object {
        fun cachedThumbnailFile(context: Context, jobId: String): File {
            val safeId = jobId.replace(Regex("""[^a-zA-Z0-9_-]"""), "_").take(48)
            return File(File(context.filesDir, "direct_artwork"), "$safeId.img")
        }
    }
}
