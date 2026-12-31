package com.intensesoftwares.intensemediadownloader.playstore.data

import android.content.Context
import android.content.Intent
import android.os.Environment
import android.webkit.MimeTypeMap
import androidx.core.content.FileProvider
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

data class SavedDownloadFile(
    val file: File,
    val name: String,
    val sizeBytes: Long,
    val lastModifiedMs: Long,
    val mimeType: String,
)

object DownloadHistory {
    fun downloadsDir(context: Context): File = File(
        context.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS) ?: context.filesDir,
        "IntenseLinkDownloader",
    ).apply { mkdirs() }

    fun listSavedFiles(context: Context): List<SavedDownloadFile> {
        val dir = downloadsDir(context)
        val files = dir.listFiles()?.filter { it.isFile && !it.name.endsWith(".part") }.orEmpty()
        return files
            .sortedByDescending { it.lastModified() }
            .map { file ->
                SavedDownloadFile(
                    file = file,
                    name = file.name,
                    sizeBytes = file.length(),
                    lastModifiedMs = file.lastModified(),
                    mimeType = guessMimeType(file.name),
                )
            }
    }

    fun guessMimeType(fileName: String): String {
        val ext = fileName.substringAfterLast('.', "").lowercase(Locale.US)
        if (ext.isBlank()) return "application/octet-stream"
        MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext)?.let { return it }
        return when (ext) {
            "ts" -> "video/mp2t"
            "m3u8" -> "application/vnd.apple.mpegurl"
            "mp4" -> "video/mp4"
            "m4a" -> "audio/mp4"
            "aac" -> "audio/aac"
            "pdf" -> "application/pdf"
            "zip" -> "application/zip"
            else -> "application/octet-stream"
        }
    }

    fun formatSize(bytes: Long): String {
        if (bytes < 0L) return "Unknown size"
        if (bytes < 1024L) return "$bytes B"
        val kb = bytes / 1024.0
        if (kb < 1024.0) return String.format(Locale.US, "%.1f KB", kb)
        val mb = kb / 1024.0
        if (mb < 1024.0) return String.format(Locale.US, "%.2f MB", mb)
        return String.format(Locale.US, "%.2f GB", mb / 1024.0)
    }

    fun formatTimestamp(ms: Long): String {
        val fmt = SimpleDateFormat("dd MMM yyyy, HH:mm", Locale.US)
        return fmt.format(Date(ms))
    }

    fun openFile(context: Context, item: SavedDownloadFile): Result<Unit> = runCatching {
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", item.file)
        val intent = Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(uri, item.mimeType)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        context.startActivity(Intent.createChooser(intent, "Open ${item.name}").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }

    fun shareFile(context: Context, item: SavedDownloadFile): Result<Unit> = runCatching {
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", item.file)
        val intent = Intent(Intent.ACTION_SEND).apply {
            type = item.mimeType
            putExtra(Intent.EXTRA_STREAM, uri)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        context.startActivity(Intent.createChooser(intent, "Share ${item.name}").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    }
}
