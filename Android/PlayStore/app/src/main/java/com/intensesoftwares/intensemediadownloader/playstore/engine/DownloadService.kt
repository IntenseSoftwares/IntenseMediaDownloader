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
import com.intensesoftwares.intensemediadownloader.playstore.model.DownloadJob
import com.intensesoftwares.intensemediadownloader.playstore.model.JobStatus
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
 * Foreground `dataSync` service strictly for user-initiated active downloads.
 * - Supports bounded concurrent downloads (1–3, configurable in Settings).
 * - Provides Pause and Cancel controls (including notification Cancel action).
 * - Stops foreground immediately once active work drains or `onTimeout` fires (Android 15/16).
 */
class DownloadService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val activeJobIds = ConcurrentHashMap.newKeySet<String>()
    private val activeCount = AtomicInteger(0)
    private val completedInCycle = AtomicInteger(0)
    private val failedInCycle = AtomicInteger(0)
    @Volatile private var concurrencySemaphore = Semaphore(2)
    @Volatile private var lastProgressNotifMs = 0L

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
            }
            app.cancelAllActiveJobsInternal()
            stopForeground(STOP_FOREGROUND_REMOVE)
            stopSelf(startId)
            return START_NOT_STICKY
        }

        if (action == ACTION_CANCEL && !jobId.isNullOrBlank()) {
            cancelledIds.add(jobId)
            app.engine.cancelActiveCall(jobId)
            return START_NOT_STICKY
        }

        if (action == ACTION_PAUSE && !jobId.isNullOrBlank()) {
            pausedIds.add(jobId)
            app.engine.cancelActiveCall(jobId)
            return START_NOT_STICKY
        }

        val notif = app.notifications.progressNotification(
            getString(R.string.app_name),
            "Preparing…",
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
                        if (done + fail > 1 || (done + fail == 1 && fail == 0)) {
                            val summary = if (fail > 0) {
                                "$done completed, $fail failed."
                            } else {
                                "$done download(s) completed."
                            }
                            if (done + fail > 1) {
                                app.notifications.notifyEvent("queue_complete", "Downloads completed", summary)
                            }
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

        val preparing = job.copy(
            status = JobStatus.PREPARING,
            errorMessage = null,
            updatedAt = System.currentTimeMillis(),
        )
        app.updateJob(preparing)
        updateForegroundNotification(app, preparing.title, "Preparing…", -1)

        try {
            val saveMode = app.prefs.saveLocationMode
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
                    val now = System.currentTimeMillis()
                    if (now - lastProgressNotifMs >= 450L) {
                        lastProgressNotifMs = now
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
                        updateForegroundNotification(app, updated.title, detail, p.percent)
                    }
                }
            }

            val published = when (job.route) {
                RouteKind.HLS -> app.engine.downloadHls(preparing, saveMode, isCancelled, isPaused, onProgress)
                RouteKind.DIRECT -> app.engine.downloadDirect(preparing, saveMode, isCancelled, isPaused, onProgress)
                else -> error("Unsupported link.")
            }

            if (isCancelled()) throw CancellationException("Cancelled.")
            if (isPaused()) throw CancellationException("Paused.")

            completedInCycle.incrementAndGet()
            val done = (app.getJob(jobId) ?: preparing).copy(
                title = published.displayName.ifBlank { job.title },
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
            app.notifications.notifyDownloadComplete(done, published)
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
            Log.w(TAG, "Download failed id=$jobId route=${job.route.wire} ex=${e.javaClass.simpleName}")
            val latest = app.getJob(jobId) ?: preparing
            app.updateJob(
                latest.copy(
                    status = JobStatus.FAILED,
                    speedBps = 0L,
                    errorMessage = msg,
                    updatedAt = System.currentTimeMillis(),
                ),
            )
            app.notifications.notifyEvent("failure", "Download failed", "${latest.title} — $msg")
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
