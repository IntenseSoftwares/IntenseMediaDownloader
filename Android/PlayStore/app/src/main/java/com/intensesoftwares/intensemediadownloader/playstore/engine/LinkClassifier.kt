package com.intensesoftwares.intensemediadownloader.playstore.engine

import com.intensesoftwares.intensemediadownloader.playstore.model.RouteKind
import java.net.URI

enum class LocalSupportStatus {
    DIRECT_FILE,
    OPEN_HLS_STREAM,
    PLATFORM_EXTRACTION,
    UNSUPPORTED,
}

data class LinkAnalysis(
    val url: String,
    val status: LocalSupportStatus,
    val route: RouteKind,
    val label: String,
    val explanation: String,
)

/**
 * Classifies user-supplied links across all supported routes:
 * YouTube, YouTube Music, Spotify (public oEmbed metadata -> YouTube Music match),
 * Instagram, Threads, Facebook, M3U8/HLS streams, and direct HTTP(S) files.
 */
object LinkClassifier {
    private val URL_REGEX = Regex("""https?://[^\s<>"'`]+""", RegexOption.IGNORE_CASE)

    fun extractUrls(text: String): List<String> =
        URL_REGEX.findAll(text)
            .map { it.value.trimEnd('.', ',', ';', ':', '!', ')', ']', '}', '>', '\'', '"') }
            .filter { it.length <= 2048 && it.none { ch -> ch.isISOControl() } }
            .distinct()
            .toList()

    fun classify(rawInput: String): RouteKind = analyze(rawInput).route

    fun analyze(rawInput: String): LinkAnalysis {
        val url = rawInput.trim()
        if (url.isEmpty() || url.length > 2048 || url.any { it.isISOControl() }) {
            return LinkAnalysis(
                url,
                LocalSupportStatus.UNSUPPORTED,
                RouteKind.UNSUPPORTED,
                RouteKind.UNSUPPORTED.label,
                "Enter a valid link.",
            )
        }
        val uri = runCatching { URI(url) }.getOrNull()
            ?: return LinkAnalysis(
                url,
                LocalSupportStatus.UNSUPPORTED,
                RouteKind.UNSUPPORTED,
                RouteKind.UNSUPPORTED.label,
                "Enter a valid HTTP or HTTPS link.",
            )
        if (!uri.userInfo.isNullOrEmpty()) {
            return LinkAnalysis(
                url,
                LocalSupportStatus.UNSUPPORTED,
                RouteKind.UNSUPPORTED,
                RouteKind.UNSUPPORTED.label,
                "Links containing embedded credentials are not supported.",
            )
        }
        val scheme = uri.scheme?.lowercase()
        if (scheme != "http" && scheme != "https") {
            return LinkAnalysis(
                url,
                LocalSupportStatus.UNSUPPORTED,
                RouteKind.UNSUPPORTED,
                RouteKind.UNSUPPORTED.label,
                "Only HTTP and HTTPS links are supported.",
            )
        }
        val host = uri.host?.lowercase()?.removePrefix("www.") ?: ""
        if (host.isEmpty()) {
            return LinkAnalysis(
                url,
                LocalSupportStatus.UNSUPPORTED,
                RouteKind.UNSUPPORTED,
                RouteKind.UNSUPPORTED.label,
                "Enter a valid link with a host.",
            )
        }
        val path = uri.path?.lowercase().orEmpty()

        return when {
            host == "music.youtube.com" -> LinkAnalysis(
                url,
                LocalSupportStatus.PLATFORM_EXTRACTION,
                RouteKind.YOUTUBE_MUSIC,
                RouteKind.YOUTUBE_MUSIC.label,
                "Audio or video ready to download.",
            )
            host == "youtube.com" || host == "m.youtube.com" || host == "youtu.be" || host.endsWith(".youtube.com") -> LinkAnalysis(
                url,
                LocalSupportStatus.PLATFORM_EXTRACTION,
                RouteKind.YOUTUBE,
                RouteKind.YOUTUBE.label,
                "Choose audio or video format and quality.",
            )
            host == "open.spotify.com" || host == "play.spotify.com" || host == "spotify.link" -> LinkAnalysis(
                url,
                LocalSupportStatus.PLATFORM_EXTRACTION,
                RouteKind.SPOTIFY,
                RouteKind.SPOTIFY.label,
                "Matches public Spotify metadata on YouTube Music (no DRM bypass).",
            )
            host == "instagram.com" || host == "m.instagram.com" || host.endsWith(".instagram.com") -> LinkAnalysis(
                url,
                LocalSupportStatus.PLATFORM_EXTRACTION,
                RouteKind.INSTAGRAM,
                RouteKind.INSTAGRAM.label,
                "Public post, reel, or media ready to download.",
            )
            host == "threads.net" || host == "threads.com" || host.endsWith(".threads.net") || host.endsWith(".threads.com") -> LinkAnalysis(
                url,
                LocalSupportStatus.PLATFORM_EXTRACTION,
                RouteKind.THREADS,
                RouteKind.THREADS.label,
                "Public Threads media ready to download.",
            )
            host == "facebook.com" || host == "m.facebook.com" || host == "fb.watch" || host == "fb.com" || host.endsWith(".facebook.com") -> LinkAnalysis(
                url,
                LocalSupportStatus.PLATFORM_EXTRACTION,
                RouteKind.FACEBOOK,
                RouteKind.FACEBOOK.label,
                "Public Facebook video or audio ready to download.",
            )
            path.endsWith(".m3u8") || url.contains(".m3u8?", ignoreCase = true) -> LinkAnalysis(
                url,
                LocalSupportStatus.OPEN_HLS_STREAM,
                RouteKind.M3U8,
                RouteKind.M3U8.label,
                "Non-DRM HLS stream ready to inspect and download.",
            )
            else -> LinkAnalysis(
                url,
                LocalSupportStatus.DIRECT_FILE,
                RouteKind.DIRECT,
                RouteKind.DIRECT.label,
                "Direct file download; optionally convert media format.",
            )
        }
    }
}
