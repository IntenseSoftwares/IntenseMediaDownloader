package com.intensesoftwares.intensemediadownloader.playstore.engine

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaMuxer
import android.net.Uri
import android.os.Build
import com.intensesoftwares.intensemediadownloader.playstore.data.PlayStoreStorage
import com.intensesoftwares.intensemediadownloader.playstore.data.PublishedMedia
import com.intensesoftwares.intensemediadownloader.playstore.model.SaveLocationMode
import org.apache.commons.compress.archivers.tar.TarArchiveInputStream
import org.apache.commons.compress.compressors.gzip.GzipCompressorInputStream
import java.io.BufferedInputStream
import java.io.File
import java.io.FileOutputStream
import java.io.RandomAccessFile
import java.nio.ByteBuffer
import java.util.zip.ZipEntry
import java.util.zip.ZipInputStream
import java.util.zip.ZipOutputStream

/**
 * 100% local image, media, and archive converter.
 * - Uses bundled FFmpeg (`libffmpeg.so`) for broad audio/video conversion
 *   (`mp3`, `m4a`, `opus`, `flac`, `wav`, `mp4`, `mkv`, `webm`).
 * - Falls back automatically to built-in Android codecs (`MediaExtractor`, `MediaMuxer`, `MediaCodec`)
 *   for `m4a`, `wav`, and `mp4` when `libffmpeg.so` is unavailable on a device ABI.
 * - Pure-Java `commons-compress` / `java.util.zip` for archive operations.
 */
class ConverterEngine(private val context: Context) {

    fun convertImage(
        sourceUri: Uri,
        targetFormat: String,
        quality: Int = 90,
        saveMode: SaveLocationMode = SaveLocationMode.PUBLIC_DOWNLOADS,
    ): Result<PublishedMedia> = runCatching {
        val fmt = targetFormat.lowercase()
        val bitmap = context.contentResolver.openInputStream(sourceUri)?.use { BitmapFactory.decodeStream(it) }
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
        val tempDir = PlayStoreStorage.tempWorkDir(context, "conv_img_${System.currentTimeMillis()}")
        val name = "converted_${System.currentTimeMillis()}.$ext"
        val tempOut = File(tempDir, name)
        try {
            FileOutputStream(tempOut).use { fos ->
                check(bitmap.compress(compressFmt, quality.coerceIn(10, 100), fos)) {
                    "Image conversion failed."
                }
            }
            PlayStoreStorage.publishFile(context, tempOut, saveMode, "Converted", name)
        } finally {
            bitmap.recycle()
            runCatching { tempDir.deleteRecursively() }
        }
    }

    /**
     * Converts/extracts local audio or video using bundled FFmpeg (`libffmpeg.so`) when available,
     * falling back to built-in Android codecs for `m4a`, `wav`, and `mp4`.
     */
    fun convertMedia(
        sourceUri: Uri,
        displayName: String,
        targetExt: String,
        saveMode: SaveLocationMode = SaveLocationMode.PUBLIC_DOWNLOADS,
        qualityHint: String = "",
        subfolder: String = "Converted",
    ): Result<PublishedMedia> = runCatching {
        val ext = targetExt.lowercase().filter { it.isLetterOrDigit() }.ifBlank { "mp3" }
        val stem = PlayStoreStorage.sanitizeFileName(displayName.substringBeforeLast('.').ifBlank { "media" })
        val outName = "${stem}_converted.$ext"
        val tempDir = PlayStoreStorage.tempWorkDir(context, "conv_media_${System.currentTimeMillis()}")
        val tempOut = File(tempDir, outName)
        try {
            val ffmpeg = File(context.applicationInfo.nativeLibraryDir, "libffmpeg.so")
            val ffmpegUsed = if (ffmpeg.exists()) {
                val tempIn = File(tempDir, "input_media")
                context.contentResolver.openInputStream(sourceUri)?.use { ins ->
                    FileOutputStream(tempIn).use { ins.copyTo(it) }
                } ?: error("Cannot read selected media file.")
                val cmd = buildFfmpegCommand(ffmpeg.absolutePath, tempIn.absolutePath, tempOut.absolutePath, ext, qualityHint)
                val proc = ProcessBuilder(cmd).redirectErrorStream(true).start()
                val outputTail = proc.inputStream.bufferedReader().use { it.readText().takeLast(300) }
                val exit = proc.waitFor()
                if (exit == 0 && tempOut.exists() && tempOut.length() > 0L) {
                    true
                } else if (ext in setOf("m4a", "wav", "mp4")) {
                    false
                } else {
                    error("FFmpeg conversion failed (exit $exit): $outputTail")
                }
            } else {
                false
            }
            if (!ffmpegUsed) {
                when (ext) {
                    "m4a" -> extractAudioToM4a(sourceUri, tempOut)
                    "wav" -> decodeAudioToWav(sourceUri, tempOut)
                    "mp4" -> remuxToMp4(sourceUri, tempOut)
                    else -> error("Bundled FFmpeg engine is unavailable on this device ABI for .$ext conversion.")
                }
            }
            check(tempOut.exists() && tempOut.length() > 0L) { "No output was produced." }
            PlayStoreStorage.publishFile(context, tempOut, saveMode, subfolder, outName)
        } finally {
            runCatching { tempDir.deleteRecursively() }
        }
    }

