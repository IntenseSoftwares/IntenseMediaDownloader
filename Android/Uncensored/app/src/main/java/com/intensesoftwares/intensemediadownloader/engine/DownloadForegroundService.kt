package com.intensesoftwares.intensemediadownloader.engine

import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.util.Log
import androidx.core.content.ContextCompat
import com.intensesoftwares.intensemediadownloader.ImdApplication
import com.intensesoftwares.intensemediadownloader.R
import com.intensesoftwares.intensemediadownloader.model.DownloadJob
import com.intensesoftwares.intensemediadownloader.model.JobStatus
import com.intensesoftwares.intensemediadownloader.model.RouteKind
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.launch
import java.util.concurrent.ConcurrentHashMap

/**
 * Foreground download service respecting Android background execution limits.
 * Persists every state transition in SQLite so interrupted queues recover cleanly after restart.
 */
class DownloadForegroundService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val workQueue = Channel<String>(Channel.UNLIMITED)
    private var workerStarted = false
    @Volatile private var activeInCycle = 0
    @Volatile private var completedInCycle = 0
    @Volatile private var failedInCycle = 0
    @Volatile private var lastProgressNotifyAtMs = 0L
    @Volatile private var lastProgressPct = -1

    private fun maybeUpdateProgress(
        app: ImdApplication,
        notifMgr: android.app.NotificationManager,
        title: String,
        label: String,
        pct: Int,
        force: Boolean = false,
    ) {
        val now = System.currentTimeMillis()
        val timeOk = now - lastProgressNotifyAtMs >= 2000L
        val pctOk = pct < 0 || lastProgressPct < 0 || kotlin.math.abs(pct - lastProgressPct) >= 2 || pct == 100
        if (force || (timeOk && pctOk)) {
            lastProgressNotifyAtMs = now
            lastProgressPct = pct
            notifMgr.notify(NOTIF_ID, app.notifications.buildProgressNotification(title, label, pct))
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val app = application as ImdApplication
        val action = intent?.action
        val jobId = intent?.getStringExtra(EXTRA_JOB_ID)
        if (action == ACTION_CANCEL && !jobId.isNullOrBlank()) {
            cancelledIds.add(jobId)
            app.ytDlpEngine.cancel(jobId)
            return START_NOT_STICKY
        }

        val notif = app.notifications.buildProgressNotification(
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
            Log.w(TAG, "Unable to start foreground download service: ${e.javaClass.simpleName}")
            stopSelf(startId)
            return START_NOT_STICKY
        }
        if (!jobId.isNullOrBlank()) {
            cancelledIds.remove(jobId)
            activeInCycle++
            workQueue.trySend(jobId)
        }
        startWorkerIfNeeded(app)
        return START_NOT_STICKY
    }

    override fun onTimeout(startId: Int, fgsType: Int) {
        Log.w(TAG, "Foreground dataSync timeout reached; stopping download service.")
        scope.cancel()
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf(startId)
    }

    override fun onDestroy() {
        scope.cancel()
        super.onDestroy()
    }

    private fun startWorkerIfNeeded(app: ImdApplication) {
        if (workerStarted) return
        workerStarted = true
        scope.launch {
            for (jobId in workQueue) {
                val job = app.listJobs().firstOrNull { it.id == jobId }
                if (job == null || job.status == JobStatus.CANCELLED || jobId in cancelledIds) {
                    cancelledIds.remove(jobId)
                    activeInCycle = (activeInCycle - 1).coerceAtLeast(0)
                } else {
                    executeJob(app, job)
                    cancelledIds.remove(jobId)
                    activeInCycle = (activeInCycle - 1).coerceAtLeast(0)
                }
                if (activeInCycle == 0) {
                    if (completedInCycle + failedInCycle > 0) {
                        val summary = if (failedInCycle > 0) {
                            "Queue finished — $completedInCycle completed, $failedInCycle failed."
                        } else {
                            "All $completedInCycle queued item(s) completed."
                        }
                        app.notifications.notifyEvent("queue_complete", "Entire queue completed", summary)
                        completedInCycle = 0
                        failedInCycle = 0
                    }
                    stopForeground(STOP_FOREGROUND_REMOVE)
                    stopSelf()
                }
            }
        }
    }

    private fun executeJob(app: ImdApplication, job: DownloadJob) {
        var activeJob = job
        val notifMgr = getSystemService(Context.NOTIFICATION_SERVICE) as android.app.NotificationManager
        val isCancelled = { job.id in cancelledIds }
        try {
            var directArtworkWarning: String? = activeJob.artworkWarning
            val published = if (activeJob.directAudio) {
                if (activeJob.route == RouteKind.SPOTIFY) error(UrlClassifier.DIRECT_SPOTIFY_UNSUPPORTED_MESSAGE)
                // Phase 1: metadata-only inspection against the exact user-submitted URL (non-fatal).
                activeJob = activeJob.copy(status = JobStatus.RESOLVING, progressPercent = 1, updatedAt = System.currentTimeMillis())
                app.updateJob(activeJob)
                notifMgr.notify(NOTIF_ID, app.notifications.buildProgressNotification(activeJob.title, "Inspecting source metadata…", -1))

                app.ytDlpEngine.inspectDirectAudioMetadata(activeJob.id, activeJob.url)
                    .onSuccess { meta ->
                        val resolvedTitle = meta.title?.takeIf { it.isNotBlank() } ?: activeJob.title
                        val resolvedThumb = meta.thumbnailUrl ?: activeJob.thumbnailUrl
                        val metaWarn = when {
                            meta.title.isNullOrBlank() && resolvedThumb.isNullOrBlank() ->
                                "Source metadata did not expose a title or thumbnail; using fallback filename."
                            meta.title.isNullOrBlank() ->
                                "Source metadata did not expose a title; using fallback filename."
                            resolvedThumb.isNullOrBlank() ->
                                "Source thumbnail was unavailable; audio will download without embedded cover art."
                            else -> null
                        }
                        activeJob = activeJob.copy(
                            title = resolvedTitle,
                            thumbnailUrl = resolvedThumb,
                            durationSeconds = meta.durationSeconds ?: activeJob.durationSeconds,
                            metadataWarning = metaWarn,
                            status = JobStatus.DOWNLOADING,
                            progressPercent = 2,
                            updatedAt = System.currentTimeMillis(),
                        )
                        app.updateJob(activeJob)
                    }
                    .onFailure { err ->
                        activeJob = activeJob.copy(
                            metadataWarning = activeJob.metadataWarning
                                ?: "Could not retrieve source metadata; using fallback filename (${DirectAudioMetadata.redactUrlForLog(err.message.orEmpty()).take(120)}).",
                            status = JobStatus.DOWNLOADING,
                            progressPercent = 2,
                            updatedAt = System.currentTimeMillis(),
                        )
                        app.updateJob(activeJob)
                    }
                if (isCancelled()) throw CancellationException("Download cancelled.")

                // Phase 2: validate & cache source thumbnail locally (non-fatal, preserves aspect ratio).
                var thumbReady = false
                val thumbUrl = activeJob.thumbnailUrl
                if (!thumbUrl.isNullOrBlank()) {
                    app.ytDlpEngine.cacheDirectAudioThumbnail(activeJob.id, thumbUrl)
                        .onSuccess { thumbReady = true }
                        .onFailure { err ->
                            directArtworkWarning = "Source thumbnail could not be validated: ${err.message ?: "unavailable"}."
                            activeJob = activeJob.copy(artworkWarning = directArtworkWarning, updatedAt = System.currentTimeMillis())
                            app.updateJob(activeJob)
                        }
                }

                val res = app.ytDlpEngine.downloadWithOptions(
                    job = activeJob,
                    embedThumbnail = thumbReady,
                    isCancelled = isCancelled,
                ) { pct, _ ->
                    activeJob = activeJob.copy(status = JobStatus.DOWNLOADING, progressPercent = pct, updatedAt = System.currentTimeMillis())
                    app.updateJob(activeJob)
                    maybeUpdateProgress(app, notifMgr, activeJob.title, "Direct $pct%", pct)
                }
                if (!res.artworkWarning.isNullOrBlank()) {
                    directArtworkWarning = res.artworkWarning
                }
                res.published
            } else {
                app.updateJob(activeJob.copy(status = JobStatus.DOWNLOADING, progressPercent = 2, updatedAt = System.currentTimeMillis()))
                when (activeJob.route) {
                    RouteKind.DIRECT -> app.directHlsEngine.downloadDirect(
                        activeJob.id,
                        activeJob.url,
                        activeJob.title.takeIf { !it.startsWith("http") },
                        isCancelled,
                    ) { pct ->
                        app.updateJob(activeJob.copy(status = JobStatus.DOWNLOADING, progressPercent = pct, updatedAt = System.currentTimeMillis()))
                        maybeUpdateProgress(app, notifMgr, activeJob.title, "$pct%", pct)
                    }
                    RouteKind.M3U8 -> app.directHlsEngine.downloadHls(activeJob.id, activeJob.url, isCancelled) { pct ->
                        app.updateJob(activeJob.copy(status = JobStatus.DOWNLOADING, progressPercent = pct, updatedAt = System.currentTimeMillis()))
                        maybeUpdateProgress(app, notifMgr, activeJob.title, "HLS $pct%", pct)
                    }
                    RouteKind.UNSUPPORTED -> error("Unsupported URL scheme.")
                    RouteKind.INSTAGRAM, RouteKind.THREADS, RouteKind.FACEBOOK -> {
                        if (activeJob.mode == com.intensesoftwares.intensemediadownloader.model.MediaMode.AUTO) {
                            val resolved = SocialMediaExtractor.resolvePublic(activeJob.url)
                            val imagesOnly = activeJob.outputFormat.equals("images_only", ignoreCase = true)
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
                                    // Preserve ALL original images/carousels (and mixed carousel items) directly!
                                    var lastPub: PublishedMedia? = null
                                    itemsToFetch.forEachIndexed { idx, item ->
                                        if (isCancelled()) throw CancellationException("Download cancelled.")
                                        lastPub = SocialMediaExtractor.downloadAndValidateItem(
                                            context = this@DownloadForegroundService,
                                            jobId = activeJob.id,
                                            item = item,
                                            isCancelled = isCancelled,
                                        ) { itemPct ->
                                            val overall = (((idx * 100) + itemPct) / itemsToFetch.size).coerceIn(1, 99)
                                            app.updateJob(activeJob.copy(status = JobStatus.DOWNLOADING, progressPercent = overall, updatedAt = System.currentTimeMillis()))
                                            val kindLabel = if (item.kind == SocialMediaKind.IMAGE) "Image" else "Item"
                                            maybeUpdateProgress(app, notifMgr, activeJob.title, "$kindLabel ${idx + 1}/${itemsToFetch.size}", overall)
                                        }
                                    }
                                    lastPub ?: error("Could not save social media assets.")
                                }
                                else -> app.ytDlpEngine.download(activeJob, isCancelled) { pct, _ ->
                                    app.updateJob(activeJob.copy(status = JobStatus.DOWNLOADING, progressPercent = pct, updatedAt = System.currentTimeMillis()))
                                    maybeUpdateProgress(app, notifMgr, activeJob.title, "$pct%", pct)
                                }
                            }
                        } else {
                            app.ytDlpEngine.download(activeJob, isCancelled) { pct, _ ->
                                app.updateJob(activeJob.copy(status = JobStatus.DOWNLOADING, progressPercent = pct, updatedAt = System.currentTimeMillis()))
                                maybeUpdateProgress(app, notifMgr, activeJob.title, "$pct%", pct)
                            }
                        }
                    }
                    else -> app.ytDlpEngine.download(activeJob, isCancelled) { pct, _ ->
                        app.updateJob(activeJob.copy(status = JobStatus.DOWNLOADING, progressPercent = pct, updatedAt = System.currentTimeMillis()))
                        maybeUpdateProgress(app, notifMgr, activeJob.title, "$pct%", pct)
                    }
                }
            }
            if (isCancelled()) throw CancellationException("Download cancelled.")
            completedInCycle++
            val finalTitle = if (activeJob.directAudio && activeJob.title.isNotBlank()) {
                activeJob.title
            } else {
                published.displayName.ifBlank { activeJob.title }
            }
            val done = activeJob.copy(
                title = finalTitle,
                status = JobStatus.COMPLETED,
                progressPercent = 100,
                outputPath = published.displayLocation,
                outputUri = published.contentUri.toString(),
                mimeType = published.mimeType,
                relativePath = published.relativePath,
                artworkWarning = directArtworkWarning,
                errorMessage = null,
                updatedAt = System.currentTimeMillis(),
            )
            app.updateJob(done)
            // Suppress per-item completion spam during multi-item batches; summary fires when cycle drains.
            if (activeInCycle <= 1 && completedInCycle <= 1 && failedInCycle == 0) {
                app.notifications.notifyDownloadComplete(done, published)
            }
        } catch (_: CancellationException) {
            app.updateJob(
                activeJob.copy(
                    status = JobStatus.CANCELLED,
                    errorMessage = "Cancelled by user.",
                    updatedAt = System.currentTimeMillis(),
                ),
            )
        } catch (e: Exception) {
            failedInCycle++
            val msg = e.message ?: "Download failed."
            Log.w(TAG, "Job failed id=${activeJob.id} route=${activeJob.route.wire} ex=${e.javaClass.simpleName} msg=$msg")
            val needsAuth = msg.contains("login", true) || msg.contains("sign in", true) || msg.contains("private", true)
            val failed = activeJob.copy(
                status = if (needsAuth) JobStatus.AWAITING_ATTENTION else JobStatus.FAILED,
                errorMessage = msg,
                updatedAt = System.currentTimeMillis(),
            )
            app.updateJob(failed)
            app.notifications.notifyEvent(
                if (needsAuth) "attention" else "failure",
                if (needsAuth) "Download requires attention" else "Download failed",
                "${activeJob.title} — $msg",
            )
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    companion object {
        private const val TAG = "ImdDownloadService"
        private const val NOTIF_ID = 4101
        const val EXTRA_JOB_ID = "job_id"
        private const val ACTION_CANCEL = "com.intensesoftwares.intensemediadownloader.ACTION_CANCEL_JOB"
        private val cancelledIds = ConcurrentHashMap.newKeySet<String>()

        fun enqueue(context: Context, jobId: String) {
            val intent = Intent(context, DownloadForegroundService::class.java).apply {
                putExtra(EXTRA_JOB_ID, jobId)
            }
            ContextCompat.startForegroundService(context, intent)
        }

        fun cancel(context: Context, jobId: String) {
            cancelledIds.add(jobId)
            val intent = Intent(context, DownloadForegroundService::class.java).apply {
                action = ACTION_CANCEL
                putExtra(EXTRA_JOB_ID, jobId)
            }
            runCatching { context.startService(intent) }
        }
    }
}
