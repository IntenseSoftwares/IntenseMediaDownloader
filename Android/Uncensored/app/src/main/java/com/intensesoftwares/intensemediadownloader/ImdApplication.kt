package com.intensesoftwares.intensemediadownloader

import android.app.Application
import android.util.Log
import com.intensesoftwares.intensemediadownloader.data.ImdDatabase
import com.intensesoftwares.intensemediadownloader.data.PreferencesStore
import com.intensesoftwares.intensemediadownloader.deviceconnect.DeviceConnectService
import com.intensesoftwares.intensemediadownloader.deviceconnect.TransferQueueItem
import com.intensesoftwares.intensemediadownloader.deviceconnect.TransferStatus
import com.intensesoftwares.intensemediadownloader.engine.ConverterEngine
import com.intensesoftwares.intensemediadownloader.engine.DirectHlsEngine
import com.intensesoftwares.intensemediadownloader.engine.DownloadForegroundService
import com.intensesoftwares.intensemediadownloader.engine.MediaStorageHelper
import com.intensesoftwares.intensemediadownloader.engine.UrlClassifier
import com.intensesoftwares.intensemediadownloader.engine.YtDlpEngine
import com.intensesoftwares.intensemediadownloader.model.DownloadJob
import com.intensesoftwares.intensemediadownloader.model.JobStatus
import com.intensesoftwares.intensemediadownloader.model.MediaMode
import com.intensesoftwares.intensemediadownloader.model.RouteKind
import com.intensesoftwares.intensemediadownloader.notify.NotificationHelper
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import java.util.UUID

class ImdApplication : Application() {
    private val appScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val transferLock = Any()
    lateinit var prefs: PreferencesStore
        private set
    lateinit var db: ImdDatabase
        private set
    lateinit var notifications: NotificationHelper
        private set
    lateinit var directHlsEngine: DirectHlsEngine
        private set
    lateinit var ytDlpEngine: YtDlpEngine
        private set
    lateinit var converterEngine: ConverterEngine
        private set
    lateinit var deviceConnect: DeviceConnectService
        private set

    private val _jobs = MutableStateFlow<List<DownloadJob>>(emptyList())
    val jobs: StateFlow<List<DownloadJob>> = _jobs.asStateFlow()

    override fun onCreate() {
        super.onCreate()
        prefs = PreferencesStore(this)
        db = ImdDatabase(this)
        db.reconcileInterruptedJobs()
        notifications = NotificationHelper(this, prefs)
        notifications.ensureChannels()
        directHlsEngine = DirectHlsEngine(this)
        ytDlpEngine = YtDlpEngine(this)
        converterEngine = ConverterEngine(this)
        deviceConnect = DeviceConnectService(this, prefs, db, notifications)
        deviceConnect.onAutoAcceptTransfer = { tid ->
            appScope.launch {
                val queued = acceptIncomingTransfer(tid)
                val rec = db.getTransfer(tid)
                val peer = rec?.peerDeviceName ?: "paired device"
                notifications.notifyEvent(
                    "device_connect",
                    "Auto-accepted download queue",
                    "Queued $queued item(s) from $peer.",
                )
            }
        }
        _jobs.value = db.listJobs(300)
        prefs.ensureFirstInstallThemeDefault(hasExistingDbData = _jobs.value.isNotEmpty())
        appScope.launch {
            runCatching { MediaStorageHelper.cleanupStaleTempDirs(this@ImdApplication) }
                .onFailure { Log.w("ImdApp", "Temp cleanup failed: ${it.javaClass.simpleName}") }
        }
        // Only start LAN listener if user explicitly enabled Device Connect previously.
        deviceConnect.startIfEnabled()
    }

    fun listJobs(): List<DownloadJob> = _jobs.value

