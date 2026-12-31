package com.intensesoftwares.intensemediadownloader.playstore.engine

import java.net.URI

enum class LocalSupportStatus {
    DIRECT_FILE,
    OPEN_HLS_STREAM,
    SEND_TO_WINDOWS_ONLY,
    UNSUPPORTED,
}

data class LinkAnalysis(
    val url: String,
    val status: LocalSupportStatus,
    val label: String,
    val explanation: String,
)

/**
 * Classifies links honestly for the Google Play edition:
 * - Only direct publicly accessible HTTPS files and non-DRM HLS playlists are saved locally.
 * - Platform links requiring desktop workflows are NOT extracted here and may instead be forwarded
 *   by the user to a paired Windows Intense Media Downloader instance over local Wi-Fi.
 */
object LinkClassifier {
    private val WINDOWS_ROUTABLE_HOSTS = listOf(
        "youtube.com",
        "youtu.be",
        "music.youtube.com",
        "spotify.com",
        "spotify.link",
        "instagram.com",
        "threads.net",
        "threads.com",
        "facebook.com",
        "fb.watch",
    )

    fun analyze(rawInput: String): LinkAnalysis {
        val url = rawInput.trim()
        if (url.isEmpty() || url.length > 2048 || url.any { it.isISOControl() }) {
            return LinkAnalysis(url, LocalSupportStatus.UNSUPPORTED, "Invalid link", "Enter a valid HTTPS URL.")
        }
        val uri = runCatching { URI(url) }.getOrNull()
            ?: return LinkAnalysis(url, LocalSupportStatus.UNSUPPORTED, "Invalid link", "Enter a valid HTTPS URL.")
        val scheme = uri.scheme?.lowercase()
        if (scheme != "https") {
            return LinkAnalysis(
                url,
                if (scheme == "http") LocalSupportStatus.SEND_TO_WINDOWS_ONLY else LocalSupportStatus.UNSUPPORTED,
                if (scheme == "http") "HTTP link" else "Unsupported scheme",
                if (scheme == "http") "Play Store build uses HTTPS for local downloads. You can send this link to a paired Windows device." else "Only HTTPS links are supported.",
            )
        }
        val host = uri.host?.lowercase()?.removePrefix("www.") ?: ""
        if (host.isEmpty()) {
            return LinkAnalysis(url, LocalSupportStatus.UNSUPPORTED, "Invalid link", "Enter a valid HTTPS URL.")
        }
        val path = uri.path?.lowercase().orEmpty()

        if (WINDOWS_ROUTABLE_HOSTS.any { host == it || host.endsWith(".$it") }) {
            return LinkAnalysis(
                url,
                LocalSupportStatus.SEND_TO_WINDOWS_ONLY,
                "Windows pairing recommended",
                "This service is not downloaded directly by the Play Store edition. If you have a paired Windows PC running Intense Media Downloader on the same Wi-Fi, you can send the link there.",
            )
        }
        if (path.endsWith(".m3u8") || url.contains(".m3u8?", ignoreCase = true)) {
            return LinkAnalysis(
                url,
                LocalSupportStatus.OPEN_HLS_STREAM,
                "Open HLS playlist",
                "Finite non-DRM HLS streams with HTTPS media segments can be saved locally. Live, encrypted, byte-range, and separate-audio playlists are not supported.",
            )
        }
        return LinkAnalysis(
            url,
            LocalSupportStatus.DIRECT_FILE,
            "Direct HTTPS resource",
            "Ready to inspect metadata and download if publicly accessible.",
        )
    }
}
