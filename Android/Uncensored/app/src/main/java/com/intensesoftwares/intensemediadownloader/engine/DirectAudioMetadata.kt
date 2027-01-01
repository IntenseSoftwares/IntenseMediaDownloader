package com.intensesoftwares.intensemediadownloader.engine

import java.net.Inet4Address
import java.net.Inet6Address
import java.net.InetAddress
import java.net.URI
import kotlin.math.abs

data class DirectSourceMetadata(
    val title: String? = null,
    val thumbnailUrl: String? = null,
    val durationSeconds: Double? = null,
    val uploader: String? = null,
    val artist: String? = null,
)

/**
 * Pure-Kotlin helper for Direct Download title-only filename sanitization,
 * metadata-only JSON parsing, thumbnail URL safety checks, and duration verification.
 * Runs identically in Android runtime and plain JVM JUnit tests.
 */
object DirectAudioMetadata {
    private val INVALID_FS_CHARS = Regex("""[<>:"/\\|?*\u0000-\u001F]""")
    private val MULTI_SPACE = Regex("""\s+""")
    private val RESERVED_NAMES = setOf(
        "CON", "PRN", "AUX", "NUL",
        "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
        "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    )

    fun sanitizeTitleOnlyStem(rawTitle: String, fallback: String, maxLen: Int = 120): String {
        val cleaned = rawTitle
            .replace(INVALID_FS_CHARS, " ")
            .replace(MULTI_SPACE, " ")
            .trim()
            .trimEnd('.', ' ')
        var stem = if (cleaned.isEmpty() || cleaned == "." || cleaned == "..") {
            fallback.replace(INVALID_FS_CHARS, " ").replace(MULTI_SPACE, " ").trim().trimEnd('.', ' ').ifEmpty { "Direct Audio" }
        } else {
            cleaned
        }
        val baseCheck = stem.substringBefore('.').uppercase()
        if (baseCheck in RESERVED_NAMES) {
            stem = "_$stem"
        }
        if (stem.length > maxLen) {
            stem = stem.take(maxLen).trimEnd('.', ' ')
        }
        return stem.ifEmpty { "Direct Audio" }
    }

    /** Escape literal `%` so yt-dlp `-o` does not interpret title text as a format template. */
    fun escapeYtDlpTemplate(stem: String): String = stem.replace("%", "%%")

    fun redactUrlForLog(raw: String): String {
        val trimmed = raw.trim()
        val uri = runCatching { URI(trimmed) }.getOrNull() ?: return trimmed.take(120)
        val scheme = uri.scheme ?: return trimmed.take(120)
        val host = uri.host ?: return trimmed.take(120)
        val port = if (uri.port > 0) ":${uri.port}" else ""
        val path = uri.rawPath.orEmpty()
        val query = uri.rawQuery
        if (query.isNullOrEmpty()) return "$scheme://$host$port$path"
        val redacted = query.split('&').joinToString("&") { pair ->
            val key = pair.substringBefore('=')
            val kl = key.lowercase()
            if (kl in setOf("token", "access_token", "auth", "key", "apikey", "api_key", "sig", "signature", "expires", "expire", "se", "sp", "sv", "cookie", "password", "secret", "policy") ||
                kl.contains("token") || kl.contains("sig") || kl.contains("secret") || kl.contains("auth")
            ) {
                "$key=[redacted]"
            } else {
                pair
            }
        }
        return "$scheme://$host$port$path?$redacted"
    }

    fun isValidThumbnailHttpUrl(raw: String): Boolean {
        val trimmed = raw.trim()
        if (trimmed.isEmpty() || trimmed.length > 2048) return false
        val uri = runCatching { URI(trimmed) }.getOrNull() ?: return false
        val scheme = uri.scheme?.lowercase() ?: return false
        if (scheme != "http" && scheme != "https") return false
        if (!uri.userInfo.isNullOrEmpty()) return false
        val host = uri.host?.lowercase()?.takeIf { it.isNotBlank() } ?: return false
        if (host == "localhost" || host.endsWith(".localhost") || host.endsWith(".local") || host.endsWith(".internal")) {
            return false
        }
        val lowPath = uri.path.orEmpty().lowercase()
        if (lowPath.endsWith(".mhtml") || lowPath.endsWith(".html") || lowPath.endsWith(".htm")) {
            return false
        }
        return true
    }

    fun isPublicAddress(host: String): Boolean {
        val h = host.trim('[', ']').lowercase()
        if (h == "localhost" || h.endsWith(".localhost") || h.endsWith(".local") || h.endsWith(".internal") || h == "metadata.google.internal") {
            return false
        }
        // Only check literal IPs here to avoid extra DNS latency; OkHttp connects cleanly.
        val isIpLiteral = h.matches(Regex("""^\d{1,3}(\.\d{1,3}){3}$""")) || h.contains(':')
        if (!isIpLiteral) return true
        val addr = runCatching { InetAddress.getByName(h) }.getOrNull() ?: return false
        if (addr.isAnyLocalAddress || addr.isLoopbackAddress || addr.isLinkLocalAddress || addr.isSiteLocalAddress || addr.isMulticastAddress) {
            return false
        }
        if (addr is Inet4Address) {
            val b = addr.address
            val o0 = b[0].toInt() and 0xFF
            val o1 = b[1].toInt() and 0xFF
            if (o0 == 100 && o1 in 64..127) return false // CGNAT
        } else if (addr is Inet6Address) {
            val first = addr.address[0].toInt() and 0xFF
            if ((first and 0xFE) == 0xFC) return false // fc00::/7
        }
        return true
    }

    /**
     * Reject materially truncated converted audio outputs (`2%` tolerance clamped to `2s..10s`).
     */
    fun verifyDurationPreserved(
        sourceDurationSeconds: Double?,
        outputDurationSeconds: Double?,
        targetFormat: String,
    ): Result<Unit> {
        val src = sourceDurationSeconds ?: return Result.success(Unit)
        val out = outputDurationSeconds ?: return Result.success(Unit)
        if (!src.isFinite() || !out.isFinite() || src <= 1.0) return Result.success(Unit)
        val allowedDrop = (src * 0.02).coerceIn(2.0, 10.0)
        return if (out + allowedDrop < src) {
            Result.failure(
                IllegalStateException(
                    "Converted $targetFormat audio is unexpectedly shorter than the source (source: ${"%.1f".format(src)}s, output: ${"%.1f".format(out)}s).",
                ),
            )
        } else {
            Result.success(Unit)
        }
    }

    /**
     * Parse descriptive metadata (`title`, best `thumbnail`, `duration`, optional `uploader`/`artist`)
     * from yt-dlp `--dump-single-json` output. Intentionally ignores `webpage_url`, `original_url`,
     * and `canonical_url` so the submitted source URL can never be overwritten.
     */
    fun parseYtDlpMetadataJson(stdout: String): DirectSourceMetadata? {
        val jsonLine = stdout.lines().asReversed().firstOrNull { it.trimStart().startsWith("{") }
            ?: return null
        val root = SimpleJsonParser(jsonLine).parse() as? Map<*, *> ?: return null
        val title = (root["title"] as? String)?.trim()?.takeIf { it.isNotEmpty() }
        val duration = (root["duration"] as? Number)?.toDouble()?.takeIf { it.isFinite() && it > 0.0 }
        val uploader = ((root["uploader"] as? String) ?: (root["channel"] as? String))
            ?.trim()?.takeIf { it.isNotEmpty() }
        val artist = (root["artist"] as? String)?.trim()?.takeIf { it.isNotEmpty() }
        val thumbnailUrl = selectBestThumbnail(root)
        return DirectSourceMetadata(
            title = title,
            thumbnailUrl = thumbnailUrl,
            durationSeconds = duration,
            uploader = uploader,
            artist = artist,
        )
    }

    private fun selectBestThumbnail(root: Map<*, *>): String? {
        var bestScore: List<Long>? = null
        var bestUrl: String? = null
        var firstUnsized: String? = null

        val arr = root["thumbnails"] as? List<*>
        if (arr != null) {
            arr.forEachIndexed { idx, elem ->
                val obj = elem as? Map<*, *> ?: return@forEachIndexed
                val url = (obj["url"] as? String)?.trim() ?: return@forEachIndexed
                if (!isValidThumbnailHttpUrl(url)) return@forEachIndexed
                val w = (obj["width"] as? Number)?.toLong() ?: 0L
                val h = (obj["height"] as? Number)?.toLong() ?: 0L
                if (w > 0L && h > 0L) {
                    val meetsMin = if (w >= 64L && h >= 64L) 1L else 0L
                    val area = w * h
                    val low = url.lowercase()
                    val preferFmt = if (low.contains(".jpg") || low.contains(".jpeg") || low.contains(".png")) 1L else 0L
                    val pref = (obj["preference"] as? Number)?.toLong() ?: 0L
                    val score = listOf(meetsMin, area, preferFmt, pref, idx.toLong())
                    val currentBest = bestScore
                    if (currentBest == null || compareScores(score, currentBest) > 0) {
                        bestScore = score
                        bestUrl = url
                    }
                } else if (firstUnsized == null) {
                    firstUnsized = url
                }
            }
        }
        if (bestUrl != null) return bestUrl
        val top = (root["thumbnail"] as? String)?.trim()
        if (!top.isNullOrEmpty() && isValidThumbnailHttpUrl(top)) return top
        return firstUnsized
    }

    private fun compareScores(a: List<Long>, b: List<Long>): Int {
        for (i in a.indices) {
            val cmp = a[i].compareTo(b[i])
            if (cmp != 0) return cmp
        }
        return 0
    }

    /** Check magic header bytes so HTML error pages are never mistaken for images. */
    fun looksLikeRasterImage(bytes: ByteArray, contentType: String? = null): Boolean {
        if (bytes.size < 128) return false
        val ct = contentType?.substringBefore(';')?.trim()?.lowercase()
        if (ct != null && (ct.startsWith("text/") || ct.contains("html") || ct.contains("json") || ct.contains("xml"))) {
            return false
        }
        val head = String(bytes, 0, minOf(64, bytes.size), Charsets.UTF_8).trimStart().lowercase()
        if (head.startsWith("<!doctype") || head.startsWith("<html") || head.startsWith("<?xml") || head.startsWith("<svg")) {
            return false
        }
        val isJpeg = bytes[0] == 0xFF.toByte() && bytes[1] == 0xD8.toByte() && bytes[2] == 0xFF.toByte()
        val isPng = bytes[0] == 0x89.toByte() && bytes[1] == 0x50.toByte() && bytes[2] == 0x4E.toByte() && bytes[3] == 0x47.toByte()
        val isGif = bytes[0] == 'G'.code.toByte() && bytes[1] == 'I'.code.toByte() && bytes[2] == 'F'.code.toByte()
        val isWebp = bytes.size >= 12 &&
            bytes[0] == 'R'.code.toByte() && bytes[1] == 'I'.code.toByte() && bytes[2] == 'F'.code.toByte() && bytes[3] == 'F'.code.toByte() &&
            bytes[8] == 'W'.code.toByte() && bytes[9] == 'E'.code.toByte() && bytes[10] == 'B'.code.toByte() && bytes[11] == 'P'.code.toByte()
        val isBmp = bytes[0] == 'B'.code.toByte() && bytes[1] == 'M'.code.toByte()
        return isJpeg || isPng || isGif || isWebp || isBmp
    }
}

private class SimpleJsonParser(private val src: String) {
    private var pos = 0

