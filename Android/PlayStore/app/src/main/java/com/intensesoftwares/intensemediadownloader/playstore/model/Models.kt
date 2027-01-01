package com.intensesoftwares.intensemediadownloader.playstore.model

enum class MediaMode(val wire: String) {
    AUDIO("audio"),
    VIDEO("video"),
    AUTO("auto"),
    ;

    companion object {
        fun fromWire(value: String): MediaMode =
            entries.firstOrNull { it.wire == value } ?: AUTO
    }
}

enum class JobStatus(val wire: String, val label: String) {
    QUEUED("queued", "Queued"),
    RESOLVING("resolving", "Resolving"),
    PREPARING("preparing", "Preparing"),
    DOWNLOADING("downloading", "Downloading"),
    CONVERTING("converting", "Converting"),
    PAUSED("paused", "Paused"),
    COMPLETED("completed", "Completed"),
    FAILED("failed", "Failed"),
    CANCELLED("cancelled", "Cancelled"),
    AWAITING_ATTENTION("awaiting_attention", "Attention needed"),
    ;

    val isTerminal: Boolean get() = this == COMPLETED || this == FAILED || this == CANCELLED
    val isActive: Boolean
        get() = this == QUEUED || this == RESOLVING || this == PREPARING ||
            this == DOWNLOADING || this == CONVERTING

    companion object {
        fun fromWire(value: String): JobStatus =
            entries.firstOrNull { it.wire == value } ?: FAILED
    }
}

enum class RouteKind(val wire: String, val label: String) {
    YOUTUBE("youtube", "YouTube"),
    YOUTUBE_MUSIC("youtube_music", "YouTube Music"),
    SPOTIFY("spotify", "Spotify"),
    INSTAGRAM("instagram", "Instagram"),
    THREADS("threads", "Threads"),
    FACEBOOK("facebook", "Facebook"),
    M3U8("m3u8", "M3U8 / HLS"),
    DIRECT("direct", "Direct File"),
    UNSUPPORTED("unsupported", "Unsupported"),
    ;

    companion object {
        fun fromWire(value: String): RouteKind = when (value) {
            "hls" -> M3U8
            "paired_only" -> UNSUPPORTED
            else -> entries.firstOrNull { it.wire == value } ?: DIRECT
        }
    }
}

enum class SaveLocationMode(val key: String, val label: String, val description: String) {
    PUBLIC_DOWNLOADS(
        "public_downloads",
        "Public Downloads",
        "Saves to Download/IntenseMediaDownloader/<Category>/ so files appear in your Files app.",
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
    val saveLocation: SaveLocationMode? = null,
    val directAudio: Boolean = false,
    val thumbnailUrl: String? = null,
    val durationSeconds: Double? = null,
    val metadataWarning: String? = null,
    val artworkWarning: String? = null,
    val createdAt: Long = System.currentTimeMillis(),
    val updatedAt: Long = System.currentTimeMillis(),
)

data class LibraryAudioItem(
    val id: Long,
    val title: String,
    val artist: String,
    val album: String,
    val durationMs: Long,
    val sizeBytes: Long,
    val contentUri: String,
    val mimeType: String,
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
    val notifyIndividualComplete: Boolean = false,
    val notifyIndividualFailed: Boolean = true,
    val notifyQueueComplete: Boolean = true,
    val notifyAttention: Boolean = true,
    val notifyAppUpdate: Boolean = true,
    val notifyToolUpdate: Boolean = false,
    val notifyDeviceConnect: Boolean = true,
    val soundEnabled: Boolean = true,
    val soundIndividualComplete: Boolean = false,
    val soundIndividualFailed: Boolean = true,
    val soundQueueComplete: Boolean = true,
    val soundAttention: Boolean = true,
    val soundAppUpdate: Boolean = false,
    val soundToolUpdate: Boolean = false,
    val soundDeviceConnect: Boolean = true,
    val soundChoice: NotificationSoundChoice = NotificationSoundChoice.SOFT_CHIME,
    val soundVolumePercent: Int = 70,
    val customSoundUri: String? = null,
    val customSoundName: String? = null,
)
