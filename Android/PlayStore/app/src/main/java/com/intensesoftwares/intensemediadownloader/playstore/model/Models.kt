package com.intensesoftwares.intensemediadownloader.playstore.model

enum class MediaMode(val wire: String) {
    AUTO("auto"),
    AUDIO("audio"),
    VIDEO("video"),
    ;

    companion object {
        fun fromWire(value: String): MediaMode =
            entries.firstOrNull { it.wire == value } ?: AUTO
    }
}

enum class JobStatus(val wire: String, val label: String) {
    QUEUED("queued", "Queued"),
    PREPARING("preparing", "Preparing"),
    DOWNLOADING("downloading", "Downloading"),
    PAUSED("paused", "Paused"),
    COMPLETED("completed", "Completed"),
    FAILED("failed", "Failed"),
    CANCELLED("cancelled", "Cancelled"),
    ;

    val isTerminal: Boolean get() = this == COMPLETED || this == FAILED || this == CANCELLED
    val isActive: Boolean get() = this == QUEUED || this == PREPARING || this == DOWNLOADING

    companion object {
        fun fromWire(value: String): JobStatus =
            entries.firstOrNull { it.wire == value } ?: FAILED
    }
}

enum class RouteKind(val wire: String, val label: String) {
    DIRECT("direct", "Direct file"),
    HLS("hls", "Media stream"),
    PAIRED_ONLY("paired_only", "Unsupported link"),
    UNSUPPORTED("unsupported", "Unsupported link"),
    ;

    companion object {
        fun fromWire(value: String): RouteKind =
            entries.firstOrNull { it.wire == value } ?: DIRECT
    }
}

enum class SaveLocationMode(val key: String, val label: String, val description: String) {
    PUBLIC_DOWNLOADS(
        "public_downloads",
        "Public Downloads",
        "Saves to Download/IntenseMediaDownloader so files appear in your device's Files app.",
    ),
    APP_STORAGE(
        "app_storage",
        "App storage",
        "Saves inside this app's private storage.",
    ),
    ;

    companion object {
        fun fromKey(key: String?): SaveLocationMode =
            entries.firstOrNull { it.key == key } ?: PUBLIC_DOWNLOADS
    }
}

data class DownloadJob(
    val id: String,
    val url: String,
    val title: String,
    val route: RouteKind,
    val mode: MediaMode = MediaMode.AUTO,
    val outputFormat: String = "original",
    val qualityHint: String = "",
    val status: JobStatus,
    val progressPercent: Int = 0,
    val bytesDownloaded: Long = 0L,
    val totalBytes: Long = -1L,
    val speedBps: Long = 0L,
    val outputPath: String? = null,
    val outputUri: String? = null,
    val mimeType: String? = null,
    val relativePath: String? = null,
    val errorMessage: String? = null,
    val etag: String? = null,
    val lastModified: String? = null,
    val partPath: String? = null,
    val selectedVariantUrl: String? = null,
    val createdAt: Long = System.currentTimeMillis(),
    val updatedAt: Long = System.currentTimeMillis(),
)

enum class NotificationSoundChoice(val key: String, val label: String) {
    SOFT_CHIME("soft_chime", "Soft Chime"),
    CRYSTAL_BELL("crystal_bell", "Crystal Bell"),
    WARM_TONE("warm_tone", "Warm Tone"),
    SUBTLE_DROP("subtle_drop", "Subtle Drop"),
    CUSTOM("custom", "Custom audio…"),
    ;

    companion object {
        fun fromKey(key: String?): NotificationSoundChoice =
            entries.firstOrNull { it.key == key } ?: SOFT_CHIME
    }
}

data class NotificationPreferences(
    val notifyIndividualComplete: Boolean = true,
    val notifyIndividualFailed: Boolean = true,
    val notifyQueueComplete: Boolean = true,
    val notifyAttention: Boolean = true,
    val notifyDeviceConnect: Boolean = true,
    val soundEnabled: Boolean = true,
    val soundIndividualComplete: Boolean = true,
    val soundIndividualFailed: Boolean = true,
    val soundQueueComplete: Boolean = true,
    val soundAttention: Boolean = true,
    val soundDeviceConnect: Boolean = true,
    val soundChoice: NotificationSoundChoice = NotificationSoundChoice.SOFT_CHIME,
    val soundVolumePercent: Int = 70,
    val customSoundUri: String? = null,
    val customSoundName: String? = null,
)
