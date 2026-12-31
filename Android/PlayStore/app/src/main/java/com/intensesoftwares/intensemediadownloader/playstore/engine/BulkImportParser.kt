package com.intensesoftwares.intensemediadownloader.playstore.engine

import android.content.Context
import android.net.Uri
import java.io.BufferedInputStream
import java.io.ByteArrayOutputStream
import java.io.InputStream
import java.nio.charset.StandardCharsets
import java.util.zip.ZipInputStream

/**
 * Local in-memory link extractor for TXT, CSV, Markdown, HTML, JSON, and ZIP files.
 * Never extracts files or scripts to disk and enforces strict size/entry limits.
 */
object BulkImportParser {
    private const val MAX_ENTRY_BYTES = 16 * 1024 * 1024
    private const val MAX_TOTAL_BYTES = 64 * 1024 * 1024
    private const val MAX_ENTRIES = 500
    private const val MAX_LINKS = 2000

    fun extractFromText(text: String): List<String> =
        LinkClassifier.extractUrls(text).take(MAX_LINKS)

    fun extractFromUri(context: Context, uri: Uri, displayName: String): Result<List<String>> = runCatching {
        val lower = displayName.lowercase()
        val found = linkedSetOf<String>()
        val ins = context.contentResolver.openInputStream(uri) ?: error("Could not read selected file.")
        ins.use { raw ->
            if (lower.endsWith(".zip")) {
                var totalBytes = 0L
                var entriesRead = 0
                ZipInputStream(BufferedInputStream(raw)).use { zis ->
                    var entry = zis.nextEntry
                    while (entry != null && found.size < MAX_LINKS && entriesRead < MAX_ENTRIES && totalBytes < MAX_TOTAL_BYTES) {
                        val name = entry.name.lowercase()
                        if (!entry.isDirectory &&
                            (name.endsWith(".html") || name.endsWith(".htm") || name.endsWith(".json") ||
                                name.endsWith(".txt") || name.endsWith(".csv") || name.endsWith(".md"))
                        ) {
                            val budget = minOf(MAX_ENTRY_BYTES.toLong(), MAX_TOTAL_BYTES - totalBytes).toInt()
                            val bytes = readBounded(zis, budget)
                            totalBytes += bytes.size
                            found.addAll(LinkClassifier.extractUrls(String(bytes, StandardCharsets.UTF_8)))
                            entriesRead++
                        }
                        zis.closeEntry()
                        entry = zis.nextEntry
                    }
                }
            } else {
                val bytes = readBounded(raw, MAX_ENTRY_BYTES)
                found.addAll(LinkClassifier.extractUrls(String(bytes, StandardCharsets.UTF_8)))
            }
        }
        found.take(MAX_LINKS)
    }

    private fun readBounded(stream: InputStream, limit: Int): ByteArray {
        val buf = ByteArray(8192)
        val out = ByteArrayOutputStream()
        var total = 0
        while (total < limit) {
            val n = stream.read(buf, 0, minOf(buf.size, limit - total))
            if (n <= 0) break
            out.write(buf, 0, n)
            total += n
        }
        return out.toByteArray()
    }
}