    private fun buildFfmpegCommand(
        ffmpegPath: String,
        inputPath: String,
        outputPath: String,
        ext: String,
        qualityHint: String,
    ): List<String> = buildList {
        add(ffmpegPath)
        add("-y")
        add("-i")
        add(inputPath)
        val bitrateHint = qualityHint.trim().lowercase().removeSuffix("kbps").removeSuffix("k")
        when (ext) {
            "mp3", "m4a", "opus" -> {
                add("-vn")
                if (bitrateHint in setOf("320", "256", "192", "128")) {
                    add("-b:a")
                    add("${bitrateHint}k")
                }
            }
            "flac", "wav" -> add("-vn")
        }
        add(outputPath)
    }

    private fun extractAudioToM4a(sourceUri: Uri, outFile: File) {
        val extractor = MediaExtractor()
        try {
            extractor.setDataSource(context, sourceUri, null)
            val audioTrack = findTrack(extractor, "audio/")
                ?: error("No audio track found in the selected file.")
            val inFormat = extractor.getTrackFormat(audioTrack)
            val mime = inFormat.getString(MediaFormat.KEY_MIME).orEmpty()
            extractor.selectTrack(audioTrack)

            if (mime == MediaFormat.MIMETYPE_AUDIO_AAC) {
                val muxer = MediaMuxer(outFile.absolutePath, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
                var started = false
                try {
                    val outTrack = muxer.addTrack(inFormat)
                    muxer.start()
                    started = true
                    copySamples(extractor, muxer, outTrack)
                } finally {
                    if (started) runCatching { muxer.stop() }
                    runCatching { muxer.release() }
                }
            } else {
                transcodeAudioToAacM4a(extractor, inFormat, outFile)
            }
        } finally {
            runCatching { extractor.release() }
        }
    }

    private fun remuxToMp4(sourceUri: Uri, outFile: File) {
        val extractor = MediaExtractor()
        val muxer = MediaMuxer(outFile.absolutePath, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
        var started = false
        try {
            extractor.setDataSource(context, sourceUri, null)
            val trackMap = mutableMapOf<Int, Int>()
            for (i in 0 until extractor.trackCount) {
                val fmt = extractor.getTrackFormat(i)
                val mime = fmt.getString(MediaFormat.KEY_MIME).orEmpty()
                if (mime.startsWith("video/") || mime.startsWith("audio/")) {
                    val compatible = mime in setOf(
                        MediaFormat.MIMETYPE_VIDEO_AVC,
                        MediaFormat.MIMETYPE_VIDEO_HEVC,
                        MediaFormat.MIMETYPE_VIDEO_MPEG4,
                        MediaFormat.MIMETYPE_AUDIO_AAC,
                    )
                    if (compatible) {
                        trackMap[i] = muxer.addTrack(fmt)
                        extractor.selectTrack(i)
                    }
                }
            }
            require(trackMap.isNotEmpty()) {
                "This file's codecs cannot be remuxed into MP4 directly on this device."
            }
            muxer.start()
            started = true
            val buf = ByteBuffer.allocate(1024 * 1024)
            val info = MediaCodec.BufferInfo()
            while (true) {
                val srcTrack = extractor.sampleTrackIndex
                if (srcTrack < 0) break
                val dstTrack = trackMap[srcTrack]
                if (dstTrack != null) {
                    buf.clear()
                    val size = extractor.readSampleData(buf, 0)
                    if (size < 0) break
                    info.offset = 0
                    info.size = size
                    info.presentationTimeUs = extractor.sampleTime.coerceAtLeast(0L)
                    val sf = extractor.sampleFlags
                    info.flags = (if ((sf and MediaExtractor.SAMPLE_FLAG_SYNC) != 0) MediaCodec.BUFFER_FLAG_KEY_FRAME else 0) or
                        (if ((sf and MediaExtractor.SAMPLE_FLAG_PARTIAL_FRAME) != 0) MediaCodec.BUFFER_FLAG_PARTIAL_FRAME else 0)
                    muxer.writeSampleData(dstTrack, buf, info)
                }
                extractor.advance()
            }
        } finally {
            runCatching { extractor.release() }
            if (started) runCatching { muxer.stop() }
            runCatching { muxer.release() }
        }
    }

    private fun decodeAudioToWav(sourceUri: Uri, outFile: File) {
        val extractor = MediaExtractor()
        var decoder: MediaCodec? = null
        try {
            extractor.setDataSource(context, sourceUri, null)
            val audioTrack = findTrack(extractor, "audio/")
                ?: error("No audio track found in the selected file.")
            val inFormat = extractor.getTrackFormat(audioTrack)
            val mime = inFormat.getString(MediaFormat.KEY_MIME)
                ?: error("Unknown audio format.")
            val sampleRate = inFormat.getInteger(MediaFormat.KEY_SAMPLE_RATE)
            val channels = inFormat.getInteger(MediaFormat.KEY_CHANNEL_COUNT)
            extractor.selectTrack(audioTrack)

            decoder = MediaCodec.createDecoderByType(mime)
            decoder.configure(inFormat, null, null, 0)
            decoder.start()

            var pcmBytes = 0L
            FileOutputStream(outFile).use { fos ->
                fos.write(ByteArray(44)) // Placeholder WAV header
                val info = MediaCodec.BufferInfo()
                var inputDone = false
                var outputDone = false
                while (!outputDone) {
                    if (!inputDone) {
                        val inIdx = decoder.dequeueInputBuffer(10_000)
                        if (inIdx >= 0) {
                            val inBuf = decoder.getInputBuffer(inIdx)!!
                            val sampleSize = extractor.readSampleData(inBuf, 0)
                            if (sampleSize < 0) {
                                decoder.queueInputBuffer(inIdx, 0, 0, 0L, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
                                inputDone = true
                            } else {
                                decoder.queueInputBuffer(inIdx, 0, sampleSize, extractor.sampleTime, 0)
                                extractor.advance()
                            }
                        }
                    }
                    val outIdx = decoder.dequeueOutputBuffer(info, 10_000)
                    if (outIdx >= 0) {
                        val outBuf = decoder.getOutputBuffer(outIdx)!!
                        if (info.size > 0) {
                            val chunk = ByteArray(info.size)
                            outBuf.position(info.offset)
                            outBuf.limit(info.offset + info.size)
                            outBuf.get(chunk)
                            fos.write(chunk)
                            pcmBytes += chunk.size
                        }
                        decoder.releaseOutputBuffer(outIdx, false)
                        if ((info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM) != 0) {
                            outputDone = true
                        }
                    }
                }
            }
            writeWavHeader(outFile, pcmBytes, sampleRate, channels)
        } finally {
            runCatching { decoder?.stop() }
            runCatching { decoder?.release() }
            runCatching { extractor.release() }
        }
    }

    private fun transcodeAudioToAacM4a(extractor: MediaExtractor, inFormat: MediaFormat, outFile: File) {
        val inMime = inFormat.getString(MediaFormat.KEY_MIME) ?: error("Unknown audio format.")
        val sampleRate = inFormat.getInteger(MediaFormat.KEY_SAMPLE_RATE)
        val channels = inFormat.getInteger(MediaFormat.KEY_CHANNEL_COUNT)
        val decoder = MediaCodec.createDecoderByType(inMime)
        val encFormat = MediaFormat.createAudioFormat(MediaFormat.MIMETYPE_AUDIO_AAC, sampleRate, channels).apply {
            setInteger(MediaFormat.KEY_AAC_PROFILE, MediaCodecInfo.CodecProfileLevel.AACObjectLC)
            setInteger(MediaFormat.KEY_BIT_RATE, if (channels >= 2) 192_000 else 128_000)
            setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, 64 * 1024)
        }
        val encoder = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_AUDIO_AAC)
        val muxer = MediaMuxer(outFile.absolutePath, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
        var muxerStarted = false
        var muxTrack = -1
        try {
            decoder.configure(inFormat, null, null, 0)
            decoder.start()
            encoder.configure(encFormat, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
            encoder.start()

            val decInfo = MediaCodec.BufferInfo()
            val encInfo = MediaCodec.BufferInfo()
            var extractorDone = false
            var decoderDone = false
            var encoderDone = false
            var queuedPcmFrames = 0L

            while (!encoderDone) {
                if (!extractorDone) {
                    val inIdx = decoder.dequeueInputBuffer(5_000)
                    if (inIdx >= 0) {
                        val buf = decoder.getInputBuffer(inIdx)!!
                        val sz = extractor.readSampleData(buf, 0)
                        if (sz < 0) {
                            decoder.queueInputBuffer(inIdx, 0, 0, 0L, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
                            extractorDone = true
                        } else {
                            decoder.queueInputBuffer(inIdx, 0, sz, extractor.sampleTime, 0)
                            extractor.advance()
                        }
                    }
                }
                if (!decoderDone) {
                    val decOut = decoder.dequeueOutputBuffer(decInfo, 5_000)
                    if (decOut >= 0) {
                        val eos = (decInfo.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM) != 0
                        if (decInfo.size > 0) {
                            val pcmBuf = decoder.getOutputBuffer(decOut)!!
                            pcmBuf.position(decInfo.offset)
                            pcmBuf.limit(decInfo.offset + decInfo.size)
                            val chunk = ByteArray(decInfo.size)
                            pcmBuf.get(chunk)
                            var offset = 0
                            while (offset < chunk.size) {
                                val encIn = encoder.dequeueInputBuffer(10_000)
                                if (encIn >= 0) {
                                    val eb = encoder.getInputBuffer(encIn)!!
                                    eb.clear()
                                    val toCopy = minOf(eb.remaining(), chunk.size - offset)
                                    eb.put(chunk, offset, toCopy)
                                    val pts = (queuedPcmFrames * 1_000_000L) / sampleRate.coerceAtLeast(1)
                                    queuedPcmFrames += (toCopy / (2 * channels.coerceAtLeast(1)))
                                    encoder.queueInputBuffer(encIn, 0, toCopy, pts, 0)
                                    offset += toCopy
                                }
                            }
                        }
                        decoder.releaseOutputBuffer(decOut, false)
                        if (eos) {
                            val encIn = encoder.dequeueInputBuffer(10_000)
                            if (encIn >= 0) {
                                val pts = (queuedPcmFrames * 1_000_000L) / sampleRate.coerceAtLeast(1)
                                encoder.queueInputBuffer(encIn, 0, 0, pts, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
                            }
                            decoderDone = true
                        }
                    }
                }
                val encOut = encoder.dequeueOutputBuffer(encInfo, 5_000)
                when {
                    encOut == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED -> {
                        if (!muxerStarted) {
                            muxTrack = muxer.addTrack(encoder.outputFormat)
                            muxer.start()
                            muxerStarted = true
                        }
                    }
                    encOut >= 0 -> {
                        val eb = encoder.getOutputBuffer(encOut)!!
                        if ((encInfo.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG) != 0) {
                            encInfo.size = 0
                        }
                        if (encInfo.size > 0 && muxerStarted) {
                            eb.position(encInfo.offset)
                            eb.limit(encInfo.offset + encInfo.size)
                            muxer.writeSampleData(muxTrack, eb, encInfo)
                        }
                        encoder.releaseOutputBuffer(encOut, false)
                        if ((encInfo.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM) != 0) {
                            encoderDone = true
                        }
                    }
                }
            }
        } finally {
            runCatching { decoder.stop() }
            runCatching { decoder.release() }
            runCatching { encoder.stop() }
            runCatching { encoder.release() }
            if (muxerStarted) runCatching { muxer.stop() }
            runCatching { muxer.release() }
        }
    }

    private fun copySamples(extractor: MediaExtractor, muxer: MediaMuxer, trackIndex: Int) {
        val buf = ByteBuffer.allocate(512 * 1024)
        val info = MediaCodec.BufferInfo()
        while (true) {
            buf.clear()
            val sz = extractor.readSampleData(buf, 0)
            if (sz < 0) break
            info.offset = 0
            info.size = sz
            info.presentationTimeUs = extractor.sampleTime.coerceAtLeast(0L)
            val sf = extractor.sampleFlags
            info.flags = (if ((sf and MediaExtractor.SAMPLE_FLAG_SYNC) != 0) MediaCodec.BUFFER_FLAG_KEY_FRAME else 0) or
                (if ((sf and MediaExtractor.SAMPLE_FLAG_PARTIAL_FRAME) != 0) MediaCodec.BUFFER_FLAG_PARTIAL_FRAME else 0)
            muxer.writeSampleData(trackIndex, buf, info)
            extractor.advance()
        }
    }

    private fun findTrack(extractor: MediaExtractor, prefix: String): Int? =
        (0 until extractor.trackCount).firstOrNull {
            extractor.getTrackFormat(it).getString(MediaFormat.KEY_MIME)?.startsWith(prefix) == true
        }

    private fun writeWavHeader(file: File, pcmSize: Long, sampleRate: Int, channels: Int) {
        val byteRate = sampleRate * channels * 2L
        val blockAlign = (channels * 2).toShort()
        val totalDataLen = pcmSize + 36L
        val header = ByteArray(44)
        fun putStr(off: Int, s: String) { s.toByteArray().copyInto(header, off) }
        fun putIntLE(off: Int, v: Int) {
            header[off] = (v and 0xff).toByte()
            header[off + 1] = ((v ushr 8) and 0xff).toByte()
            header[off + 2] = ((v ushr 16) and 0xff).toByte()
            header[off + 3] = ((v ushr 24) and 0xff).toByte()
        }
        fun putShortLE(off: Int, v: Short) {
            header[off] = (v.toInt() and 0xff).toByte()
            header[off + 1] = ((v.toInt() ushr 8) and 0xff).toByte()
        }
        putStr(0, "RIFF")
        putIntLE(4, totalDataLen.coerceAtMost(Int.MAX_VALUE.toLong()).toInt())
        putStr(8, "WAVE")
        putStr(12, "fmt ")
        putIntLE(16, 16)
        putShortLE(20, 1) // PCM
        putShortLE(22, channels.toShort())
        putIntLE(24, sampleRate)
        putIntLE(28, byteRate.toInt())
        putShortLE(32, blockAlign)
        putShortLE(34, 16) // bits per sample
        putStr(36, "data")
        putIntLE(40, pcmSize.coerceAtMost(Int.MAX_VALUE.toLong()).toInt())
        RandomAccessFile(file, "rw").use { raf ->
            raf.seek(0)
            raf.write(header)
        }
    }

    fun extractArchive(
        sourceUri: Uri,
        displayName: String,
        saveMode: SaveLocationMode = SaveLocationMode.PUBLIC_DOWNLOADS,
    ): Result<String> = runCatching {
        val stem = PlayStoreStorage.sanitizeFileName(displayName.substringBeforeLast('.').ifBlank { "extracted" })
        val folderName = "${stem}_${System.currentTimeMillis()}"
        val subfolder = "Converted/$folderName"
        val tempDir = PlayStoreStorage.tempWorkDir(context, "extract_${System.currentTimeMillis()}")
        val lower = displayName.lowercase()
        val canonicalRoot = tempDir.canonicalPath + File.separator
        var extractedCount = 0
        var totalBytes = 0L
        val maxTotalBytes = 512L * 1024L * 1024L
        try {
            val ins = context.contentResolver.openInputStream(sourceUri) ?: error("Cannot open archive.")
            ins.use { raw ->
                if (lower.endsWith(".tar.gz") || lower.endsWith(".tgz")) {
                    TarArchiveInputStream(GzipCompressorInputStream(BufferedInputStream(raw))).use { tar ->
                        var entry = tar.nextEntry
                        var count = 0
                        while (entry != null && count < 5000 && totalBytes < maxTotalBytes) {
                            val dest = File(tempDir, entry.name)
                            require(dest.canonicalPath.startsWith(canonicalRoot)) { "Blocked unsafe path in archive." }
                            if (!entry.isDirectory) {
                                dest.parentFile?.mkdirs()
                                totalBytes += copyBounded(tar, dest, maxTotalBytes - totalBytes)
                                val entrySub = entry.name.replace('\\', '/').substringBeforeLast('/', "")
                                val targetSub = if (entrySub.isNotBlank()) "$subfolder/$entrySub" else subfolder
                                PlayStoreStorage.publishFile(context, dest, saveMode, targetSub, dest.name)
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
                        while (entry != null && count < 5000 && totalBytes < maxTotalBytes) {
                            val dest = File(tempDir, entry.name)
                            require(dest.canonicalPath.startsWith(canonicalRoot)) { "Blocked unsafe path in archive." }
                            if (!entry.isDirectory) {
                                dest.parentFile?.mkdirs()
                                totalBytes += copyBounded(zis, dest, maxTotalBytes - totalBytes)
                                val entrySub = entry.name.replace('\\', '/').substringBeforeLast('/', "")
                                val targetSub = if (entrySub.isNotBlank()) "$subfolder/$entrySub" else subfolder
                                PlayStoreStorage.publishFile(context, dest, saveMode, targetSub, dest.name)
                                extractedCount++
                            }
                            count++
                            zis.closeEntry()
                            entry = zis.nextEntry
                        }
                    }
                }
            }
            "Extracted $extractedCount file(s) to $subfolder"
        } finally {
            runCatching { tempDir.deleteRecursively() }
        }
    }

    private fun copyBounded(input: java.io.InputStream, dest: File, budget: Long): Long {
        var written = 0L
        FileOutputStream(dest).use { out ->
            val buf = ByteArray(16 * 1024)
            while (true) {
                val n = input.read(buf)
                if (n < 0) break
                written += n
                require(written <= budget) { "Archive exceeds the 512 MB extraction limit." }
                out.write(buf, 0, n)
            }
        }
        return written
    }

    fun createZip(
        uris: List<Pair<Uri, String>>,
        saveMode: SaveLocationMode = SaveLocationMode.PUBLIC_DOWNLOADS,
    ): Result<PublishedMedia> = runCatching {
        require(uris.isNotEmpty()) { "Select at least one file." }
        val tempDir = PlayStoreStorage.tempWorkDir(context, "zip_${System.currentTimeMillis()}")
        val zipName = "archive_${System.currentTimeMillis()}.zip"
        val tempZip = File(tempDir, zipName)
        val usedNames = mutableSetOf<String>()
        try {
            ZipOutputStream(FileOutputStream(tempZip)).use { zos ->
                uris.forEachIndexed { idx, (uri, name) ->
                    var safeName = PlayStoreStorage.sanitizeFileName(name.ifBlank { "file_$idx" })
                    var counter = 2
                    val orig = safeName
                    while (!usedNames.add(safeName)) {
                        val stem = orig.substringBeforeLast('.', orig)
                        val ext = orig.substringAfterLast('.', "")
                        safeName = if (ext.isNotEmpty() && orig.contains('.')) "$stem ($counter).$ext" else "$stem ($counter)"
                        counter++
                    }
                    context.contentResolver.openInputStream(uri)?.use { ins ->
                        zos.putNextEntry(ZipEntry(safeName))
                        ins.copyTo(zos)
                        zos.closeEntry()
                    }
                }
            }
            PlayStoreStorage.publishFile(context, tempZip, saveMode, "Converted", zipName, "application/zip")
        } finally {
            runCatching { tempDir.deleteRecursively() }
        }
    }
}
