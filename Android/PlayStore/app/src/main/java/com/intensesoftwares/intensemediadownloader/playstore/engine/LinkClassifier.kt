package com.intensesoftwares.intensemediadownloader.playstore.engine

import com.intensesoftwares.intensemediadownloader.playstore.model.RouteKind
import java.net.URI
import java.security.MessageDigest

data class DirectAudioValidation(
    val exactUrl: String,
    val route: RouteKind,
    val fallbackTitle: String,
    val warning: String? = null,
)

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
    const val DIRECT_SPOTIFY_UNSUPPORTED_MESSAGE =
        "Direct extraction is not available for Spotify links. Spotify URLs are not raw downloadable media streams — use normal Download for Spotify matching."

    private val URL_REGEX = Regex("""https?://[^\s<>"'`]+""", RegexOption.IGNORE_CASE)
    private val YT_ID_REGEX = Regex("""^[A-Za-z0-9_-]{11}$""")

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

    /**
     * Strictly validate a single submitted line for Audio Direct Download without rewriting
     * the URL or performing any network/resolver call.
     */
    fun validateDirectAudioUrl(rawLine: String): Result<DirectAudioValidation> {
        val trimmed = rawLine.trim()
        if (trimmed.isEmpty()) {
            return Result.failure(IllegalArgumentException("Empty line — enter a supported HTTP/HTTPS media URL."))
        }
        if (trimmed.lowercase().startsWith("spotify:")) {
            return Result.failure(IllegalArgumentException(DIRECT_SPOTIFY_UNSUPPORTED_MESSAGE))
        }
        if (trimmed.startsWith("/") || trimmed.startsWith("\\") ||
            trimmed.lowercase().startsWith("file:") ||
            Regex("""^[A-Za-z]:[\\/]""").containsMatchIn(trimmed)
        ) {
            return Result.failure(IllegalArgumentException("Local file paths are not supported by Direct Download. Enter an HTTP/HTTPS media URL."))
        }
        if (trimmed.length > 2048 || trimmed.any { it.isISOControl() }) {
            return Result.failure(IllegalArgumentException("Enter a valid HTTP/HTTPS media URL."))
        }
        val uri = runCatching { URI(trimmed) }.getOrNull()
            ?: return Result.failure(IllegalArgumentException("Enter a valid HTTP/HTTPS media URL. Search text, local paths, and Spotify URIs are not supported by Direct Download."))
        val scheme = uri.scheme?.lowercase()
        if (scheme != "http" && scheme != "https") {
            return Result.failure(IllegalArgumentException("Only http:// and https:// media URLs are supported by Direct Download."))
        }
        if (!uri.userInfo.isNullOrEmpty()) {
            return Result.failure(IllegalArgumentException("URLs containing embedded credentials are not supported by Direct Download."))
        }
        val rawHost = uri.host?.lowercase()?.takeIf { it.isNotBlank() }
            ?: return Result.failure(IllegalArgumentException("URL must include a valid host name."))
        val host = rawHost.removePrefix("www.").removePrefix("m.")

        if (host == "spotify.link" || host == "spotify.com" || host.endsWith(".spotify.com")) {
            return Result.failure(IllegalArgumentException(DIRECT_SPOTIFY_UNSUPPORTED_MESSAGE))
        }

        val isYoutube = host == "music.youtube.com" || host == "youtube.com" ||
            host == "youtu.be" || host.endsWith(".youtube.com")
        if (isYoutube) {
            val route = if (host == "music.youtube.com") RouteKind.YOUTUBE_MUSIC else RouteKind.YOUTUBE
            val videoId = extractYouTubeVideoId(uri, host)
            val playlistId = extractQueryParam(uri, "list")
            val pathLow = uri.path.orEmpty().lowercase()
            val firstSeg = pathLow.split('/').firstOrNull { it.isNotBlank() }.orEmpty()

            if (pathLow.startsWith("/playlist") || (playlistId != null && videoId == null)) {
                return Result.failure(IllegalArgumentException("Direct Download extracts a single media URL (--no-playlist) and does not expand playlists. Use normal Download for playlists."))
            }
            if (videoId == null && (firstSeg.startsWith("@") || firstSeg in setOf("channel", "c", "user", "browse", "results", "feed"))) {
                return Result.failure(IllegalArgumentException("Direct Download requires a single video or media URL, not a channel or browse page."))
            }
            if (videoId == null) {
                return Result.failure(IllegalArgumentException("Could not find a single video ID in this YouTube URL."))
            }
            val warning = if (playlistId != null) {
                "URL also contains a playlist parameter. Direct Download uses --no-playlist and extracts only this single video."
            } else null
            val title = if (route == RouteKind.YOUTUBE_MUSIC) {
                "YouTube Music Audio ($videoId)"
            } else {
                "YouTube Audio ($videoId)"
            }
            return Result.success(DirectAudioValidation(exactUrl = trimmed, route = route, fallbackTitle = title, warning = warning))
        }

        val hash = shortHash(trimmed)
        val route = classify(trimmed)
        val lastSeg = uri.path.orEmpty().split('/').lastOrNull { it.isNotBlank() }.orEmpty()
        val stem = lastSeg.substringBeforeLast('.').replace(Regex("""[%+_\-]"""), " ").trim()
        val fallbackTitle = if (stem.length >= 3 && stem.any { it.isLetterOrDigit() }) {
            "${stem.take(60)} ($hash)"
        } else {
            "$host Audio ($hash)"
        }
        return Result.success(DirectAudioValidation(exactUrl = trimmed, route = route, fallbackTitle = fallbackTitle))
    }

    private fun extractYouTubeVideoId(uri: URI, host: String): String? {
        val parts = uri.path.orEmpty().split('/').filter { it.isNotBlank() }
        if (host.endsWith("youtu.be")) {
            val id = parts.firstOrNull()
            if (id != null && YT_ID_REGEX.matches(id)) return id
        }
        extractQueryParam(uri, "v")?.takeIf { YT_ID_REGEX.matches(it) }?.let { return it }
        if (parts.size >= 2 && parts[0].lowercase() in setOf("shorts", "live", "embed", "v") && YT_ID_REGEX.matches(parts[1])) {
            return parts[1]
        }
        return null
    }

    private fun extractQueryParam(uri: URI, name: String): String? =
        uri.rawQuery?.split('&')
            ?.firstOrNull { it.substringBefore('=') == name }
            ?.substringAfter('=', "")
            ?.takeIf { it.isNotBlank() }

    private fun shortHash(value: String): String {
        val bytes = MessageDigest.getInstance("SHA-256").digest(value.toByteArray(Charsets.UTF_8))
        return bytes.take(4).joinToString("") { "%02x".format(it) }
    }
}
