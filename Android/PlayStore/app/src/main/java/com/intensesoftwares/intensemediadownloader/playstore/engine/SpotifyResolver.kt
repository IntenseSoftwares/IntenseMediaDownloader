package com.intensesoftwares.intensemediadownloader.playstore.engine

import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONObject
import java.net.URLEncoder
import java.nio.charset.StandardCharsets
import java.util.concurrent.TimeUnit

data class SpotifyResolvedTrack(
    val title: String,
    val artist: String,
    val ytmSearchQuery: String,
)

/**
 * Resolves public Spotify track/album/playlist metadata via Spotify's public oEmbed endpoint
 * (zero credentials, never bypasses DRM or accounts) for matching on YouTube Music.
 */
object SpotifyResolver {
    private val client = OkHttpClient.Builder()
        .connectTimeout(15, TimeUnit.SECONDS)
        .readTimeout(15, TimeUnit.SECONDS)
        .build()

    fun resolvePublicTrack(spotifyUrl: String): Result<SpotifyResolvedTrack> = runCatching {
        val encoded = URLEncoder.encode(spotifyUrl.trim(), StandardCharsets.UTF_8.name())
        val req = Request.Builder()
            .url("https://open.spotify.com/oembed?url=$encoded")
            .header("User-Agent", "IntenseMediaDownloader/5.1.0 (Android)")
            .build()
        val body = client.newCall(req).execute().use { resp ->
            if (!resp.isSuccessful) error("Could not read Spotify public metadata (HTTP ${resp.code}).")
            resp.body?.string().orEmpty()
        }
        val json = JSONObject(body)
        val rawTitle = json.optString("title").trim()
        val author = json.optString("author_name").trim()
        require(rawTitle.isNotBlank()) { "Spotify metadata did not return a title." }
        val query = if (author.isNotBlank()) "$author - $rawTitle" else rawTitle
        SpotifyResolvedTrack(
            title = rawTitle,
            artist = author,
            ytmSearchQuery = "ytsearch1:$query official audio",
        )
    }
}
