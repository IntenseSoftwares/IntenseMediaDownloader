package com.intensesoftwares.intensemediadownloader.playstore.engine

import java.net.URI

internal sealed interface ParsedHlsPlaylist {
    data class Master(val selectedVariantUrl: String) : ParsedHlsPlaylist

    data class Media(
        val initSegmentUrl: String?,
        val segmentUrls: List<String>,
        val outputExtension: String,
    ) : ParsedHlsPlaylist
}

internal object HlsPlaylistParser {
    const val MAX_PLAYLIST_BYTES = 1_048_576
    private const val MAX_SEGMENTS = 10_000

    fun isEncrypted(text: String): Boolean =
        text.lineSequence().any { line ->
            val trimmed = line.trim()
            val isKeyTag = trimmed.startsWith("#EXT-X-KEY:", ignoreCase = true) ||
                trimmed.startsWith("#EXT-X-SESSION-KEY:", ignoreCase = true)
            if (!isKeyTag) {
                false
            } else {
                val method = attributeValue(trimmed.substringAfter(':'), "METHOD")
                !method.equals("NONE", ignoreCase = true)
            }
        }

    fun parse(playlistUrl: String, text: String): ParsedHlsPlaylist {
        val lines = text.lineSequence().map(String::trim).filter(String::isNotEmpty).toList()
        require(lines.firstOrNull().equals("#EXTM3U", ignoreCase = true)) {
            "The server did not return a valid HLS playlist."
        }
        require(!isEncrypted(text)) {
            "Encrypted or DRM-protected HLS streams are not supported."
        }
        require(
            lines.none { line ->
                line.startsWith("#EXT-X-BYTERANGE:", ignoreCase = true) ||
                    line.startsWith("#EXT-X-I-FRAMES-ONLY", ignoreCase = true) ||
                    line.startsWith("#EXT-X-PART:", ignoreCase = true) ||
                    line.startsWith("#EXT-X-PRELOAD-HINT:", ignoreCase = true) ||
                    line.startsWith("#EXT-X-SKIP:", ignoreCase = true) ||
                    line.startsWith("#EXT-X-DISCONTINUITY", ignoreCase = true)
            },
        ) {
            "This HLS playlist uses a feature that this downloader does not support."
        }

        if (lines.any { it.startsWith("#EXT-X-STREAM-INF:", ignoreCase = true) }) {
            return parseMasterPlaylist(playlistUrl, lines)
        }

        require(lines.any { it.equals("#EXT-X-ENDLIST", ignoreCase = true) }) {
            "Live HLS playlists cannot be saved as a complete download."
        }

        val mapLines = lines.filter { it.startsWith("#EXT-X-MAP:", ignoreCase = true) }
        require(mapLines.size <= 1) { "Multiple HLS initialization segments are not supported." }
        val initSegmentUrl = mapLines.firstOrNull()?.let { line ->
            val attributes = line.substringAfter(':')
            require(attributeValue(attributes, "BYTERANGE") == null) {
                "HLS byte-range initialization segments are not supported."
            }
            val uri = attributeValue(attributes, "URI")
                ?: error("The HLS initialization segment URL is missing.")
            resolveHttpsUrl(playlistUrl, uri)
        }

        val segmentUrls = lines
            .filterNot { it.startsWith("#") }
            .map { resolveHttpsUrl(playlistUrl, it) }
        require(segmentUrls.isNotEmpty()) { "The HLS playlist does not contain media segments." }
        require(segmentUrls.size <= MAX_SEGMENTS) { "The HLS playlist has too many media segments." }

        return ParsedHlsPlaylist.Media(
            initSegmentUrl = initSegmentUrl,
            segmentUrls = segmentUrls,
            outputExtension = outputExtension(initSegmentUrl, segmentUrls.first()),
        )
    }

    private fun parseMasterPlaylist(playlistUrl: String, lines: List<String>): ParsedHlsPlaylist.Master {
        val externalAudio = lines.any { line ->
            line.startsWith("#EXT-X-MEDIA:", ignoreCase = true) &&
                attributeValue(line.substringAfter(':'), "TYPE").equals("AUDIO", ignoreCase = true) &&
                attributeValue(line.substringAfter(':'), "URI") != null
        }
        require(!externalAudio) {
            "HLS playlists with separate audio tracks are not supported."
        }

        val variants = mutableListOf<Pair<Long, String>>()
        lines.forEachIndexed { index, line ->
            if (!line.startsWith("#EXT-X-STREAM-INF:", ignoreCase = true)) return@forEachIndexed

            val attributes = line.substringAfter(':')
            require(attributeValue(attributes, "AUDIO") == null) {
                "HLS playlists with separate audio tracks are not supported."
            }
            val bandwidth = attributeValue(attributes, "BANDWIDTH")?.toLongOrNull() ?: 0L
            val variantPath = lines.drop(index + 1).firstOrNull { !it.startsWith("#") }
                ?: error("The HLS variant playlist URL is missing.")
            variants += bandwidth to resolveHttpsUrl(playlistUrl, variantPath)
        }

        val selected = variants.maxByOrNull { it.first }
            ?: error("The HLS master playlist does not contain a supported media variant.")
        return ParsedHlsPlaylist.Master(selected.second)
    }

    private fun resolveHttpsUrl(baseUrl: String, reference: String): String {
        val resolved = URI(baseUrl).resolve(reference.trim())
        require(resolved.scheme.equals("https", ignoreCase = true) && !resolved.host.isNullOrBlank()) {
            "HLS media segments must use publicly accessible HTTPS URLs."
        }
        require(resolved.userInfo == null) { "Credentials in HLS media URLs are not supported." }
        return resolved.toASCIIString()
    }

    private fun attributeValue(attributes: String, name: String): String? {
        val match = Regex("""(?:^|,)\s*$name=("([^"]*)"|[^,]*)""", RegexOption.IGNORE_CASE)
            .find(attributes)
            ?: return null
        return match.groupValues[1].removeSurrounding("\"").trim()
    }

    private fun outputExtension(initSegmentUrl: String?, firstSegmentUrl: String): String {
        if (initSegmentUrl != null) return "mp4"
        val extension = URI(firstSegmentUrl).path.orEmpty().substringAfterLast('.', "").lowercase()
        return when (extension) {
            "aac", "m4a", "mp4", "ts", "vtt" -> extension
            "m4s" -> "mp4"
            else -> "ts"
        }
    }
}
