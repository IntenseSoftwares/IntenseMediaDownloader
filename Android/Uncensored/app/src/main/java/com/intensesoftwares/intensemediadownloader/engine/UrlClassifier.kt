package com.intensesoftwares.intensemediadownloader.engine

import com.intensesoftwares.intensemediadownloader.model.RouteKind
import java.net.URI
import java.security.MessageDigest

data class DirectAudioValidation(
    val exactUrl: String,
    val route: RouteKind,
    val fallbackTitle: String,
    val warning: String? = null,
)

object UrlClassifier {
    const val DIRECT_SPOTIFY_UNSUPPORTED_MESSAGE =
        "Direct extraction is not available for Spotify links. Spotify URLs are not raw downloadable media streams — use normal Download for Spotify matching."

    private val URL_REGEX = Regex("""https?://[^\s<>"'`]+""", RegexOption.IGNORE_CASE)
    private val YT_ID_REGEX = Regex("""^[A-Za-z0-9_-]{11}$""")

    fun extractUrls(text: String): List<String> =
        URL_REGEX.findAll(text)
            .map { it.value.trimEnd('.', ',', ';', ')', ']', '}') }
            .distinct()
            .toList()

    fun classify(rawUrl: String): RouteKind {
        val trimmed = rawUrl.trim()
        val uri = runCatching { URI(trimmed) }.getOrNull() ?: return RouteKind.UNSUPPORTED
        val scheme = uri.scheme?.lowercase() ?: return RouteKind.UNSUPPORTED
        if (scheme != "http" && scheme != "https") return RouteKind.UNSUPPORTED
        val host = uri.host?.lowercase()?.removePrefix("www.") ?: return RouteKind.UNSUPPORTED
        val path = uri.path?.lowercase().orEmpty()

        return when {
            host == "music.youtube.com" -> RouteKind.YOUTUBE_MUSIC
            host == "youtube.com" || host == "m.youtube.com" || host == "youtu.be" -> RouteKind.YOUTUBE
            host == "open.spotify.com" || host == "play.spotify.com" || host == "spotify.link" -> RouteKind.SPOTIFY
            host == "instagram.com" || host == "m.instagram.com" -> RouteKind.INSTAGRAM
            host == "threads.net" || host == "threads.com" -> RouteKind.THREADS
            host == "facebook.com" || host == "m.facebook.com" || host == "fb.watch" || host == "fb.com" -> RouteKind.FACEBOOK
            path.endsWith(".m3u8") || trimmed.contains(".m3u8?", ignoreCase = true) -> RouteKind.M3U8
            else -> RouteKind.DIRECT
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
