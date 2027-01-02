package com.intensesoftwares.intensemediadownloader.playstore.engine

import android.app.NotificationManager
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.util.Log
import androidx.core.content.ContextCompat
import com.intensesoftwares.intensemediadownloader.playstore.PlayStoreApp
import com.intensesoftwares.intensemediadownloader.playstore.R
import com.intensesoftwares.intensemediadownloader.playstore.data.DownloadHistory
import com.intensesoftwares.intensemediadownloader.playstore.data.PlayStoreStorage
import com.intensesoftwares.intensemediadownloader.playstore.data.PublishedMedia
import com.intensesoftwares.intensemediadownloader.playstore.model.JobStatus
import com.intensesoftwares.intensemediadownloader.playstore.model.MediaMode
import com.intensesoftwares.intensemediadownloader.playstore.model.RouteKind
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger

/**
 * Foreground `dataSync` service for user-initiated downloads across all routes:
 * direct HTTP(S) files (with Range resume), non-DRM HLS streams, and yt-dlp + FFmpeg platforms.
 */
class DownloadService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val activeJobIds = ConcurrentHashMap.newKeySet<String>()
    private val activeCount = AtomicInteger(0)
    private val completedInCycle = AtomicInteger(0)
    private val failedInCycle = AtomicInteger(0)
    @Volatile private var concurrencySemaphore = Semaphore(2)
    @Volatile private var lastProgressNotifMs = 0L
    @Volatile private var lastProgressNotifPct = Int.MIN_VALUE

    private fun maybeUpdateProgressNotification(app: PlayStoreApp, title: String, body: String, pct: Int) {
        val now = System.currentTimeMillis()
        val elapsed = now - lastProgressNotifMs
        val delta = if (pct >= 0 && lastProgressNotifPct >= 0) kotlin.math.abs(pct - lastProgressNotifPct) else 0
        if (elapsed >= 2000L || (pct >= 0 && delta >= 2 && elapsed >= 500L)) {
            lastProgressNotifMs = now
            lastProgressNotifPct = pct
            updateForegroundNotification(app, title, body, pct)
        }
    }

    override fun onCreate() {
        super.onCreate()
        val app = application as PlayStoreApp
        concurrencySemaphore = Semaphore(app.prefs.maxConcurrentDownloads)
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val app = application as PlayStoreApp
        val action = intent?.action
        val jobId = intent?.getStringExtra(EXTRA_JOB_ID)

        if (action == ACTION_CANCEL_ALL) {
            activeJobIds.forEach { id ->
                cancelledIds.add(id)
                app.engine.cancelActiveCall(id)
                app.ytDlpEngine.cancel(id)
            }
            app.cancelAllActiveJobsInternal()
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf(startId)
            return START_NOT_STICKY
        }

        if (action == ACTION_CANCEL && !jobId.isNullOrBlank()) {
            cancelledIds.add(jobId)
            app.engine.cancelActiveCall(jobId)
            app.ytDlpEngine.cancel(jobId)
            return START_NOT_STICKY
        }

        if (action == ACTION_PAUSE && !jobId.isNullOrBlank()) {
            pausedIds.add(jobId)
            app.engine.cancelActiveCall(jobId)
            app.ytDlpEngine.cancel(jobId)
            return START_NOT_STICKY
        }

        val notif = app.notifications.progressNotification(
            getString(R.string.app_name),
            "Preparing download queue…",
            -1,
        )
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                startForeground(NOTIF_ID, notif, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
            } else {
                startForeground(NOTIF_ID, notif)
            }
        } catch (e: Exception) {
            Log.w(TAG, "Unable to start foreground service: ${e.javaClass.simpleName}")
            stopSelf(startId)
            return START_NOT_STICKY
        }

        if (!jobId.isNullOrBlank() && activeJobIds.add(jobId)) {
            cancelledIds.remove(jobId)
            pausedIds.remove(jobId)
            activeCount.incrementAndGet()
            scope.launch {
                try {
                    concurrencySemaphore.withPermit {
                        runSingleJob(app, jobId)
                    }
                } finally {
                    activeJobIds.remove(jobId)
                    val remaining = activeCount.decrementAndGet().coerceAtLeast(0)
                    if (remaining == 0) {
                        val done = completedInCycle.getAndSet(0)
                        val fail = failedInCycle.getAndSet(0)
                        if (done + fail > 0) {
                            val summary = if (fail > 0) {
                                "Queue finished — $done completed, $fail failed."
                            } else {
                                "All $done queued item(s) completed."
                            }
                            app.notifications.notifyEvent("queue_complete", "Entire queue completed", summary)
                        }
                        stopForeground(STOP_FOREGROUND_REMOVE)
                        stopSelf()
                    }
                }
            }
        } else if (activeCount.get() == 0) {
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf(startId)
        }
        return START_NOT_STICKY
    }

    override fun onTimeout(startId: Int, fgsType: Int) {
        Log.w(TAG, "Foreground dataSync timeout reached; pausing active downloads.")
        val app = application as PlayStoreApp
        activeJobIds.forEach { id ->
            pausedIds.add(id)
            app.engine.cancelActiveCall(id)
            app.ytDlpEngine.cancel(id)
            app.getJob(id)?.let { current ->
                if (current.status.isActive) {
                    app.updateJob(
                        current.copy(
                            status = JobStatus.PAUSED,
                            speedBps = 0L,
                            errorMessage = "Paused by system background limit. Tap Resume to continue.",
                            updatedAt = System.currentTimeMillis(),
                        ),
                    )
                }
            }
        }
        scope.cancel()
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf(startId)
    }

    override fun onDestroy() {
        scope.cancel()
        super.onDestroy()
    }

    private fun runSingleJob(app: PlayStoreApp, jobId: String) {
        val job = app.getJob(jobId) ?: return
        if (job.status == JobStatus.CANCELLED || jobId in cancelledIds) {
            cancelledIds.remove(jobId)
            return
        }
        if (jobId in pausedIds) {
            pausedIds.remove(jobId)
            return
        }
        val isCancelled = { jobId in cancelledIds }
        val isPaused = { jobId in pausedIds }
        val isStopped = { jobId in cancelledIds || jobId in pausedIds }

        val preparing = job.copy(
            status = JobStatus.PREPARING,
            errorMessage = null,
            updatedAt = System.currentTimeMillis(),
        )
        app.updateJob(preparing)
        updateForegroundNotification(app, preparing.title, "Preparing…", -1)

        try {
            val saveMode = job.saveLocation ?: app.prefs.saveLocationMode
            val onProgress: (TransferProgress) -> Unit = { p ->
                val updated = app.getJob(jobId)?.copy(
                    status = JobStatus.DOWNLOADING,
                    progressPercent = p.percent.coerceIn(-1, 99),
                    bytesDownloaded = p.bytesDownloaded,
                    totalBytes = p.totalBytes,
                    speedBps = p.speedBps,
                    etag = p.etag ?: job.etag,
                    lastModified = p.lastModified ?: job.lastModified,
                    partPath = p.partPath ?: job.partPath,
                    updatedAt = System.currentTimeMillis(),
                )
                if (updated != null) {
                    app.updateJob(updated)
                    val active = activeCount.get()
                    val detail = buildString {
                        if (p.percent >= 0) append("${p.percent}%") else append("Downloading")
                        if (p.bytesDownloaded > 0L) {
                            append(" · ")
                            append(DownloadHistory.formatSize(p.bytesDownloaded))
                            if (p.totalBytes > 0L) append(" / ${DownloadHistory.formatSize(p.totalBytes)}")
                        }
                        if (p.speedBps > 0L) append(" · ${DownloadHistory.formatSpeed(p.speedBps)}")
                        if (active > 1) append(" ($active active)")
                    }
                    maybeUpdateProgressNotification(app, updated.title, detail, p.percent)
                }
            }

            val published: PublishedMedia = if (preparing.directAudio) {
                if (preparing.route == RouteKind.SPOTIFY) error(LinkClassifier.DIRECT_SPOTIFY_UNSUPPORTED_MESSAGE)
                var directJob = preparing.copy(status = JobStatus.RESOLVING, updatedAt = System.currentTimeMillis())
                app.updateJob(directJob)
                updateForegroundNotification(app, directJob.title, "Inspecting source metadata…", -1)

                app.ytDlpEngine.inspectDirectAudioMetadata(directJob.id, directJob.url)
                    .onSuccess { meta ->
                        val resolvedTitle = meta.title?.takeIf { it.isNotBlank() } ?: directJob.title
                        val resolvedThumb = meta.thumbnailUrl ?: directJob.thumbnailUrl
                        val metaWarn = when {
                            meta.title.isNullOrBlank() && resolvedThumb.isNullOrBlank() ->
                                "Source metadata did not expose a title or thumbnail; using fallback filename."
                            meta.title.isNullOrBlank() ->
                                "Source metadata did not expose a title; using fallback filename."
                            resolvedThumb.isNullOrBlank() ->
                                "Source thumbnail was unavailable; audio will download without embedded cover art."
                            else -> null
                        }
                        directJob = directJob.copy(
                            title = resolvedTitle,
                            thumbnailUrl = resolvedThumb,
                            durationSeconds = meta.durationSeconds ?: directJob.durationSeconds,
                            metadataWarning = metaWarn,
                            status = JobStatus.DOWNLOADING,
                            updatedAt = System.currentTimeMillis(),
                        )
                        app.updateJob(directJob)
                    }
                    .onFailure { err ->
                        directJob = directJob.copy(
                            metadataWarning = directJob.metadataWarning
                                ?: "Could not retrieve source metadata; using fallback filename (${DirectAudioMetadata.redactUrlForLog(err.message.orEmpty()).take(120)}).",
                            status = JobStatus.DOWNLOADING,
                            updatedAt = System.currentTimeMillis(),
                        )
                        app.updateJob(directJob)
                    }
                if (isStopped()) throw CancellationException("Stopped.")

                var thumbReady = false
                val thumbUrl = directJob.thumbnailUrl
                if (!thumbUrl.isNullOrBlank()) {
                    app.ytDlpEngine.cacheDirectAudioThumbnail(directJob.id, thumbUrl)
                        .onSuccess { thumbReady = true }
                        .onFailure { err ->
                            directJob = directJob.copy(
                                artworkWarning = "Source thumbnail could not be validated: ${err.message ?: "unavailable"}.",
                                updatedAt = System.currentTimeMillis(),
                            )
                            app.updateJob(directJob)
                        }
                }

                val res = app.ytDlpEngine.downloadWithOptions(
                    job = directJob,
                    saveMode = saveMode,
                    embedThumbnail = thumbReady,
                    isCancelled = isStopped,
                    onProgress = { pct, line ->
                        val converting = line.contains("[ExtractAudio]", true) ||
                            line.contains("[Merger]", true) ||
                            line.contains("[VideoConvertor]", true)
                        app.updateJob(
                            (app.getJob(jobId) ?: directJob).copy(
                                status = if (converting) JobStatus.CONVERTING else JobStatus.DOWNLOADING,
                                progressPercent = pct,
                                updatedAt = System.currentTimeMillis(),
                            ),
                        )
                        val label = if (converting) "Converting…" else "Direct $pct%"
                        maybeUpdateProgressNotification(app, directJob.title, label, pct)
                    },
                )
                if (!res.artworkWarning.isNullOrBlank()) {
                    app.updateJob(
                        (app.getJob(jobId) ?: directJob).copy(
                            artworkWarning = res.artworkWarning,
                            updatedAt = System.currentTimeMillis(),
                        ),
                    )
                }
                res.published
            } else {
                when (job.route) {
                    RouteKind.DIRECT -> {
                        val raw = app.engine.downloadDirect(preparing, saveMode, isCancelled, isPaused, onProgress)
                        maybeConvertDownloaded(app, jobId, raw, preparing, saveMode, isStopped)
                    }
                    RouteKind.M3U8 -> {
                        val raw = runCatching {
                            app.engine.downloadHls(preparing, saveMode, isCancelled, isPaused, onProgress)
                        }.getOrElse { err ->
                            if (err is CancellationException || isStopped()) throw err
                            val msg = err.message.orEmpty()
                            if (msg.contains("encrypted", true) || msg.contains("DRM", true)) throw err
                            // Fall back to yt-dlp for non-DRM HLS playlists using discontinuity/advanced tags
                            app.ytDlpEngine.download(
                                job = preparing,
                                saveMode = saveMode,
                                isCancelled = isStopped,
                                onProgress = { pct, _ ->
                                    app.updateJob(
                                        (app.getJob(jobId) ?: preparing).copy(
                                            status = JobStatus.DOWNLOADING,
                                            progressPercent = pct,
                                            updatedAt = System.currentTimeMillis(),
                                        ),
                                    )
                                    maybeUpdateProgressNotification(app, preparing.title, "HLS $pct%", pct)
                                },
                            )
                        }
                        maybeConvertDownloaded(app, jobId, raw, preparing, saveMode, isStopped)
                    }
                    RouteKind.UNSUPPORTED -> error("Unsupported URL scheme.")
                    RouteKind.INSTAGRAM, RouteKind.THREADS, RouteKind.FACEBOOK -> {
                        if (preparing.mode == MediaMode.AUTO) {
                            val resolved = SocialMediaExtractor.resolvePublic(preparing.url)
                            val imagesOnly = preparing.outputFormat.equals("images_only", ignoreCase = true)
                            val images = resolved.items.filter { it.kind == SocialMediaKind.IMAGE }
                            val itemsToFetch = if (imagesOnly) images else resolved.items
                            when {
                                resolved.state == SocialExtractState.RATE_LIMITED ->
                                    error(resolved.errorMessage ?: "Platform rate-limited requests (HTTP 429).")
                                resolved.state == SocialExtractState.LOGIN_REQUIRED && resolved.items.isEmpty() ->
                                    error(resolved.errorMessage ?: "Sign-in required to access this post.")
                                resolved.state == SocialExtractState.CHALLENGE && resolved.items.isEmpty() ->
                                    error(resolved.errorMessage ?: "Verification challenge returned by platform.")
                                imagesOnly && images.isEmpty() ->
                                    error(resolved.errorMessage ?: "No downloadable images found in this post.")
                                itemsToFetch.isNotEmpty() -> {
                                    var lastPub: PublishedMedia? = null
                                    itemsToFetch.forEachIndexed { idx, item ->
                                        if (isStopped()) throw CancellationException("Stopped.")
                                        lastPub = SocialMediaExtractor.downloadAndValidateItem(
                                            context = this@DownloadService,
                                            jobId = preparing.id,
                                            item = item,
                                            saveMode = saveMode,
                                            isCancelled = isStopped,
                                        ) { itemPct ->
                                            val overall = (((idx * 100) + itemPct) / itemsToFetch.size).coerceIn(1, 99)
                                            val cur = app.getJob(jobId) ?: preparing
                                            app.updateJob(
                                                cur.copy(
                                                    status = JobStatus.DOWNLOADING,
                                                    progressPercent = overall,
                                                    updatedAt = System.currentTimeMillis(),
                                                ),
                                            )
                                            val kindLabel = if (item.kind == SocialMediaKind.IMAGE) "Image" else "Item"
                                            maybeUpdateProgressNotification(app, preparing.title, "$kindLabel ${idx + 1}/${itemsToFetch.size}", overall)
                                        }
                                    }
                                    lastPub ?: error("Could not save social media assets.")
                                }
                                else -> app.ytDlpEngine.download(
                                    job = preparing,
                                    saveMode = saveMode,
                                    isCancelled = isStopped,
                                    onResolving = {
                                        app.updateJob(
                                            (app.getJob(jobId) ?: preparing).copy(
                                                status = JobStatus.RESOLVING,
                                                updatedAt = System.currentTimeMillis(),
                                            ),
                                        )
                                        updateForegroundNotification(app, preparing.title, "Resolving metadata…", -1)
                                    },
                                    onProgress = { pct, line ->
                                        val converting = line.contains("[ExtractAudio]", true) ||
                                            line.contains("[Merger]", true) ||
                                            line.contains("[VideoConvertor]", true)
                                        app.updateJob(
                                            (app.getJob(jobId) ?: preparing).copy(
                                                status = if (converting) JobStatus.CONVERTING else JobStatus.DOWNLOADING,
                                                progressPercent = pct,
                                                updatedAt = System.currentTimeMillis(),
                                            ),
                                        )
                                        val label = if (converting) "Converting…" else "$pct%"
                                        maybeUpdateProgressNotification(app, preparing.title, label, pct)
                                    },
                                )
                            }
                        } else {
                            app.ytDlpEngine.download(
                                job = preparing,
                                saveMode = saveMode,
                                isCancelled = isStopped,
                                onResolving = {
                                    app.updateJob(
                                        (app.getJob(jobId) ?: preparing).copy(
                                            status = JobStatus.RESOLVING,
                                            updatedAt = System.currentTimeMillis(),
                                        ),
                                    )
                                    updateForegroundNotification(app, preparing.title, "Resolving metadata…", -1)
                                },
                                onProgress = { pct, line ->
                                    val converting = line.contains("[ExtractAudio]", true) ||
                                        line.contains("[Merger]", true) ||
                                        line.contains("[VideoConvertor]", true)
                                    app.updateJob(
                                        (app.getJob(jobId) ?: preparing).copy(
                                            status = if (converting) JobStatus.CONVERTING else JobStatus.DOWNLOADING,
                                            progressPercent = pct,
                                            updatedAt = System.currentTimeMillis(),
                                        ),
                                    )
                                    val label = if (converting) "Converting…" else "$pct%"
                                    maybeUpdateProgressNotification(app, preparing.title, label, pct)
                                },
                            )
                        }
                    }
                    else -> app.ytDlpEngine.download(
                        job = preparing,
                        saveMode = saveMode,
                        isCancelled = isStopped,
                        onResolving = {
                            app.updateJob(
                                (app.getJob(jobId) ?: preparing).copy(
                                    status = JobStatus.RESOLVING,
                                    updatedAt = System.currentTimeMillis(),
                                ),
                            )
                            updateForegroundNotification(app, preparing.title, "Resolving metadata…", -1)
                        },
                        onProgress = { pct, line ->
                            val converting = line.contains("[ExtractAudio]", true) ||
                                line.contains("[Merger]", true) ||
                                line.contains("[VideoConvertor]", true)
                            app.updateJob(
                                (app.getJob(jobId) ?: preparing).copy(
                                    status = if (converting) JobStatus.CONVERTING else JobStatus.DOWNLOADING,
                                    progressPercent = pct,
                                    updatedAt = System.currentTimeMillis(),
                                ),
                            )
                            val label = if (converting) "Converting…" else "$pct%"
                            maybeUpdateProgressNotification(app, preparing.title, label, pct)
                        },
                    )
                }
            }

            if (isCancelled()) throw CancellationException("Cancelled.")
            if (isPaused()) throw CancellationException("Paused.")

            completedInCycle.incrementAndGet()
            app.prefs.incrementCompletedDownloads()
            val latestDone = app.getJob(jobId) ?: preparing
            val finalTitle = if (latestDone.directAudio && latestDone.title.isNotBlank()) {
                latestDone.title
            } else {
                published.displayName.ifBlank { latestDone.title }
            }
            val done = latestDone.copy(
                title = finalTitle,
                status = JobStatus.COMPLETED,
                progressPercent = 100,
                bytesDownloaded = published.sizeBytes,
                totalBytes = published.sizeBytes,
                speedBps = 0L,
                outputPath = published.displayLocation,
                outputUri = published.contentUri.toString(),
                mimeType = published.mimeType,
                relativePath = published.relativePath,
                errorMessage = null,
                partPath = null,
                updatedAt = System.currentTimeMillis(),
            )
            app.updateJob(done)
            // Suppress per-item completion spam during multi-item batches; the queue summary fires when drained.
            if (activeCount.get() <= 1 && completedInCycle.get() <= 1 && failedInCycle.get() == 0) {
                app.notifications.notifyDownloadComplete(done, published)
            }
        } catch (_: CancellationException) {
            val latest = app.getJob(jobId) ?: preparing
            if (isPaused()) {
                app.updateJob(
                    latest.copy(
                        status = JobStatus.PAUSED,
                        speedBps = 0L,
                        errorMessage = null,
                        updatedAt = System.currentTimeMillis(),
                    ),
                )
            } else {
                app.updateJob(
                    latest.copy(
                        status = JobStatus.CANCELLED,
                        speedBps = 0L,
                        errorMessage = "Cancelled by user.",
                        partPath = null,
                        updatedAt = System.currentTimeMillis(),
                    ),
                )
            }
            pausedIds.remove(jobId)
            cancelledIds.remove(jobId)
        } catch (e: Exception) {
            failedInCycle.incrementAndGet()
            val msg = sanitizeFailureMessage(e.message)
            val needsAuth = msg.contains("login", true) || msg.contains("sign in", true) || msg.contains("private", true)
            Log.w(TAG, "Download failed id=$jobId route=${job.route.wire} ex=${e.javaClass.simpleName}")
            val latest = app.getJob(jobId) ?: preparing
            app.updateJob(
                latest.copy(
                    status = if (needsAuth) JobStatus.AWAITING_ATTENTION else JobStatus.FAILED,
                    speedBps = 0L,
                    errorMessage = msg,
                    updatedAt = System.currentTimeMillis(),
                ),
            )
            app.notifications.notifyEvent(
                if (needsAuth) "attention" else "failure",
                if (needsAuth) "Download requires attention" else "Download failed",
                "${latest.title} — $msg",
            )
        }
    }

    private fun maybeConvertDownloaded(
        app: PlayStoreApp,
        jobId: String,
        raw: PublishedMedia,
        job: com.intensesoftwares.intensemediadownloader.playstore.model.DownloadJob,
        saveMode: com.intensesoftwares.intensemediadownloader.playstore.model.SaveLocationMode,
        isStopped: () -> Boolean,
    ): PublishedMedia {
        if (job.mode == MediaMode.AUTO) return raw
        val targetExt = job.outputFormat.lowercase().trim()
        if (targetExt.isBlank() || targetExt == "original") return raw
        val rawExt = raw.displayName.substringAfterLast('.', "").lowercase()
        val isMedia = raw.mimeType.startsWith("audio/") || raw.mimeType.startsWith("video/") ||
            rawExt in setOf("mp3", "m4a", "opus", "flac", "wav", "aac", "ogg", "mp4", "mkv", "webm", "mov", "ts")
        if (!isMedia) return raw
        if (rawExt == targetExt && !(job.mode == MediaMode.AUDIO && raw.mimeType.startsWith("video/"))) {
            return raw
        }
        if (isStopped()) throw CancellationException("Stopped.")
        app.updateJob(
            (app.getJob(jobId) ?: job).copy(
                status = JobStatus.CONVERTING,
                progressPercent = 96,
                speedBps = 0L,
                updatedAt = System.currentTimeMillis(),
            ),
        )
        updateForegroundNotification(app, raw.displayName, "Converting to ${targetExt.uppercase()}…", 96)
        val converted = app.converter.convertMedia(
            sourceUri = raw.contentUri,
            displayName = raw.displayName,
            targetExt = targetExt,
            saveMode = saveMode,
            qualityHint = job.qualityHint,
            subfolder = PlayStoreStorage.categoryFolder(job.route),
        )
        return converted.getOrElse { err ->
            error("Saved original (${raw.displayName}), but conversion to ${targetExt.uppercase()} failed: ${err.message}")
        }.also { result ->
            if (result.contentUri != raw.contentUri) {
                PlayStoreStorage.deleteMedia(app, raw.contentUri.toString())
            }
        }
    }

    private fun updateForegroundNotification(app: PlayStoreApp, title: String, body: String, pct: Int) {
        val mgr = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        mgr.notify(NOTIF_ID, app.notifications.progressNotification(title, body, pct))
    }

    private fun sanitizeFailureMessage(raw: String?): String =
        raw.orEmpty()
            .replace(Regex("""([?&](?:token|key|sig|signature|auth|password|cookie)=)[^&\s]+""", RegexOption.IGNORE_CASE), "$1[redacted]")
            .ifBlank { "Download failed." }
            .take(240)

    override fun onBind(intent: Intent?): IBinder? = null

    companion object {
        private const val TAG = "ImdPlayDownloadSvc"
        private const val NOTIF_ID = 5201
        const val EXTRA_JOB_ID = "job_id"
        const val ACTION_CANCEL = "com.intensesoftwares.intensemediadownloader.ACTION_CANCEL_JOB"
        const val ACTION_PAUSE = "com.intensesoftwares.intensemediadownloader.ACTION_PAUSE_JOB"
        const val ACTION_CANCEL_ALL = "com.intensesoftwares.intensemediadownloader.ACTION_CANCEL_ALL"
        private val cancelledIds = ConcurrentHashMap.newKeySet<String>()
        private val pausedIds = ConcurrentHashMap.newKeySet<String>()

        fun enqueue(context: Context, jobId: String) {
            cancelledIds.remove(jobId)
            pausedIds.remove(jobId)
            ContextCompat.startForegroundService(
                context,
                Intent(context, DownloadService::class.java).putExtra(EXTRA_JOB_ID, jobId),
            )
        }

        fun pause(context: Context, jobId: String) {
            pausedIds.add(jobId)
            runCatching {
                context.startService(
                    Intent(context, DownloadService::class.java)
                        .setAction(ACTION_PAUSE)
                        .putExtra(EXTRA_JOB_ID, jobId),
                )
            }
        }

        fun cancel(context: Context, jobId: String) {
            cancelledIds.add(jobId)
            runCatching {
                context.startService(
                    Intent(context, DownloadService::class.java)
                        .setAction(ACTION_CANCEL)
                        .putExtra(EXTRA_JOB_ID, jobId),
                )
            }
        }
    }
}
