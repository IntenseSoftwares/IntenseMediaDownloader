package com.intensesoftwares.intensemediadownloader.engine

import android.content.Context
import android.net.Uri
import java.io.BufferedInputStream
import java.nio.charset.StandardCharsets
import java.util.zip.ZipInputStream

/**
 * Local in-memory extractor for Telegram Desktop exports (.zip, .html, result.json),
 * CSV, TXT, Markdown, and pasted paragraphs. Never extracts files or scripts to disk.
 */
object BulkImportParser {
    private const val MAX_DOC_BYTES = 16 * 1024 * 1024
    private const val MAX_LINKS = 2000

    fun extractFromText(text: String): List<String> =
        UrlClassifier.extractUrls(text).take(MAX_LINKS)

    fun extractFromUri(context: Context, uri: Uri, displayName: String): Result<List<String>> = runCatching {
        val lower = displayName.lowercase()
        val found = linkedSetOf<String>()
        val ins = context.contentResolver.openInputStream(uri) ?: error("Could not read selected file.")
        ins.use { raw ->
            if (lower.endsWith(".zip")) {
                ZipInputStream(BufferedInputStream(raw)).use { zis ->
                    var entry = zis.nextEntry
                    while (entry != null && found.size < MAX_LINKS) {
                        val name = entry.name.lowercase()
                        if (!entry.isDirectory && (name.endsWith(".html") || name.endsWith(".htm") || name.endsWith(".json") || name.endsWith(".txt"))) {
                            val bytes = readBounded(zis, MAX_DOC_BYTES)
                            val content = String(bytes, StandardCharsets.UTF_8)
                            found.addAll(UrlClassifier.extractUrls(content))
                        }
                        zis.closeEntry()
                        entry = zis.nextEntry
                    }
                }
            } else {
                val bytes = readBounded(raw, MAX_DOC_BYTES)
                found.addAll(UrlClassifier.extractUrls(String(bytes, StandardCharsets.UTF_8)))
            }
        }
        found.take(MAX_LINKS)
    }

    private fun readBounded(stream: java.io.InputStream, limit: Int): ByteArray {
        val buf = ByteArray(8192)
        val out = java.io.ByteArrayOutputStream()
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
