package com.intensesoftwares.intensemediadownloader.engine

import android.content.Context
import com.intensesoftwares.intensemediadownloader.model.DownloadJob
import com.intensesoftwares.intensemediadownloader.model.MediaMode
import com.intensesoftwares.intensemediadownloader.model.RouteKind
import com.yausername.ffmpeg.FFmpeg
import com.yausername.youtubedl_android.YoutubeDL
import com.yausername.youtubedl_android.YoutubeDLRequest
import java.io.File
import kotlin.coroutines.cancellation.CancellationException

internal data class YtDlpCommandPlan(
    val targetInput: String,
    val options: List<Pair<String, String?>>,
)

internal object YtDlpRequestPlanner {
    fun buildPlan(job: DownloadJob, tempDir: File): YtDlpCommandPlan {
        if (job.directAudio) {
            if (job.route == RouteKind.SPOTIFY) {
                error(UrlClassifier.DIRECT_SPOTIFY_UNSUPPORTED_MESSAGE)
            }
            val fmt = job.outputFormat.lowercase().ifBlank { "mp3" }
            val safeFmt = if (fmt in setOf("mp3", "m4a", "opus", "flac", "wav")) fmt else "mp3"
            val opts = mutableListOf<Pair<String, String?>>(
                "--no-playlist" to null,
                "--no-mtime" to null,
                "-f" to "bestaudio/best",
                "-o" to File(tempDir, "%(title).120s.%(ext)s").absolutePath,
                "-x" to null,
                "--audio-format" to safeFmt,
                "--audio-quality" to "0",
                "--embed-metadata" to null,
            )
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

    fun download(
        job: DownloadJob,
        isCancelled: () -> Boolean = { false },
        onProgress: (Int, String) -> Unit,
    ): PublishedMedia {
        ensureInitialized()
        // Use an internal temp directory so yt-dlp/FFmpeg can merge, tag, and remux with normal file paths,
        // then publish the finished media atomically into public Download/IMD/<Category>/.
        val tempDir = MediaStorageHelper.tempWorkDir(context, job.id)
        try {
            val plan = YtDlpRequestPlanner.buildPlan(job, tempDir)
            val req = YoutubeDLRequest(plan.targetInput).apply {
                for ((flag, value) in plan.options) {
                    if (value != null) addOption(flag, value) else addOption(flag)
                }
            }

            val response = YoutubeDL.getInstance().execute(req, job.id) { progress, _, line ->
                val pct = progress.toInt().coerceIn(0, 95)
                onProgress(pct, line ?: "Downloading…")
            }
            if (isCancelled()) throw CancellationException("Download cancelled.")
            check(response.exitCode == 0) {
                response.err?.take(300)?.ifBlank { null } ?: "yt-dlp failed (exit ${response.exitCode})."
            }
            val produced = tempDir.listFiles()
                ?.filter { it.isFile && !it.name.endsWith(".part") && !it.name.endsWith(".ytdl") && !it.name.endsWith(".temp") }
                ?.maxByOrNull { it.lastModified() }
                ?: error("Download finished but no output file was produced.")
            val published = MediaStorageHelper.publishFile(
                context = context,
                sourceFile = produced,
                subfolder = MediaStorageHelper.categoryFolder(job.route),
                preferredName = produced.name,
            )
            onProgress(100, "Saved to ${published.relativePath}")
            return published
        } finally {
            runCatching { tempDir.deleteRecursively() }
        }
    }
}