    fun enqueueUrl(
        rawUrl: String,
        mode: MediaMode,
        outputFormat: String,
        qualityHint: String,
        titleOverride: String? = null,
    ): DownloadJob {
        val cleanUrl = rawUrl.trim()
        val route = UrlClassifier.classify(cleanUrl)
        val job = DownloadJob(
            id = "aj_${UUID.randomUUID().toString().replace("-", "").take(12)}",
            url = cleanUrl,
            title = titleOverride?.takeIf { it.isNotBlank() } ?: "${route.label} item",
            route = route,
            mode = mode,
            outputFormat = outputFormat,
            qualityHint = qualityHint,
            status = JobStatus.QUEUED,
        )
        db.upsertJob(job)
        _jobs.value = db.listJobs(300)
        DownloadForegroundService.enqueue(this, job.id)
        return job
    }

    /**
     * Queue a single validated URL strictly for Audio Direct Download without rewriting
     * the URL or routing through Spotify/metadata resolvers.
     */
    fun enqueueDirectAudioUrl(
        rawUrl: String,
        outputFormat: String,
        qualityHint: String,
    ): Result<Pair<DownloadJob, String?>> {
        val validated = UrlClassifier.validateDirectAudioUrl(rawUrl).getOrElse {
            return Result.failure(it)
        }
        val job = DownloadJob(
            id = "aj_${UUID.randomUUID().toString().replace("-", "").take(12)}",
            url = validated.exactUrl,
            title = validated.fallbackTitle,
            route = validated.route,
            mode = MediaMode.AUDIO,
            outputFormat = outputFormat,
            qualityHint = qualityHint,
            status = JobStatus.QUEUED,
            directAudio = true,
        )
        db.upsertJob(job)
        _jobs.value = db.listJobs(300)
        DownloadForegroundService.enqueue(this, job.id)
        return Result.success(job to validated.warning)
    }

    fun updateJob(job: DownloadJob) {
        db.upsertJob(job)
        _jobs.value = db.listJobs(300)
    }

    fun retryJob(job: DownloadJob) {
        val reset = job.copy(status = JobStatus.QUEUED, progressPercent = 0, errorMessage = null, updatedAt = System.currentTimeMillis())
        updateJob(reset)
        DownloadForegroundService.enqueue(this, reset.id)
    }

    fun cancelJob(id: String) {
        val current = _jobs.value.firstOrNull { it.id == id } ?: return
        if (current.status.isTerminal) return
        DownloadForegroundService.cancel(this, id)
        updateJob(
            current.copy(
                status = JobStatus.CANCELLED,
                errorMessage = "Cancelled by user.",
                updatedAt = System.currentTimeMillis(),
            ),
        )
    }

    fun removeJob(id: String) {
        DownloadForegroundService.cancel(this, id)
        db.deleteJob(id)
        _jobs.value = db.listJobs(300)
    }

    fun clearCompleted() {
        db.clearCompletedAndCancelled()
        _jobs.value = db.listJobs(300)
    }

    /**
     * Re-classifies every URL in an accepted incoming Device Connect transfer locally
     * (never trusts client_category_hint) and adds valid items to the foreground queue.
     */
    fun acceptIncomingTransfer(transferId: String): Int = synchronized(transferLock) {
        val rec = db.getTransfer(transferId) ?: return 0
        if (rec.status != TransferStatus.AWAITING_APPROVAL && rec.status != TransferStatus.RECEIVED) return 0
        var queued = 0
        for (item: TransferQueueItem in rec.items) {
            val route = UrlClassifier.classify(item.url)
            if (route == RouteKind.UNSUPPORTED) continue
            val mode = when (item.mode.lowercase()) {
                "video" -> MediaMode.VIDEO
                "audio" -> MediaMode.AUDIO
                else -> MediaMode.AUTO
            }
            val fmt = item.outputFormat?.takeIf { it != "original" }
                ?: if (mode == MediaMode.AUDIO) prefs.defaultAudioFormat else prefs.defaultVideoFormat
            enqueueUrl(item.url, mode, fmt, item.qualityHint ?: prefs.defaultVideoQuality, item.title)
            queued++
        }
        deviceConnect.markIncomingDecision(
            transferId,
            if (queued > 0) TransferStatus.ACCEPTED else TransferStatus.FAILED,
            "Queued $queued of ${rec.itemCount} item(s) locally.",
            queued,
        )
        queued
    }
}
