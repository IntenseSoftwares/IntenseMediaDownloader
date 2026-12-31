package com.intensesoftwares.intensemediadownloader.engine

import com.intensesoftwares.intensemediadownloader.model.RouteKind
import java.net.URI

object UrlClassifier {
    private val URL_REGEX = Regex("""https?://[^\s<>"'`]+""", RegexOption.IGNORE_CASE)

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
}
