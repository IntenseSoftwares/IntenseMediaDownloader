package com.intensesoftwares.intensemediadownloader.engine

import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.content.ContextCompat
import com.intensesoftwares.intensemediadownloader.ImdApplication
import com.intensesoftwares.intensemediadownloader.model.DownloadJob
import com.intensesoftwares.intensemediadownloader.model.JobStatus
import com.intensesoftwares.intensemediadownloader.model.RouteKind
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.launch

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

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val app = application as ImdApplication
        val notif = app.notifications.buildProgressNotification("Intense Media Downloader", "Preparing download queue…", -1)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(NOTIF_ID, notif, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        } else {
            startForeground(NOTIF_ID, notif)
        }
        val jobId = intent?.getStringExtra(EXTRA_JOB_ID)
        if (!jobId.isNullOrBlank()) {
            activeInCycle++
            workQueue.trySend(jobId)
        }
        startWorkerIfNeeded(app)
        return START_NOT_STICKY
    }

    private fun startWorkerIfNeeded(app: ImdApplication) {
        if (workerStarted) return
        workerStarted = true
        scope.launch {
            for (jobId in workQueue) {
                val job = app.listJobs().firstOrNull { it.id == jobId }
                if (job == null || job.status == JobStatus.CANCELLED) {
                    activeInCycle = (activeInCycle - 1).coerceAtLeast(0)
                    continue
                }
                executeJob(app, job)
                activeInCycle = (activeInCycle - 1).coerceAtLeast(0)
                if (activeInCycle == 0 && (completedInCycle + failedInCycle) > 0) {
                    val summary = if (failedInCycle > 0) {
                        "Queue finished — $completedInCycle completed, $failedInCycle failed."
                    } else {
                        "All $completedInCycle queued item(s) completed."
                    }
                    app.notifications.notifyEvent("queue_complete", "Entire queue completed", summary)
                    completedInCycle = 0
                    failedInCycle = 0
                    stopForeground(STOP_FOREGROUND_REMOVE)
                    stopSelf()
                }
            }
        }
    }

    private fun executeJob(app: ImdApplication, job: DownloadJob) {
        app.updateJob(job.copy(status = JobStatus.DOWNLOADING, progressPercent = 2, updatedAt = System.currentTimeMillis()))
        val notifMgr = getSystemService(Context.NOTIFICATION_SERVICE) as android.app.NotificationManager
        try {
            val outFile = when (job.route) {
                RouteKind.DIRECT -> app.directHlsEngine.downloadDirect(job.url, job.title.takeIf { !it.startsWith("http") }) { pct ->
                    app.updateJob(job.copy(status = JobStatus.DOWNLOADING, progressPercent = pct, updatedAt = System.currentTimeMillis()))
                    notifMgr.notify(NOTIF_ID, app.notifications.buildProgressNotification(job.title, "$pct%", pct))
                }
                RouteKind.M3U8 -> app.directHlsEngine.downloadHls(job.url) { pct ->
                    app.updateJob(job.copy(status = JobStatus.DOWNLOADING, progressPercent = pct, updatedAt = System.currentTimeMillis()))
                    notifMgr.notify(NOTIF_ID, app.notifications.buildProgressNotification(job.title, "HLS $pct%", pct))
                }
                RouteKind.UNSUPPORTED -> error("Unsupported URL scheme.")
                else -> app.ytDlpEngine.download(job) { pct, _ ->
                    app.updateJob(job.copy(status = JobStatus.DOWNLOADING, progressPercent = pct, updatedAt = System.currentTimeMillis()))
                    notifMgr.notify(NOTIF_ID, app.notifications.buildProgressNotification(job.title, "$pct%", pct))
                }
            }
            completedInCycle++
            val done = job.copy(
                status = JobStatus.COMPLETED,
                progressPercent = 100,
                outputPath = outFile.absolutePath,
                errorMessage = null,
                updatedAt = System.currentTimeMillis(),
            )
            app.updateJob(done)
            app.notifications.notifyEvent("individual", "Download completed", done.title)
        } catch (e: Exception) {
            failedInCycle++
            val msg = e.message ?: "Download failed."
            val needsAuth = msg.contains("login", true) || msg.contains("sign in", true) || msg.contains("private", true)
            val failed = job.copy(
                status = if (needsAuth) JobStatus.AWAITING_ATTENTION else JobStatus.FAILED,
                errorMessage = msg,
                updatedAt = System.currentTimeMillis(),
            )
            app.updateJob(failed)
            app.notifications.notifyEvent(
                if (needsAuth) "attention" else "failure",
                if (needsAuth) "Download requires attention" else "Download failed",
                "${job.title} — $msg",
            )
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    companion object {
        private const val NOTIF_ID = 4101
        const val EXTRA_JOB_ID = "job_id"

        fun enqueue(context: Context, jobId: String) {
            val intent = Intent(context, DownloadForegroundService::class.java).apply {
                putExtra(EXTRA_JOB_ID, jobId)
            }
            ContextCompat.startForegroundService(context, intent)
        }
    }
}
