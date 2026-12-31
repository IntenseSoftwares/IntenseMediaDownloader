package com.intensesoftwares.intensemediadownloader.engine

import android.app.DownloadManager
import android.content.ClipData
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.media.MediaScannerConnection
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.DocumentsContract
import android.provider.MediaStore
import android.webkit.MimeTypeMap
import androidx.core.content.FileProvider
import com.intensesoftwares.intensemediadownloader.model.RouteKind
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.io.InputStream

data class PublishedMedia(
    val contentUri: Uri,
    val displayName: String,
    val relativePath: String,
    val mimeType: String,
    val displayLocation: String,
)

/**
 * Manages scoped-storage publication into the public Downloads collection:
 * `Internal Storage/Download/IMD/<Category>/`.
 *
 * Never uses `MANAGE_EXTERNAL_STORAGE` and never exposes unrestricted `file://` URIs.
 */
object MediaStorageHelper {
    const val ROOT_FOLDER = "IMD"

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

    fun relativeDirFor(subfolder: String): String =
        "${Environment.DIRECTORY_DOWNLOADS}/$ROOT_FOLDER/$subfolder"

    fun tempWorkDir(context: Context, key: String): File {
        val safeKey = key.replace(Regex("""[^a-zA-Z0-9_-]"""), "_").take(48).ifBlank { "job" }
        return File(File(context.cacheDir, "imd_work"), safeKey).apply { mkdirs() }
    }

    fun cleanupStaleTempDirs(context: Context, maxAgeMs: Long = 24L * 60L * 60L * 1000L) {
        val root = File(context.cacheDir, "imd_work")
        if (!root.exists()) return
        val cutoff = System.currentTimeMillis() - maxAgeMs
        root.listFiles()?.forEach { f ->
            if (f.lastModified() < cutoff) {
                runCatching { f.deleteRecursively() }
            }
        }
    }

    fun sanitizeFileName(raw: String, fallbackExt: String? = null): String {
        val cleaned = raw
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
        return if (!fallbackExt.isNullOrBlank() && !base.contains('.')) {
            "$base.${fallbackExt.trimStart('.').lowercase()}"
        } else {
            base
        }
    }

