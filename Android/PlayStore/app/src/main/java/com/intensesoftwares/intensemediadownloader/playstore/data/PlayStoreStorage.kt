package com.intensesoftwares.intensemediadownloader.playstore.data

import android.app.DownloadManager
import android.content.ClipData
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.media.MediaScannerConnection
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.StatFs
import android.provider.DocumentsContract
import android.provider.MediaStore
import android.webkit.MimeTypeMap
import androidx.core.content.FileProvider
import com.intensesoftwares.intensemediadownloader.playstore.model.RouteKind
import com.intensesoftwares.intensemediadownloader.playstore.model.SaveLocationMode
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.InputStream
import java.util.Locale

data class PublishedMedia(
    val contentUri: Uri,
    val displayName: String,
    val relativePath: String,
    val mimeType: String,
    val displayLocation: String,
    val sizeBytes: Long,
)

/**
 * Zero-permission storage helper for the Play Store edition:
 * - Public Downloads (`Download/IntenseMediaDownloader/<Subfolder>/`) via `MediaStore.Downloads` on API 29+.
 * - App-specific storage (`Download/IntenseLinkDownloader/` for legacy compatibility on API 26–28 or user choice).
 * Never requests `READ_EXTERNAL_STORAGE`, `WRITE_EXTERNAL_STORAGE`, `READ_MEDIA_*`, or `MANAGE_EXTERNAL_STORAGE`.
 */
object PlayStoreStorage {
    const val PUBLIC_ROOT_FOLDER = "IntenseMediaDownloader"
    const val LEGACY_APP_FOLDER = "IntenseLinkDownloader"
    private const val MIN_FREE_MARGIN_BYTES = 16L * 1024L * 1024L

    fun categoryFolder(route: RouteKind): String = when (route) {
        RouteKind.YOUTUBE -> "YouTube"
        RouteKind.YOUTUBE_MUSIC -> "YouTube Music"
        RouteKind.SPOTIFY -> "Spotify"
        RouteKind.INSTAGRAM -> "Instagram"
        RouteKind.THREADS -> "Threads"
        RouteKind.FACEBOOK -> "Facebook"
        RouteKind.M3U8 -> "M3U8"
        RouteKind.DIRECT -> "Universal"
        RouteKind.UNSUPPORTED -> "Universal"
    }

    fun tempRoot(context: Context): File =
        File(context.cacheDir, "imd_ps_work").apply { mkdirs() }

    fun tempWorkDir(context: Context, key: String): File {
        val safeKey = key.replace(Regex("""[^a-zA-Z0-9_-]"""), "_").take(48).ifBlank { "job" }
        return File(tempRoot(context), safeKey).apply { mkdirs() }
    }

    fun cleanupStaleTempDirs(
        context: Context,
        protectedPartPaths: Set<String>,
        maxAgeMs: Long = 24L * 60L * 60L * 1000L,
    ) {
        val root = File(context.cacheDir, "imd_ps_work")
        if (!root.exists()) return
        val cutoff = System.currentTimeMillis() - maxAgeMs
        val protectedDirs = protectedPartPaths.mapNotNull { runCatching { File(it).parentFile?.canonicalPath }.getOrNull() }.toSet()
        root.listFiles()?.forEach { f ->
            val path = runCatching { f.canonicalPath }.getOrNull() ?: return@forEach
            if (path in protectedDirs) return@forEach
            if (f.lastModified() < cutoff) {
                runCatching { f.deleteRecursively() }
            }
        }
    }

