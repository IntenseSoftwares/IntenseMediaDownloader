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
 * Classifies links honestly for the Google Play edition using neutral UI labels:
 * - Only direct publicly accessible HTTPS files and finite non-DRM HLS playlists are downloaded locally.
 * - Cleartext HTTP links and desktop-only streaming platforms are NOT extracted on this device;
 *   they are reported as unsupported for direct download (and may optionally be sent by the user
 *   to a paired desktop installation over local Wi-Fi via `IMD-DC-v1`).
 */
object LinkClassifier {
    private val URL_REGEX = Regex("""https?://[^\s<>"'`]+""", RegexOption.IGNORE_CASE)

    // Internal host list kept strictly for honest routing & policy compliance (not shown as a provider catalog in the UI).
    private val DESKTOP_ONLY_HOSTS = listOf(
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
        "fb.com",
    )

    fun extractUrls(text: String): List<String> =
        URL_REGEX.findAll(text)
            .map { it.value.trimEnd('.', ',', ';', ':', '!', ')', ']', '}', '>', '\'', '"') }
            .filter { it.length <= 2048 && it.none { ch -> ch.isISOControl() } }
            .distinct()
            .toList()

    fun analyze(rawInput: String): LinkAnalysis {
        val url = rawInput.trim()
        if (url.isEmpty() || url.length > 2048 || url.any { it.isISOControl() }) {
            return LinkAnalysis(
                url,
                LocalSupportStatus.UNSUPPORTED,
                "Unsupported link",
                "Enter a valid link.",
            )
        }
        val uri = runCatching { URI(url) }.getOrNull()
            ?: return LinkAnalysis(
                url,
                LocalSupportStatus.UNSUPPORTED,
                "Unsupported link",
                "Enter a valid HTTPS link.",
            )
        if (!uri.userInfo.isNullOrEmpty()) {
            return LinkAnalysis(
                url,
                LocalSupportStatus.UNSUPPORTED,
                "Unsupported link",
                "Links containing embedded credentials are not supported.",
            )
        }
        val scheme = uri.scheme?.lowercase()
        if (scheme != "https") {
            return LinkAnalysis(
                url,
                if (scheme == "http") LocalSupportStatus.SEND_TO_WINDOWS_ONLY else LocalSupportStatus.UNSUPPORTED,
                "Unsupported link",
                if (scheme == "http") {
                    "Only encrypted HTTPS links can be downloaded directly on this device."
                } else {
                    "Only HTTPS links are supported."
                },
            )
        }
        val host = uri.host?.lowercase()?.removePrefix("www.")?.removePrefix("m.") ?: ""
        if (host.isEmpty()) {
            return LinkAnalysis(
                url,
                LocalSupportStatus.UNSUPPORTED,
                "Unsupported link",
                "Enter a valid HTTPS link.",
            )
        }
        val path = uri.path?.lowercase().orEmpty()

        if (DESKTOP_ONLY_HOSTS.any { host == it || host.endsWith(".$it") }) {
            return LinkAnalysis(
                url,
                LocalSupportStatus.SEND_TO_WINDOWS_ONLY,
                "Unsupported link",
                "This link cannot be downloaded directly on this device.",
            )
        }
        if (path.endsWith(".m3u8") || url.contains(".m3u8?", ignoreCase = true)) {
            return LinkAnalysis(
                url,
                LocalSupportStatus.OPEN_HLS_STREAM,
                "Media stream",
                "Compatible stream ready to inspect and download.",
            )
        }
        return LinkAnalysis(
            url,
            LocalSupportStatus.DIRECT_FILE,
            "Direct link",
            "Ready to download if publicly accessible.",
        )
    }
}