    fun inferMimeType(fileName: String, hint: String? = null): String {
        val cleanHint = hint?.substringBefore(';')?.trim()?.lowercase()
        if (!cleanHint.isNullOrBlank() && cleanHint != "application/octet-stream" && cleanHint.contains('/')) {
            return cleanHint
        }
        val ext = fileName.substringAfterLast('.', "").lowercase()
        if (ext.isNotEmpty()) {
            MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext)?.let { return it }
            when (ext) {
                "mp3" -> return "audio/mpeg"
                "m4a" -> return "audio/mp4"
                "aac" -> return "audio/aac"
                "opus" -> return "audio/opus"
                "flac" -> return "audio/flac"
                "wav" -> return "audio/wav"
                "mp4" -> return "video/mp4"
                "mkv" -> return "video/x-matroska"
                "webm" -> return "video/webm"
                "ts" -> return "video/mp2t"
                "jpg", "jpeg" -> return "image/jpeg"
                "png" -> return "image/png"
                "webp" -> return "image/webp"
                "zip" -> return "application/zip"
                "gz", "tgz" -> return "application/gzip"
                "pdf" -> return "application/pdf"
            }
        }
        return "application/octet-stream"
    }

    fun publishFile(
        context: Context,
        sourceFile: File,
        subfolder: String,
        preferredName: String = sourceFile.name,
        mimeHint: String? = null,
    ): PublishedMedia {
        require(sourceFile.exists() && sourceFile.isFile) { "Downloaded file is missing." }
        return FileInputStream(sourceFile).use { ins ->
            publishStream(context, ins, subfolder, preferredName, mimeHint)
        }
    }

    fun publishStream(
        context: Context,
        inputStream: InputStream,
        subfolder: String,
        preferredName: String,
        mimeHint: String? = null,
    ): PublishedMedia {
        val safeName = sanitizeFileName(preferredName)
        val mime = inferMimeType(safeName, mimeHint)
        val relPath = relativeDirFor(subfolder)

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            val resolver = context.contentResolver
            val values = ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, safeName)
                put(MediaStore.MediaColumns.MIME_TYPE, mime)
                put(MediaStore.MediaColumns.RELATIVE_PATH, relPath)
                put(MediaStore.MediaColumns.IS_PENDING, 1)
            }
            val uri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
                ?: error("Could not create entry in public Downloads ($relPath).")
            try {
                val out = resolver.openOutputStream(uri)
                    ?: error("Could not open output stream for $safeName.")
                out.use { inputStream.copyTo(it, bufferSize = 32 * 1024) }

                val doneValues = ContentValues().apply {
                    put(MediaStore.MediaColumns.IS_PENDING, 0)
                }
                resolver.update(uri, doneValues, null, null)

                val actualName = resolver.query(
                    uri,
                    arrayOf(MediaStore.MediaColumns.DISPLAY_NAME, MediaStore.MediaColumns.RELATIVE_PATH),
                    null,
                    null,
                    null,
                )?.use { c ->
                    if (c.moveToFirst()) {
                        val n = c.getString(0) ?: safeName
                        val rp = (c.getString(1) ?: relPath).trimEnd('/')
                        n to rp
                    } else {
                        safeName to relPath
                    }
                } ?: (safeName to relPath)

                return PublishedMedia(
                    contentUri = uri,
                    displayName = actualName.first,
                    relativePath = actualName.second,
                    mimeType = mime,
                    displayLocation = "${actualName.second}/${actualName.first}",
                )
            } catch (e: Exception) {
                runCatching { resolver.delete(uri, null, null) }
                throw e
            }
        }

        // Android 8–9 (API 26–28) public Downloads fallback with FileProvider URI
        @Suppress("DEPRECATION")
        val publicRoot = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS)
        val targetDir = File(publicRoot, "$ROOT_FOLDER/$subfolder")
        val dirReady = runCatching { targetDir.mkdirs() || targetDir.isDirectory }.getOrDefault(false) &&
            targetDir.canWrite()
        val finalDir = if (dirReady) {
            targetDir
        } else {
            val fallbackBase = context.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS) ?: context.filesDir
            File(fallbackBase, "$ROOT_FOLDER/$subfolder").apply { mkdirs() }
        }
        val destFile = uniqueFile(File(finalDir, safeName))
        val partFile = File(finalDir, "${destFile.name}.part")
        try {
            FileOutputStream(partFile).use { inputStream.copyTo(it, bufferSize = 32 * 1024) }
            if (!partFile.renameTo(destFile)) {
                partFile.copyTo(destFile, overwrite = true)
                partFile.delete()
            }
        } catch (e: Exception) {
            runCatching { partFile.delete() }
            throw e
        }
        if (dirReady) {
            runCatching { MediaScannerConnection.scanFile(context, arrayOf(destFile.absolutePath), arrayOf(mime), null) }
        }
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", destFile)
        val shownLoc = if (dirReady) "$relPath/${destFile.name}" else destFile.absolutePath
        return PublishedMedia(
            contentUri = uri,
            displayName = destFile.name,
            relativePath = relPath,
            mimeType = mime,
            displayLocation = shownLoc,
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
            ?: error("File URI is unavailable.")
        val intent = buildOpenFileIntent(uri, mimeType)
        val resolved = intent.resolveActivity(context.packageManager)
            ?: run {
                // Retry with wildcard only when no specific viewer matches.
                val fallback = Intent(Intent.ACTION_VIEW).apply {
                    setDataAndType(uri, "*/*")
                    addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                }
                fallback.resolveActivity(context.packageManager)
                    ?: error("No app is installed to open this file type.")
                context.startActivity(fallback)
                return@runCatching
            }
        let {
            @Suppress("UNUSED_EXPRESSION")
            resolved
            context.startActivity(intent)
        }
    }

    /**
     * Attempts to open the exact containing `Download/IMD/...` folder in the system file manager.
     * Returns `Result.failure` when no compatible file manager activity exists so the UI can show
     * a helpful fallback dialog with the exact path and an Open File button.
     */
    fun openLocation(context: Context, relativePath: String?): Result<Unit> = runCatching {
        val cleanRel = relativePath?.trim()?.trim('/')?.takeIf { it.isNotEmpty() }
            ?: "${Environment.DIRECTORY_DOWNLOADS}/$ROOT_FOLDER"

        val docUri = DocumentsContract.buildDocumentUri(
            "com.android.externalstorage.documents",
            "primary:$cleanRel",
        )
        val dirIntent = Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(docUri, DocumentsContract.Document.MIME_TYPE_DIR)
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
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
            ?: error("File URI is unavailable.")
        val safeMime = mimeType?.takeIf { it.isNotBlank() } ?: "application/octet-stream"
        val shareIntent = Intent(Intent.ACTION_SEND).apply {
            type = safeMime
            putExtra(Intent.EXTRA_STREAM, uri)
            putExtra(Intent.EXTRA_SUBJECT, title)
            clipData = ClipData.newRawUri(title, uri)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        val chooser = Intent.createChooser(shareIntent, "Share $title").apply {
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        context.startActivity(chooser)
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
