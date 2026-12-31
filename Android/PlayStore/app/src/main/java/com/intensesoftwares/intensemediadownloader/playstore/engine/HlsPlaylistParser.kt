package com.intensesoftwares.intensemediadownloader.playstore.engine

import java.net.URI

internal data class HlsByteRange(
    val start: Long,
    val length: Long,
) {
    val endInclusive: Long get() = start + length - 1L
}

internal data class HlsSegment(
    val url: String,
    val byteRange: HlsByteRange? = null,
)

internal data class HlsVariant(
    val url: String,
    val bandwidth: Long,
    val resolution: String?,
    val audioPlaylistUrl: String? = null,
) {
    val displayLabel: String
        get() = when {
            !resolution.isNullOrBlank() && bandwidth > 0L -> "$resolution · ${bandwidth / 1000} kbps"
            !resolution.isNullOrBlank() -> resolution
            bandwidth > 0L -> "${bandwidth / 1000} kbps"
            else -> "Standard quality"
        }
}

internal sealed interface ParsedHlsPlaylist {
    data class Master(
        val selectedVariantUrl: String,
        val variants: List<HlsVariant>,
        val selectedAudioPlaylistUrl: String? = null,
    ) : ParsedHlsPlaylist

    data class Media(
        val initSegment: HlsSegment?,
        val segments: List<HlsSegment>,
        val outputExtension: String,
    ) : ParsedHlsPlaylist {
        val initSegmentUrl: String? get() = initSegment?.url
        val segmentUrls: List<String> get() = segments.map { it.url }
    }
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
            "The server did not return a valid media playlist."
        }
        require(!isEncrypted(text)) {
            "Encrypted or DRM-protected streams are not supported."
        }
        require(
            lines.none { line ->
                line.startsWith("#EXT-X-I-FRAMES-ONLY", ignoreCase = true) ||
                    line.startsWith("#EXT-X-PART:", ignoreCase = true) ||
                    line.startsWith("#EXT-X-PRELOAD-HINT:", ignoreCase = true) ||
                    line.startsWith("#EXT-X-SKIP:", ignoreCase = true) ||
                    line.startsWith("#EXT-X-DISCONTINUITY", ignoreCase = true)
            },
        ) {
            "This stream uses an unsupported playlist format."
        }

        if (lines.any { it.startsWith("#EXT-X-STREAM-INF:", ignoreCase = true) }) {
            return parseMasterPlaylist(playlistUrl, lines)
        }

        require(lines.any { it.equals("#EXT-X-ENDLIST", ignoreCase = true) }) {
            "Live streams cannot be saved as a complete download."
        }

        val mapLines = lines.filter { it.startsWith("#EXT-X-MAP:", ignoreCase = true) }
        require(mapLines.size <= 1) { "Multiple initialization segments are not supported." }
        val initSegment = mapLines.firstOrNull()?.let { line ->
            val attributes = line.substringAfter(':')
            val uri = attributeValue(attributes, "URI")
                ?: error("The stream initialization segment URL is missing.")
            val mapRange = attributeValue(attributes, "BYTERANGE")?.let { raw ->
                parseByteRange(raw, null)
            }
            HlsSegment(resolveHttpUrl(playlistUrl, uri), mapRange)
        }

        val segments = mutableListOf<HlsSegment>()
        var pendingRange: String? = null
        val lastEndByUri = mutableMapOf<String, Long>()
        for (line in lines) {
            when {
                line.startsWith("#EXT-X-BYTERANGE:", ignoreCase = true) -> {
                    pendingRange = line.substringAfter(':').trim()
                }
                line.startsWith("#") -> Unit
                else -> {
                    val segUrl = resolveHttpUrl(playlistUrl, line)
                    val range = pendingRange?.let { raw ->
                        val parsed = parseByteRange(raw, lastEndByUri[segUrl])
                        lastEndByUri[segUrl] = parsed.start + parsed.length
                        parsed
                    }
                    pendingRange = null
                    segments += HlsSegment(segUrl, range)
                }
            }
        }

        require(segments.isNotEmpty()) { "The stream playlist does not contain media segments." }
        require(segments.size <= MAX_SEGMENTS) { "The stream playlist has too many media segments." }

        return ParsedHlsPlaylist.Media(
            initSegment = initSegment,
            segments = segments,
            outputExtension = outputExtension(initSegment?.url, segments.first().url),
        )
    }

    private fun parseByteRange(spec: String, previousEnd: Long?): HlsByteRange {
        val clean = spec.trim().removeSurrounding("\"")
        val parts = clean.split('@')
        val length = parts[0].toLongOrNull()
            ?: error("Invalid HLS byte-range length.")
        require(length > 0L) { "HLS byte-range length must be positive." }
        val start = if (parts.size >= 2) {
            parts[1].toLongOrNull() ?: error("Invalid HLS byte-range offset.")
        } else {
            previousEnd ?: error("HLS byte-range offset is missing.")
        }
        require(start >= 0L) { "HLS byte-range offset must be non-negative." }
        return HlsByteRange(start = start, length = length)
    }

    private data class AudioRendition(
        val groupId: String,
        val uri: String,
        val isDefault: Boolean,
        val isAutoSelect: Boolean,
    )

    private fun parseMasterPlaylist(playlistUrl: String, lines: List<String>): ParsedHlsPlaylist.Master {
        val audioRenditions = mutableListOf<AudioRendition>()
        for (line in lines) {
            if (!line.startsWith("#EXT-X-MEDIA:", ignoreCase = true)) continue
            val attrs = line.substringAfter(':')
            if (!attributeValue(attrs, "TYPE").equals("AUDIO", ignoreCase = true)) continue
            val groupId = attributeValue(attrs, "GROUP-ID") ?: continue
            val rawUri = attributeValue(attrs, "URI") ?: continue
            audioRenditions += AudioRendition(
                groupId = groupId,
                uri = resolveHttpUrl(playlistUrl, rawUri),
                isDefault = attributeValue(attrs, "DEFAULT").equals("YES", ignoreCase = true),
                isAutoSelect = attributeValue(attrs, "AUTOSELECT").equals("YES", ignoreCase = true),
            )
        }

        val variants = mutableListOf<HlsVariant>()
        lines.forEachIndexed { index, line ->
            if (!line.startsWith("#EXT-X-STREAM-INF:", ignoreCase = true)) return@forEachIndexed
            val attributes = line.substringAfter(':')
            val bandwidth = attributeValue(attributes, "BANDWIDTH")?.toLongOrNull() ?: 0L
            val resolution = attributeValue(attributes, "RESOLUTION")
            val audioGroup = attributeValue(attributes, "AUDIO")
            val audioUrl = audioGroup?.let { group ->
                val matches = audioRenditions.filter { it.groupId == group }
                val chosen = matches.firstOrNull { it.isDefault }
                    ?: matches.firstOrNull { it.isAutoSelect }
                    ?: matches.firstOrNull()
                chosen?.uri
            }
            val variantPath = lines.drop(index + 1).firstOrNull { !it.startsWith("#") }
                ?: error("The stream variant playlist URL is missing.")
            variants += HlsVariant(
                url = resolveHttpUrl(playlistUrl, variantPath),
                bandwidth = bandwidth,
                resolution = resolution,
                audioPlaylistUrl = audioUrl,
            )
        }

        val sorted = variants.sortedByDescending { it.bandwidth }
        val selected = sorted.firstOrNull()
            ?: error("The stream playlist does not contain a supported variant.")
        return ParsedHlsPlaylist.Master(
            selectedVariantUrl = selected.url,
            variants = sorted,
            selectedAudioPlaylistUrl = selected.audioPlaylistUrl,
        )
    }

    private fun resolveHttpUrl(baseUrl: String, reference: String): String {
        val resolved = URI(baseUrl).resolve(reference.trim())
        val scheme = resolved.scheme?.lowercase()
        require((scheme == "http" || scheme == "https") && !resolved.host.isNullOrBlank()) {
            "Stream media segments must use HTTP or HTTPS URLs."
        }
        require(resolved.userInfo == null) { "Credentials in stream media URLs are not supported." }
        return resolved.toASCIIString()
    }

    private fun attributeValue(attributes: String, name: String): String? {
        val match = Regex("""(?:^|,)\s*$name=("([^"]*)"|[^,]*)""", RegexOption.IGNORE_CASE)
            .find(attributes)
            ?: return null
        return match.groupValues[1].removeSurrounding("\"").trim().ifEmpty { null }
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
