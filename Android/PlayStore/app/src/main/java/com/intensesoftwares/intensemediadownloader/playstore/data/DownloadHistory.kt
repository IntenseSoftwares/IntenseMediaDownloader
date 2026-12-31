package com.intensesoftwares.intensemediadownloader.playstore.data

import android.content.Context
import android.os.Environment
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
    val locationLabel: String = "App Downloads / ${PlayStoreStorage.LEGACY_APP_FOLDER}",
)

object DownloadHistory {
    fun downloadsDir(context: Context): File = File(
        context.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS) ?: context.filesDir,
        PlayStoreStorage.LEGACY_APP_FOLDER,
    ).apply { mkdirs() }

    fun listSavedFiles(context: Context): List<SavedDownloadFile> {
        val base = context.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS) ?: context.filesDir
        val dirs = listOf(
            File(base, PlayStoreStorage.LEGACY_APP_FOLDER) to "App Downloads / ${PlayStoreStorage.LEGACY_APP_FOLDER}",
            File(base, PlayStoreStorage.PUBLIC_ROOT_FOLDER) to "App Downloads / ${PlayStoreStorage.PUBLIC_ROOT_FOLDER}",
        )
        return dirs
            .flatMap { (dir, label) ->
                if (!dir.exists()) return@flatMap emptyList()
                dir.walkTopDown()
                    .maxDepth(3)
                    .filter { it.isFile && !it.name.endsWith(".part") }
                    .map { file ->
                        SavedDownloadFile(
                            file = file,
                            name = file.name,
                            sizeBytes = file.length(),
                            lastModifiedMs = file.lastModified(),
                            mimeType = guessMimeType(file.name),
                            locationLabel = label,
                        )
                    }
                    .toList()
            }
            .sortedByDescending { it.lastModifiedMs }
    }

    fun guessMimeType(fileName: String): String = PlayStoreStorage.inferMimeType(fileName)

    fun formatSize(bytes: Long): String {
        if (bytes < 0L) return "Unknown size"
        if (bytes < 1024L) return "$bytes B"
        val kb = bytes / 1024.0
        if (kb < 1024.0) return String.format(Locale.US, "%.1f KB", kb)
        val mb = kb / 1024.0
        if (mb < 1024.0) return String.format(Locale.US, "%.2f MB", mb)
        return String.format(Locale.US, "%.2f GB", mb / 1024.0)
    }

    fun formatSpeed(bps: Long): String {
        if (bps <= 0L) return ""
        return "${formatSize(bps)}/s"
    }

    fun formatTimestamp(ms: Long): String {
        val fmt = SimpleDateFormat("dd MMM yyyy, HH:mm", Locale.US)
        return fmt.format(Date(ms))
    }

    fun openFile(context: Context, item: SavedDownloadFile): Result<Unit> = runCatching {
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", item.file)
        PlayStoreStorage.openFile(context, uri.toString(), item.mimeType).getOrThrow()
    }

    fun shareFile(context: Context, item: SavedDownloadFile): Result<Unit> = runCatching {
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", item.file)
        PlayStoreStorage.shareFile(context, uri.toString(), item.mimeType, item.name).getOrThrow()
    }
}
