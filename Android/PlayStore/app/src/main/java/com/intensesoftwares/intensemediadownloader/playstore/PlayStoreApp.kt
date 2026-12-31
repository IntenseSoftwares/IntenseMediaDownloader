package com.intensesoftwares.intensemediadownloader.playstore

import android.app.Application
import com.intensesoftwares.intensemediadownloader.playstore.data.PlayStoreDatabase
import com.intensesoftwares.intensemediadownloader.playstore.data.PlayStorePrefs
import com.intensesoftwares.intensemediadownloader.playstore.data.PlayStoreStorage
import com.intensesoftwares.intensemediadownloader.playstore.deviceconnect.DeviceConnectService
import com.intensesoftwares.intensemediadownloader.playstore.deviceconnect.TransferQueueItem
import com.intensesoftwares.intensemediadownloader.playstore.deviceconnect.TransferStatus
import com.intensesoftwares.intensemediadownloader.playstore.engine.ConverterEngine
import com.intensesoftwares.intensemediadownloader.playstore.engine.DirectDownloadEngine
import com.intensesoftwares.intensemediadownloader.playstore.engine.DownloadService
import com.intensesoftwares.intensemediadownloader.playstore.engine.LinkClassifier
import com.intensesoftwares.intensemediadownloader.playstore.engine.LocalSupportStatus
import com.intensesoftwares.intensemediadownloader.playstore.model.DownloadJob
import com.intensesoftwares.intensemediadownloader.playstore.model.JobStatus
import com.intensesoftwares.intensemediadownloader.playstore.model.MediaMode
import com.intensesoftwares.intensemediadownloader.playstore.model.RouteKind
import com.intensesoftwares.intensemediadownloader.playstore.notify.PlayStoreNotifier
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import java.io.File
import java.util.UUID

class PlayStoreApp : Application() {
    private val appScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val transferLock = Any()

    lateinit var prefs: PlayStorePrefs
        private set
    lateinit var db: PlayStoreDatabase
        private set
    lateinit var notifications: PlayStoreNotifier
        private set
    lateinit var engine: DirectDownloadEngine
        private set
    lateinit var converter: ConverterEngine
        private set
    lateinit var deviceConnect: DeviceConnectService
        private set

    private val _jobs = MutableStateFlow<List<DownloadJob>>(emptyList())
    val jobs: StateFlow<List<DownloadJob>> = _jobs.asStateFlow()

    override fun onCreate() {
        super.onCreate()
        prefs = PlayStorePrefs(this)
        db = PlayStoreDatabase(this)
        db.reconcileInterruptedJobs()
        notifications = PlayStoreNotifier(this, prefs)
        notifications.ensureChannels()
        engine = DirectDownloadEngine(this)
        converter = ConverterEngine(this)
        deviceConnect = DeviceConnectService(this, prefs, db, notifications)
        deviceConnect.onAutoAcceptTransfer = { tid ->
            appScope.launch {
                val queued = acceptIncomingTransfer(tid)
                val rec = db.getTransfer(tid)
                val peer = rec?.peerDeviceName ?: "paired device"
                notifications.notifyEvent(
                    "device_connect",
                    "Auto-accepted links",
                    "Queued $queued compatible item(s) from $peer.",
                )
            }
        }
        _jobs.value = db.listJobs(500)
        appScope.launch {
            runCatching {
                PlayStoreStorage.cleanupStaleTempDirs(this@PlayStoreApp, db.activeOrPausedPartPaths())
            }
        }
    }

    fun getJob(id: String): DownloadJob? =
        _jobs.value.firstOrNull { it.id == id } ?: db.getJob(id)

    fun hasActiveDuplicate(url: String): Boolean {
        val clean = url.trim()
        return _jobs.value.any { it.url == clean && (it.status.isActive || it.status == JobStatus.PAUSED) }
    }

    fun enqueueUrl(
        rawUrl: String,
        titleOverride: String? = null,
        selectedVariantUrl: String? = null,
        qualityHint: String = "",
        mode: MediaMode = MediaMode.AUTO,
        outputFormat: String = "original",
    ): DownloadJob? {
        val analysis = LinkClassifier.analyze(rawUrl)
        val route = when (analysis.status) {
            LocalSupportStatus.DIRECT_FILE -> RouteKind.DIRECT
            LocalSupportStatus.OPEN_HLS_STREAM -> RouteKind.HLS
            else -> return null
        }
        val job = DownloadJob(
            id = "ps_${UUID.randomUUID().toString().replace("-", "").take(12)}",
            url = analysis.url,
            title = titleOverride?.takeIf { it.isNotBlank() } ?: route.label,
            route = route,
            mode = mode,
            outputFormat = outputFormat,
            qualityHint = qualityHint,
            status = JobStatus.QUEUED,
            selectedVariantUrl = selectedVariantUrl,
        )
        db.upsertJob(job)
        _jobs.value = db.listJobs(500)
        DownloadService.enqueue(this, job.id)
        return job
    }