    fun hasSufficientSpace(context: Context, requiredBytes: Long): Boolean {
        if (requiredBytes <= 0L) return true
        return runCatching {
            val target = context.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS) ?: context.filesDir
            val stat = StatFs(target.absolutePath)
            stat.availableBytes >= requiredBytes + MIN_FREE_MARGIN_BYTES
        }.getOrDefault(true)
    }

    fun availableBytes(context: Context): Long = runCatching {
        val target = context.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS) ?: context.filesDir
        StatFs(target.absolutePath).availableBytes
    }.getOrDefault(-1L)

    fun sanitizeFileName(raw: String, fallbackExt: String? = null): String {
        val baseOnly = raw.substringAfterLast('/').substringAfterLast('\\')
        val cleaned = baseOnly
            .filter { !it.isISOControl() }
            .replace(Regex("""[\\/:*?"<>|]"""), "_")
            .trim()
            .trim('.')
            .take(120)
        val base = if (cleaned.isBlank() || cleaned == "." || cleaned == "..") {
            "download_${System.currentTimeMillis()}"
        } else {
            cleaned
        }
        val cleanExt = fallbackExt?.trim()?.trimStart('.')?.lowercase(Locale.US)
            ?.takeIf { it.matches(Regex("""^[a-z0-9]{1,10}$""")) }
        return if (cleanExt != null && !base.substringAfterLast('.', "").matches(Regex("""^[a-zA-Z0-9]{1,10}$"""))) {
            "$base.$cleanExt"
        } else if (cleanExt != null && !base.contains('.')) {
            "$base.$cleanExt"
        } else {
            base
        }
    }

    fun extensionFromMime(mimeType: String?): String? {
        val clean = mimeType?.substringBefore(';')?.trim()?.lowercase(Locale.US).orEmpty()
        if (clean.isBlank() || clean == "application/octet-stream") return null
        return when (clean) {
            "audio/mpeg" -> "mp3"
            "audio/mp4", "audio/x-m4a" -> "m4a"
            "audio/aac" -> "aac"
            "audio/ogg" -> "ogg"
            "audio/opus" -> "opus"
            "audio/flac" -> "flac"
            "audio/wav", "audio/x-wav" -> "wav"
            "video/mp4" -> "mp4"
            "video/webm" -> "webm"
            "video/x-matroska" -> "mkv"
            "video/mp2t" -> "ts"
            "video/quicktime" -> "mov"
            "image/jpeg" -> "jpg"
            "image/png" -> "png"
            "image/webp" -> "webp"
            "image/gif" -> "gif"
            "application/pdf" -> "pdf"
            "application/zip" -> "zip"
            "application/gzip", "application/x-gzip" -> "gz"
            "text/plain" -> "txt"
            "text/csv" -> "csv"
            "application/json" -> "json"
            else -> MimeTypeMap.getSingleton().getExtensionFromMimeType(clean)
        }
    }

    fun inferMimeType(fileName: String, hint: String? = null): String {
        val cleanHint = hint?.substringBefore(';')?.trim()?.lowercase(Locale.US)
        if (!cleanHint.isNullOrBlank() && cleanHint != "application/octet-stream" && cleanHint.contains('/')) {
            return cleanHint
        }
        val ext = fileName.substringAfterLast('.', "").lowercase(Locale.US)
        if (ext.isNotEmpty()) {
            MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext)?.let { return it }
            return when (ext) {
                "mp3" -> "audio/mpeg"
                "m4a" -> "audio/mp4"
                "aac" -> "audio/aac"
                "opus" -> "audio/opus"
                "flac" -> "audio/flac"
                "wav" -> "audio/wav"
                "mp4" -> "video/mp4"
                "mkv" -> "video/x-matroska"
                "webm" -> "video/webm"
                "ts" -> "video/mp2t"
                "mov" -> "video/quicktime"
                "m3u8" -> "application/vnd.apple.mpegurl"
                "jpg", "jpeg" -> "image/jpeg"
                "png" -> "image/png"
                "webp" -> "image/webp"
                "zip" -> "application/zip"
                "gz", "tgz" -> "application/gzip"
                "pdf" -> "application/pdf"
                else -> "application/octet-stream"
            }
        }
        return "application/octet-stream"
    }

    fun publishFile(
        context: Context,
        sourceFile: File,
        mode: SaveLocationMode,
        subfolder: String?,
        preferredName: String = sourceFile.name,
        mimeHint: String? = null,
    ): PublishedMedia {
        require(sourceFile.exists() && sourceFile.isFile) { "Downloaded file is missing." }
        return FileInputStream(sourceFile).use { ins ->
            publishStream(context, ins, mode, subfolder, preferredName, mimeHint, sourceFile.length())
        }
    }

    fun publishStream(
        context: Context,
        inputStream: InputStream,
        mode: SaveLocationMode,
        subfolder: String?,
        preferredName: String,
        mimeHint: String? = null,
        knownSizeBytes: Long = -1L,
    ): PublishedMedia {
        val extFromMime = extensionFromMime(mimeHint)
        val safeName = sanitizeFileName(preferredName, extFromMime)
        val mime = inferMimeType(safeName, mimeHint)
        val cleanSub = subfolder?.trim()?.trim('/')?.takeIf { it.isNotEmpty() }

        if (mode == SaveLocationMode.PUBLIC_DOWNLOADS && Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            val relPath = buildString {
                append(Environment.DIRECTORY_DOWNLOADS)
                append('/')
                append(PUBLIC_ROOT_FOLDER)
                if (cleanSub != null) {
                    append('/')
                    append(cleanSub)
                }
            }
            val resolver = context.contentResolver
            val values = ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, safeName)
                put(MediaStore.MediaColumns.MIME_TYPE, mime)
                put(MediaStore.MediaColumns.RELATIVE_PATH, relPath)
                put(MediaStore.MediaColumns.IS_PENDING, 1)
            }
            val uri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
                ?: error("Could not save to Downloads ($relPath).")
            var written = 0L
            try {
                val out = resolver.openOutputStream(uri)
                    ?: error("Could not open output stream for $safeName.")
                out.use { output ->
                    val buf = ByteArray(32 * 1024)
                    while (true) {
                        val n = inputStream.read(buf)
                        if (n < 0) break
                        output.write(buf, 0, n)
                        written += n
                    }
                }
                val doneValues = ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }
                resolver.update(uri, doneValues, null, null)

                val meta = resolver.query(
                    uri,
                    arrayOf(
                        MediaStore.MediaColumns.DISPLAY_NAME,
                        MediaStore.MediaColumns.RELATIVE_PATH,
                        MediaStore.MediaColumns.SIZE,
                    ),
                    null,
                    null,
                    null,
                )?.use { c ->
                    if (c.moveToFirst()) {
                        Triple(
                            c.getString(0) ?: safeName,
                            (c.getString(1) ?: relPath).trimEnd('/'),
                            c.getLong(2).takeIf { it > 0L } ?: written,
                        )
                    } else null
                } ?: Triple(safeName, relPath, if (knownSizeBytes > 0L) knownSizeBytes else written)

                return PublishedMedia(
                    contentUri = uri,
                    displayName = meta.first,
                    relativePath = meta.second,
                    mimeType = mime,
                    displayLocation = "${meta.second}/${meta.first}",
                    sizeBytes = meta.third,
                )
            } catch (e: Exception) {
                runCatching { resolver.delete(uri, null, null) }
                throw e
            }
        }

        // Android 8–9 (API 26–28) public Downloads support when writable, otherwise app storage fallback.
        val isPublicLegacy = mode == SaveLocationMode.PUBLIC_DOWNLOADS
        @Suppress("DEPRECATION")
        val publicRoot = if (isPublicLegacy) {
            Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS)
        } else null
        val publicTargetDir = publicRoot?.let {
            if (cleanSub != null) File(it, "$PUBLIC_ROOT_FOLDER/$cleanSub") else File(it, PUBLIC_ROOT_FOLDER)
        }
        val usePublicLegacy = publicTargetDir != null &&
            runCatching { publicTargetDir.mkdirs() || publicTargetDir.isDirectory }.getOrDefault(false) &&
            publicTargetDir.canWrite()

        val rootName = if (mode == SaveLocationMode.APP_STORAGE) LEGACY_APP_FOLDER else PUBLIC_ROOT_FOLDER
        val targetDir = if (usePublicLegacy) {
            publicTargetDir
        } else {
            val baseDir = context.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS) ?: context.filesDir
            (if (cleanSub != null) File(baseDir, "$rootName/$cleanSub") else File(baseDir, rootName)).apply { mkdirs() }
        }
        val destFile = uniqueFile(File(targetDir, safeName))
        val partFile = File(targetDir, "${destFile.name}.part")
        var written = 0L
        try {
            FileOutputStream(partFile).use { output ->
                val buf = ByteArray(32 * 1024)
                while (true) {
                    val n = inputStream.read(buf)
                    if (n < 0) break
                    output.write(buf, 0, n)
                    written += n
                }
            }
            if (!partFile.renameTo(destFile)) {
                partFile.copyTo(destFile, overwrite = true)
                partFile.delete()
            }
        } catch (e: Exception) {
            runCatching { partFile.delete() }
            throw e
        }
        if (usePublicLegacy) {
            runCatching {
                MediaScannerConnection.scanFile(context, arrayOf(destFile.absolutePath), arrayOf(mime), null)
            }
        }
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", destFile)
        val relLabel = buildString {
            if (usePublicLegacy) {
                append(Environment.DIRECTORY_DOWNLOADS)
                append('/')
                append(PUBLIC_ROOT_FOLDER)
            } else {
                append("App Downloads/")
                append(rootName)
            }
            if (cleanSub != null) {
                append('/')
                append(cleanSub)
            }
        }
        return PublishedMedia(
            contentUri = uri,
            displayName = destFile.name,
            relativePath = relLabel,
            mimeType = mime,
            displayLocation = "$relLabel/${destFile.name}",
            sizeBytes = destFile.length().takeIf { it > 0L } ?: written,
        )
    }

    fun buildOpenFileIntent(uri: Uri, mimeType: String?): Intent {
        val safeMime = mimeType?.takeIf { it.isNotBlank() && it != "*/*" } ?: "application/octet-stream"
        return Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(uri, safeMime)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
    }

    fun openFile(context: Context, uriString: String?, mimeType: String?): Result<Unit> = runCatching {
        val uri = uriString?.takeIf { it.isNotBlank() }?.let(Uri::parse)
            ?: error("File is no longer available.")
        val intent = buildOpenFileIntent(uri, mimeType)
        if (intent.resolveActivity(context.packageManager) != null) {
            context.startActivity(Intent.createChooser(intent, "Open file").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            return@runCatching
        }
        val fallback = Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(uri, "*/*")
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        if (fallback.resolveActivity(context.packageManager) != null) {
            context.startActivity(Intent.createChooser(fallback, "Open file").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            return@runCatching
        }
        error("No app is installed to open this file type.")
    }

    fun openLocation(context: Context, relativePath: String?): Result<Unit> = runCatching {
        val cleanRel = relativePath?.trim()?.trim('/')?.takeIf { it.isNotEmpty() }
            ?: "${Environment.DIRECTORY_DOWNLOADS}/$PUBLIC_ROOT_FOLDER"
        if (cleanRel.startsWith("App Downloads/")) {
            error("Saved inside app-private storage.")
        }
        val docUri = DocumentsContract.buildDocumentUri(
            "com.android.externalstorage.documents",
            "primary:$cleanRel",
        )
        val dirIntent = Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(docUri, DocumentsContract.Document.MIME_TYPE_DIR)
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        if (dirIntent.resolveActivity(context.packageManager) != null) {
            runCatching {
                context.startActivity(dirIntent)
                return@runCatching
            }
        }
        val downloadsIntent = Intent(DownloadManager.ACTION_VIEW_DOWNLOADS).apply {
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        if (downloadsIntent.resolveActivity(context.packageManager) != null) {
            context.startActivity(downloadsIntent)
            return@runCatching
        }
        error("No file manager available to open folders directly.")
    }

    fun shareFile(context: Context, uriString: String?, mimeType: String?, title: String): Result<Unit> = runCatching {
        val uri = uriString?.takeIf { it.isNotBlank() }?.let(Uri::parse)
            ?: error("File is no longer available.")
        val safeMime = mimeType?.takeIf { it.isNotBlank() } ?: "application/octet-stream"
        val shareIntent = Intent(Intent.ACTION_SEND).apply {
            type = safeMime
            putExtra(Intent.EXTRA_STREAM, uri)
            putExtra(Intent.EXTRA_SUBJECT, title)
            clipData = ClipData.newRawUri(title, uri)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        context.startActivity(
            Intent.createChooser(shareIntent, "Share $title")
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_GRANT_READ_URI_PERMISSION),
        )
    }

    fun deleteMedia(context: Context, uriString: String?): Boolean {
        val uri = uriString?.takeIf { it.isNotBlank() }?.let { runCatching { Uri.parse(it) }.getOrNull() } ?: return false
        return runCatching {
            if (uri.scheme == "content") {
                context.contentResolver.delete(uri, null, null) > 0
            } else {
                File(uri.path.orEmpty()).delete()
            }
        }.getOrDefault(false)
    }

    private fun uniqueFile(file: File): File {
        if (!file.exists()) return file
        val stem = file.nameWithoutExtension
        val ext = file.extension
        for (i in 2..999) {
            val name = if (ext.isNotEmpty()) "$stem ($i).$ext" else "$stem ($i)"
            val candidate = File(file.parentFile, name)
            if (!candidate.exists()) return candidate
        }
        return File(file.parentFile, "${stem}_${System.currentTimeMillis()}.$ext")
    }
}