    fun parse(): Any? {
        skipWs()
        val v = parseValue()
        return v
    }

    private fun skipWs() {
        while (pos < src.length && src[pos].isWhitespace()) pos++
    }

    private fun parseValue(): Any? {
        skipWs()
        if (pos >= src.length) return null
        return when (src[pos]) {
            '{' -> parseObject()
            '[' -> parseArray()
            '"' -> parseString()
            't' -> consume("true", true)
            'f' -> consume("false", false)
            'n' -> consume("null", null)
            else -> parseNumber()
        }
    }

    private fun consume(literal: String, value: Any?): Any? {
        return if (src.startsWith(literal, pos)) {
            pos += literal.length
            value
        } else null
    }

    private fun parseObject(): Map<String, Any?> {
        pos++ // '{'
        val map = LinkedHashMap<String, Any?>()
        skipWs()
        if (pos < src.length && src[pos] == '}') {
            pos++
            return map
        }
        while (pos < src.length) {
            skipWs()
            if (pos >= src.length || src[pos] != '"') break
            val key = parseString()
            skipWs()
            if (pos < src.length && src[pos] == ':') pos++
            val value = parseValue()
            map[key] = value
            skipWs()
            if (pos < src.length && src[pos] == ',') {
                pos++
            } else if (pos < src.length && src[pos] == '}') {
                pos++
                break
            } else break
        }
        return map
    }