    fun updateJob(job: DownloadJob) {
        db.upsertJob(job)
        _jobs.value = db.listJobs(500)
    }

    fun pauseJob(id: String) {
        val current = getJob(id) ?: return
        if (!current.status.isActive) return
        DownloadService.pause(this, id)
        engine.cancelActiveCall(id)
        updateJob(current.copy(status = JobStatus.PAUSED, speedBps = 0L, updatedAt = System.currentTimeMillis()))
    }

    fun resumeOrRetryJob(id: String) {
        val current = getJob(id) ?: return
        if (current.status == JobStatus.COMPLETED) return
        val reset = current.copy(
            status = JobStatus.QUEUED,
            speedBps = 0L,
            errorMessage = null,
            updatedAt = System.currentTimeMillis(),
        )
        updateJob(reset)
        DownloadService.enqueue(this, reset.id)
    }

    fun cancelJob(id: String) {
        val current = getJob(id) ?: return
        if (current.status.isTerminal) return
        DownloadService.cancel(this, id)
        engine.cancelActiveCall(id)
        deleteJobTempDir(current)
        updateJob(
            current.copy(
                status = JobStatus.CANCELLED,
                speedBps = 0L,
                partPath = null,
                errorMessage = "Cancelled by user.",
                updatedAt = System.currentTimeMillis(),
            ),
        )
    }

    fun cancelAllActiveJobsInternal() {
        _jobs.value.filter { it.status.isActive }.forEach { job ->
            deleteJobTempDir(job)
            db.upsertJob(
                job.copy(
                    status = JobStatus.CANCELLED,
                    speedBps = 0L,
                    partPath = null,
                    errorMessage = "Cancelled by user.",
                    updatedAt = System.currentTimeMillis(),
                ),
            )
        }
        _jobs.value = db.listJobs(500)
    }

    fun removeJob(id: String, deleteSavedFile: Boolean = false) {
        val current = getJob(id) ?: return
        if (current.status.isActive) {
            DownloadService.cancel(this, id)
            engine.cancelActiveCall(id)
        }
        deleteJobTempDir(current)
        if (deleteSavedFile) {
            PlayStoreStorage.deleteMedia(this, current.outputUri)
        }
        db.deleteJob(id)
        _jobs.value = db.listJobs(500)
    }

    fun clearHistory() {
        db.clearHistory()
        _jobs.value = db.listJobs(500)
    }

    private fun deleteJobTempDir(job: DownloadJob) {
        runCatching {
            val dir = File(PlayStoreStorage.tempRoot(this), job.id)
            if (dir.exists()) dir.deleteRecursively()
        }
        job.partPath?.let { pp ->
            runCatching {
                val f = File(pp)
                if (f.exists() && f.canonicalPath.startsWith(PlayStoreStorage.tempRoot(this).canonicalPath)) {
                    f.delete()
                }
            }
        }
    }

    /**
     * Re-classifies every URL in an incoming Device Connect transfer locally using Play Store rules.
     * Unsupported links are rejected honestly rather than extracted.
     */
    fun acceptIncomingTransfer(transferId: String): Int = synchronized(transferLock) {
        val rec = db.getTransfer(transferId) ?: return 0
        if (rec.status != TransferStatus.AWAITING_APPROVAL && rec.status != TransferStatus.RECEIVED) return 0
        var queued = 0
        for (item: TransferQueueItem in rec.items) {
            val enq = enqueueUrl(item.url, titleOverride = item.title)
            if (enq != null) queued++
        }
        val skipped = rec.itemCount - queued
        val msg = when {
            queued == 0 -> "No links were compatible with direct download on this device."
            skipped > 0 -> "Queued $queued compatible item(s); skipped $skipped unsupported link(s)."
            else -> "Queued $queued item(s)."
        }
        deviceConnect.markIncomingDecision(
            transferId,
            if (queued > 0) TransferStatus.ACCEPTED else TransferStatus.FAILED,
            msg,
            queued,
        )
        queued
    }
}
