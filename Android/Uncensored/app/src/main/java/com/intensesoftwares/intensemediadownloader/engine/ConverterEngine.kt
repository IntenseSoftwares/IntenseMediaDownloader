package com.intensesoftwares.intensemediadownloader.engine

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.os.Build
import android.os.Environment
import com.yausername.youtubedl_android.YoutubeDL
import com.yausername.youtubedl_android.YoutubeDLRequest
import org.apache.commons.compress.archivers.tar.TarArchiveInputStream
import org.apache.commons.compress.compressors.gzip.GzipCompressorInputStream
import java.io.BufferedInputStream
import java.io.File
import java.io.FileOutputStream
import java.util.zip.ZipEntry
import java.util.zip.ZipInputStream
import java.util.zip.ZipOutputStream

class ConverterEngine(private val context: Context) {
    private val outDir: File
        get() = File(
            context.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS) ?: context.filesDir,
            "IntenseMediaDownloader/Converted",
        ).apply { mkdirs() }

    fun convertImage(sourceUri: Uri, targetFormat: String, quality: Int = 90): Result<File> = runCatching {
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
        val outFile = File(outDir, "converted_${System.currentTimeMillis()}.$ext")
        FileOutputStream(outFile).use { fos ->
            check(bitmap.compress(compressFmt, quality.coerceIn(10, 100), fos)) {
                "Image encoding failed."
            }
        }
        bitmap.recycle()
        outFile
    }

    fun extractArchive(sourceUri: Uri, displayName: String): Result<File> = runCatching {
        val targetFolder = File(outDir, "extracted_${System.currentTimeMillis()}").apply { mkdirs() }
        val lower = displayName.lowercase()
        val canonicalRoot = targetFolder.canonicalPath + File.separator
        val ins = context.contentResolver.openInputStream(sourceUri) ?: error("Cannot open archive.")
        ins.use { raw ->
            if (lower.endsWith(".tar.gz") || lower.endsWith(".tgz")) {
                TarArchiveInputStream(GzipCompressorInputStream(BufferedInputStream(raw))).use { tar ->
                    var entry = tar.nextEntry
                    var count = 0
                    while (entry != null && count < 5000) {
                        val dest = File(targetFolder, entry.name)
                        require(dest.canonicalPath.startsWith(canonicalRoot)) { "Blocked path traversal in archive." }
                        if (entry.isDirectory) {
                            dest.mkdirs()
                        } else {
                            dest.parentFile?.mkdirs()
                            FileOutputStream(dest).use { tar.copyTo(it) }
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
                        val dest = File(targetFolder, entry.name)
                        require(dest.canonicalPath.startsWith(canonicalRoot)) { "Blocked path traversal in archive." }
                        if (entry.isDirectory) {
                            dest.mkdirs()
                        } else {
                            dest.parentFile?.mkdirs()
                            FileOutputStream(dest).use { zis.copyTo(it) }
                        }
                        count++
                        zis.closeEntry()
                        entry = zis.nextEntry
                    }
                }
            }
        }
        targetFolder
    }

    fun createZip(uris: List<Pair<Uri, String>>): Result<File> = runCatching {
        require(uris.isNotEmpty()) { "Select at least one file." }
        val outZip = File(outDir, "archive_${System.currentTimeMillis()}.zip")
        ZipOutputStream(FileOutputStream(outZip)).use { zos ->
            uris.forEachIndexed { idx, (uri, name) ->
                val safeName = name.replace(Regex("""[\\/:*?"<>|]"""), "_").ifBlank { "file_$idx" }
                context.contentResolver.openInputStream(uri)?.use { ins ->
                    zos.putNextEntry(ZipEntry(safeName))
                    ins.copyTo(zos)
                    zos.closeEntry()
                }
            }
        }
        outZip
    }

    fun convertMediaWithYtDlp(sourceUri: Uri, targetExt: String): Result<File> = runCatching {
        val tempIn = File(context.cacheDir, "conv_in_${System.currentTimeMillis()}")
        context.contentResolver.openInputStream(sourceUri)?.use { ins ->
            FileOutputStream(tempIn).use { ins.copyTo(it) }
        } ?: error("Cannot read selected media file.")
        val safeExt = targetExt.lowercase().filter { it.isLetterOrDigit() }.ifBlank { "mp3" }
        val outFile = File(outDir, "media_${System.currentTimeMillis()}.$safeExt")
        try {
            val ffmpeg = File(context.applicationInfo.nativeLibraryDir, "libffmpeg.so")
            check(ffmpeg.exists()) { "Bundled FFmpeg engine is unavailable on this device ABI." }
            val proc = ProcessBuilder(ffmpeg.absolutePath, "-y", "-i", tempIn.absolutePath, outFile.absolutePath)
                .redirectErrorStream(true)
                .start()
            val exit = proc.waitFor()
            check(exit == 0 && outFile.exists()) { "FFmpeg conversion failed (exit $exit)." }
            outFile
        } finally {
            tempIn.delete()
        }
    }
}
