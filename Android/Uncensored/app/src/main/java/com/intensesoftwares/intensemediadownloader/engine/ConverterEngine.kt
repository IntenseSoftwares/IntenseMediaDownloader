package com.intensesoftwares.intensemediadownloader.engine

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.os.Build
import org.apache.commons.compress.archivers.tar.TarArchiveInputStream
import org.apache.commons.compress.compressors.gzip.GzipCompressorInputStream
import java.io.BufferedInputStream
import java.io.File
import java.io.FileOutputStream
import java.util.zip.ZipEntry
import java.util.zip.ZipInputStream
import java.util.zip.ZipOutputStream

class ConverterEngine(private val context: Context) {

    fun convertImage(sourceUri: Uri, targetFormat: String, quality: Int = 90): Result<PublishedMedia> = runCatching {
        val fmt = targetFormat.lowercase()
        val input = context.contentResolver.openInputStream(sourceUri)
            ?: error("Could not read selected image.")
        val bitmap = input.use { BitmapFactory.decodeStream(it) }
            ?: error("Unsupported or corrupted image file.")
        val ext = when (fmt) {
            "jpg", "jpeg" -> "jpg"
            "webp" -> "webp"
            else -> "png"
        }
        val compressFmt = when (ext) {
            "jpg" -> Bitmap.CompressFormat.JPEG
            "webp" -> if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                Bitmap.CompressFormat.WEBP_LOSSY
            } else {
                @Suppress("DEPRECATION")
                Bitmap.CompressFormat.WEBP
            }
            else -> Bitmap.CompressFormat.PNG
        }
        val tempDir = MediaStorageHelper.tempWorkDir(context, "conv_img_${System.currentTimeMillis()}")
        val name = "converted_${System.currentTimeMillis()}.$ext"
        val tempOut = File(tempDir, name)
        try {
            FileOutputStream(tempOut).use { fos ->
                check(bitmap.compress(compressFmt, quality.coerceIn(10, 100), fos)) {
                    "Image encoding failed."
                }
            }
            MediaStorageHelper.publishFile(context, tempOut, "Converted", name)
        } finally {
            bitmap.recycle()
            runCatching { tempDir.deleteRecursively() }
        }
    }

    fun extractArchive(sourceUri: Uri, displayName: String): Result<String> = runCatching {
        val stem = MediaStorageHelper.sanitizeFileName(displayName.substringBeforeLast('.').ifBlank { "extracted" })
        val folderName = "${stem}_${System.currentTimeMillis()}"
        val subfolder = "Converted/$folderName"
        val tempDir = MediaStorageHelper.tempWorkDir(context, "extract_${System.currentTimeMillis()}")
        val lower = displayName.lowercase()
        val canonicalRoot = tempDir.canonicalPath + File.separator
        var extractedCount = 0
        try {
            val ins = context.contentResolver.openInputStream(sourceUri) ?: error("Cannot open archive.")
            ins.use { raw ->
                if (lower.endsWith(".tar.gz") || lower.endsWith(".tgz")) {
                    TarArchiveInputStream(GzipCompressorInputStream(BufferedInputStream(raw))).use { tar ->
                        var entry = tar.nextEntry
                        var count = 0
                        while (entry != null && count < 5000) {
                            val dest = File(tempDir, entry.name)
                            require(dest.canonicalPath.startsWith(canonicalRoot)) { "Blocked path traversal in archive." }
                            if (!entry.isDirectory) {
                                dest.parentFile?.mkdirs()
                                FileOutputStream(dest).use { tar.copyTo(it) }
                                val entrySub = entry.name.replace('\\', '/').substringBeforeLast('/', "")
                                val targetSub = if (entrySub.isNotBlank()) "$subfolder/$entrySub" else subfolder
                                MediaStorageHelper.publishFile(context, dest, targetSub, dest.name)
                                extractedCount++
                            }
                            count++
                            entry = tar.nextEntry
                        }
                    }
                } else {
                    ZipInputStream(BufferedInputStream(raw)).use { zis ->
                        var entry: ZipEntry? = zis.nextEntry
                        var count = 0
                        while (entry != null && count < 5000) {
                            val dest = File(tempDir, entry.name)
                            require(dest.canonicalPath.startsWith(canonicalRoot)) { "Blocked path traversal in archive." }
                            if (!entry.isDirectory) {
                                dest.parentFile?.mkdirs()
                                FileOutputStream(dest).use { zis.copyTo(it) }
                                val entrySub = entry.name.replace('\\', '/').substringBeforeLast('/', "")
                                val targetSub = if (entrySub.isNotBlank()) "$subfolder/$entrySub" else subfolder
                                MediaStorageHelper.publishFile(context, dest, targetSub, dest.name)
                                extractedCount++
                            }
                            count++
                            zis.closeEntry()
                            entry = zis.nextEntry
                        }
                    }
                }
            }
            "Extracted $extractedCount file(s) to Download/IMD/$subfolder"
        } finally {
            runCatching { tempDir.deleteRecursively() }
        }
    }

    fun createZip(uris: List<Pair<Uri, String>>): Result<PublishedMedia> = runCatching {
        require(uris.isNotEmpty()) { "Select at least one file." }
        val tempDir = MediaStorageHelper.tempWorkDir(context, "zip_${System.currentTimeMillis()}")
        val zipName = "archive_${System.currentTimeMillis()}.zip"
        val tempZip = File(tempDir, zipName)
        try {
            ZipOutputStream(FileOutputStream(tempZip)).use { zos ->
                uris.forEachIndexed { idx, (uri, name) ->
                    val safeName = MediaStorageHelper.sanitizeFileName(name.ifBlank { "file_$idx" })
                    context.contentResolver.openInputStream(uri)?.use { ins ->
                        zos.putNextEntry(ZipEntry(safeName))
                        ins.copyTo(zos)
                        zos.closeEntry()
                    }
                }
            }
            MediaStorageHelper.publishFile(context, tempZip, "Converted", zipName, "application/zip")
        } finally {
            runCatching { tempDir.deleteRecursively() }
        }
    }

    fun convertMediaWithYtDlp(sourceUri: Uri, targetExt: String): Result<PublishedMedia> = runCatching {
        val tempDir = MediaStorageHelper.tempWorkDir(context, "conv_media_${System.currentTimeMillis()}")
        val tempIn = File(tempDir, "input_media")
        context.contentResolver.openInputStream(sourceUri)?.use { ins ->
            FileOutputStream(tempIn).use { ins.copyTo(it) }
        } ?: error("Cannot read selected media file.")
        val safeExt = targetExt.lowercase().filter { it.isLetterOrDigit() }.ifBlank { "mp3" }
        val outName = "media_${System.currentTimeMillis()}.$safeExt"
        val tempOut = File(tempDir, outName)
        try {
            val ffmpeg = File(context.applicationInfo.nativeLibraryDir, "libffmpeg.so")
            check(ffmpeg.exists()) { "Bundled FFmpeg engine is unavailable on this device ABI." }
            val proc = ProcessBuilder(ffmpeg.absolutePath, "-y", "-i", tempIn.absolutePath, tempOut.absolutePath)
                .redirectErrorStream(true)
                .start()
            val exit = proc.waitFor()
            check(exit == 0 && tempOut.exists()) { "FFmpeg conversion failed (exit $exit)." }
            MediaStorageHelper.publishFile(context, tempOut, "Converted", outName)
        } finally {
            runCatching { tempDir.deleteRecursively() }
        }
    }
}