    private fun parseArray(): List<Any?> {
        pos++ // '['
        val list = ArrayList<Any?>()
        skipWs()
        if (pos < src.length && src[pos] == ']') {
            pos++
            return list
        }
        while (pos < src.length) {
            list.add(parseValue())
            skipWs()
            if (pos < src.length && src[pos] == ',') {
                pos++
            } else if (pos < src.length && src[pos] == ']') {
                pos++
                break
            } else break
        }
        return list
    }

    private fun parseString(): String {
        pos++ // '"'
        val sb = StringBuilder()
        while (pos < src.length) {
            val ch = src[pos++]
            if (ch == '"') break
            if (ch == '\\' && pos < src.length) {
                when (val esc = src[pos++]) {
                    '"', '\\', '/' -> sb.append(esc)
                    'b' -> sb.append('\b')
                    'f' -> sb.append('\u000C')
                    'n' -> sb.append('\n')
                    'r' -> sb.append('\r')
                    't' -> sb.append('\t')
                    'u' -> {
                        if (pos + 4 <= src.length) {
                            val hex = src.substring(pos, pos + 4)
                            hex.toIntOrNull(16)?.let { sb.append(it.toChar()) }
                            pos += 4
                        }
                    }
                    else -> sb.append(esc)
                }
            } else {
                sb.append(ch)
            }
        }
        return sb.toString()
    }

    private fun parseNumber(): Number? {
        val start = pos
        if (pos < src.length && src[pos] == '-') pos++
        while (pos < src.length && src[pos].isDigit()) pos++
        var isFloat = false
        if (pos < src.length && src[pos] == '.') {
            isFloat = true
            pos++
            while (pos < src.length && src[pos].isDigit()) pos++
        }
        if (pos < src.length && (src[pos] == 'e' || src[pos] == 'E')) {
            isFloat = true
            pos++
            if (pos < src.length && (src[pos] == '+' || src[pos] == '-')) pos++
            while (pos < src.length && src[pos].isDigit()) pos++
        }
        val numStr = src.substring(start, pos)
        if (numStr.isEmpty()) return null
        return if (isFloat) {
            numStr.toDoubleOrNull()?.also { if (abs(it).isInfinite()) return null }
        } else {
            numStr.toLongOrNull() ?: numStr.toDoubleOrNull()
        }
    }
}
