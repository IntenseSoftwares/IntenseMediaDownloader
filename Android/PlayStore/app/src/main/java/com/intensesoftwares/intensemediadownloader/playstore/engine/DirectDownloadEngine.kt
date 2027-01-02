package com.intensesoftwares.intensemediadownloader.playstore.engine

import android.content.Context
import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaMuxer
import com.intensesoftwares.intensemediadownloader.playstore.data.PlayStoreStorage
import com.intensesoftwares.intensemediadownloader.playstore.data.PublishedMedia
import com.intensesoftwares.intensemediadownloader.playstore.model.DownloadJob
import com.intensesoftwares.intensemediadownloader.playstore.model.SaveLocationMode
import kotlinx.coroutines.CancellationException
import okhttp3.Call
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.ResponseBody
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.net.Inet4Address
import java.net.Inet6Address
import java.net.InetAddress
import java.net.URI
import java.net.URLDecoder
import java.nio.ByteBuffer
import java.nio.charset.StandardCharsets
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.TimeUnit

data class DirectVariantOption(
    val url: String,
    val label: String,
    val audioPlaylistUrl: String? = null,
)

data class DirectPreview(
    val url: String,
    val fileName: String,
    val contentType: String,
    val contentLength: Long,
    val isHls: Boolean = false,
    val isDrmHls: Boolean = false,
    val supportsRange: Boolean = false,
    val variants: List<DirectVariantOption> = emptyList(),
)

data class TransferProgress(
    val percent: Int,
    val bytesDownloaded: Long,
    val totalBytes: Long,
    val speedBps: Long,
    val etag: String? = null,
    val lastModified: String? = null,
    val partPath: String? = null,
)

class DirectDownloadEngine(private val context: Context) {
    private val activeCalls = ConcurrentHashMap<String, Call>()

    private val client = OkHttpClient.Builder()
        .connectTimeout(20, TimeUnit.SECONDS)
        .readTimeout(60, TimeUnit.SECONDS)
        .writeTimeout(30, TimeUnit.SECONDS)
        .followRedirects(true)
        .followSslRedirects(true)
        .addNetworkInterceptor { chain ->
            val req = chain.request()
            require(req.url.scheme.equals("https", ignoreCase = true) || req.url.scheme.equals("http", ignoreCase = true)) {
                "Only HTTP and HTTPS links are allowed for direct downloads."
            }
            require(req.url.username.isEmpty() && req.url.password.isEmpty()) {
                "Links containing embedded credentials are not supported."
            }
            rejectPrivateHost(req.url.host)
            chain.proceed(req)
        }
        .build()

    fun cancelActiveCall(jobId: String) {
        activeCalls.remove(jobId)?.cancel()
    }

    private fun rejectPrivateHost(host: String) {
        require(host.isNotBlank()) { "Missing host." }
        val addresses = InetAddress.getAllByName(host)
        for (addr in addresses) {
            if (addr.isLoopbackAddress ||
                addr.isSiteLocalAddress ||
                addr.isLinkLocalAddress ||
                addr.isAnyLocalAddress ||
                addr.isMulticastAddress ||
                isCarrierGradeNatOrUla(addr)
            ) {
                error("Private or local network links cannot be downloaded directly.")
            }
        }
    }

    private fun isCarrierGradeNatOrUla(addr: InetAddress): Boolean = when (addr) {
        is Inet4Address -> {
            val b0 = addr.address[0].toInt() and 0xff
            val b1 = addr.address[1].toInt() and 0xff
            b0 == 100 && b1 in 64..127 // RFC 6598 CGNAT
        }
        is Inet6Address -> (addr.address[0].toInt() and 0xfe) == 0xfc // fc00::/7 ULA
        else -> false
    }

    private fun validateHttpUrl(url: String): URI {
        val clean = url.trim()
        require(clean.length in 8..2048 && clean.none { it.isISOControl() }) { "Invalid link." }
        val uri = runCatching { URI(clean) }.getOrNull() ?: error("Invalid link.")
        val scheme = uri.scheme?.lowercase()
        require(scheme == "http" || scheme == "https") {
            "Only HTTP and HTTPS links are allowed for direct downloads."
        }
        require(uri.userInfo.isNullOrEmpty()) {
            "Links containing embedded credentials are not supported."
        }
        rejectPrivateHost(uri.host.orEmpty())
        return uri
    }

    private fun isHlsUrlOrType(url: String, contentType: String): Boolean {
        val lowerUrl = url.lowercase()
        val lowerType = contentType.lowercase()
        return lowerUrl.substringBefore('?').endsWith(".m3u8") ||
            lowerUrl.contains(".m3u8?") ||
            lowerType.contains("mpegurl")
    }

    internal fun parseContentDispositionFileName(header: String?): String? {
        if (header.isNullOrBlank()) return null
        // RFC 5987 filename*=UTF-8''...
        Regex("""filename\*\s*=\s*([^;\s]+)""", RegexOption.IGNORE_CASE).find(header)?.let { match ->
            val raw = match.groupValues[1].trim().removeSurrounding("\"")
            val encoded = raw.substringAfter("''", raw)
            val decoded = runCatching {
                URLDecoder.decode(encoded, StandardCharsets.UTF_8.name())
            }.getOrDefault(encoded)
            if (decoded.isNotBlank()) return PlayStoreStorage.sanitizeFileName(decoded)
        }
        Regex("""filename\s*=\s*("([^"]+)"|[^;]+)""", RegexOption.IGNORE_CASE).find(header)?.let { match ->
            val raw = (match.groupValues[2].ifEmpty { match.groupValues[1] }).trim().removeSurrounding("\"")
            if (raw.isNotBlank()) return PlayStoreStorage.sanitizeFileName(raw)
        }
        return null
    }

    private fun deriveFileName(uri: URI, contentDisposition: String?, contentType: String?): String {
        parseContentDispositionFileName(contentDisposition)?.let { return it }
        val leaf = uri.path.orEmpty().substringAfterLast('/')
        val decodedLeaf = runCatching {
            URLDecoder.decode(leaf, StandardCharsets.UTF_8.name())
        }.getOrDefault(leaf)
        val extHint = PlayStoreStorage.extensionFromMime(contentType)
        return PlayStoreStorage.sanitizeFileName(
            decodedLeaf.ifBlank { "download_${System.currentTimeMillis()}" },
            extHint,
        )
    }

    private fun readPlaylistText(body: ResponseBody): String {
        val output = ByteArrayOutputStream()
        val input = body.byteStream()
        val buffer = ByteArray(8 * 1024)
        var total = 0
        while (true) {
            val count = input.read(buffer)
            if (count < 0) break
            total += count
            require(total <= HlsPlaylistParser.MAX_PLAYLIST_BYTES) {
                "The media playlist exceeds the supported 1 MB limit."
            }
            output.write(buffer, 0, count)
        }
        return String(output.toByteArray(), Charsets.UTF_8)
    }

    private fun executeWithRetry(
        jobId: String?,
        request: Request,
        isCancelled: () -> Boolean,
        maxAttempts: Int = 3,
    ): okhttp3.Response {
        var lastError: Exception? = null
        for (attempt in 1..maxAttempts) {
            if (isCancelled()) throw CancellationException("Cancelled.")
            val call = client.newCall(request)
            if (jobId != null) activeCalls[jobId] = call
            try {
                val resp = call.execute()
                if (resp.code in setOf(429, 502, 503, 504) && attempt < maxAttempts) {
                    resp.close()
                    sleepBackoff(attempt, isCancelled)
                    continue
                }
                return resp
            } catch (e: IOException) {
                if (isCancelled() || call.isCanceled()) throw CancellationException("Cancelled.")
                lastError = e
                if (attempt < maxAttempts) {
                    sleepBackoff(attempt, isCancelled)
                }
            } finally {
                if (jobId != null) activeCalls.remove(jobId, call)
            }
        }
        throw lastError ?: IOException("Network request failed.")
    }

    private fun sleepBackoff(attempt: Int, isCancelled: () -> Boolean) {
        val delayMs = 500L * (1L shl (attempt - 1))
        var slept = 0L
        while (slept < delayMs) {
            if (isCancelled()) throw CancellationException("Cancelled.")
            val chunk = minOf(100L, delayMs - slept)
            Thread.sleep(chunk)
            slept += chunk
        }
    }

    private fun fetchPlaylistText(url: String, jobId: String? = null, isCancelled: () -> Boolean = { false }): String {
        validateHttpUrl(url)
        val req = Request.Builder().url(url).build()
        return executeWithRetry(jobId, req, isCancelled).use { response ->
            if (!response.isSuccessful) error("HTTP ${response.code}: ${response.message}")
            val body = response.body ?: error("Empty stream playlist response.")
            readPlaylistText(body)
        }
    }

    private data class HlsInspection(
        val isEncrypted: Boolean,
        val variants: List<DirectVariantOption>,
    )

    private fun inspectHlsPlaylist(url: String, depth: Int = 0): HlsInspection {
        require(depth < 5) { "The stream playlist has too many nested variants." }
        val text = fetchPlaylistText(url)
        if (HlsPlaylistParser.isEncrypted(text)) {
            return HlsInspection(isEncrypted = true, variants = emptyList())
        }
        return when (val playlist = HlsPlaylistParser.parse(url, text)) {
            is ParsedHlsPlaylist.Master -> {
                val options = playlist.variants.map {
                    DirectVariantOption(
                        url = it.url,
                        label = it.displayLabel,
                        audioPlaylistUrl = it.audioPlaylistUrl,
                    )
                }
                val nested = inspectHlsPlaylist(playlist.selectedVariantUrl, depth + 1)
                val audioEncrypted = playlist.selectedAudioPlaylistUrl?.let { aUrl ->
                    inspectHlsPlaylist(aUrl, depth + 1).isEncrypted
                } == true
                HlsInspection(
                    isEncrypted = nested.isEncrypted || audioEncrypted,
                    variants = if (options.size > 1) options else nested.variants,
                )
            }
            is ParsedHlsPlaylist.Media -> HlsInspection(isEncrypted = false, variants = emptyList())
        }
    }

    fun inspect(url: String): Result<DirectPreview> = runCatching {
        val uri = validateHttpUrl(url)
        val headReq = Request.Builder().url(url).head().build()
        var contentType = ""
        var contentLength = -1L
        var contentDisposition: String? = null
        var acceptRanges = false
        var finalUrl = url

        client.newCall(headReq).execute().use { resp ->
            finalUrl = resp.request.url.toString()
            if (resp.isSuccessful) {
                contentType = resp.header("Content-Type").orEmpty()
                contentLength = resp.header("Content-Length")?.toLongOrNull() ?: -1L
                contentDisposition = resp.header("Content-Disposition")
                acceptRanges = resp.header("Accept-Ranges")?.contains("bytes", ignoreCase = true) == true
            } else if (resp.code == 405 || resp.code == 403) {
                // Fall back to a 1-byte ranged GET without downloading the body.
                val probeReq = Request.Builder().url(url).header("Range", "bytes=0-0").build()
                client.newCall(probeReq).execute().use { probe ->
                    finalUrl = probe.request.url.toString()
                    if (!probe.isSuccessful && probe.code != 206) {
                        error("HTTP ${probe.code}: ${probe.message}")
                    }
                    contentType = probe.header("Content-Type").orEmpty()
                    contentDisposition = probe.header("Content-Disposition")
                    acceptRanges = probe.code == 206 ||
                        probe.header("Accept-Ranges")?.contains("bytes", ignoreCase = true) == true
                    val cr = probe.header("Content-Range")
                    contentLength = cr?.substringAfter('/', "")?.toLongOrNull()
                        ?: probe.header("Content-Length")?.toLongOrNull()
                        ?: -1L
                }
            } else {
                error("HTTP ${resp.code}: ${resp.message}")
            }
        }

        val hls = isHlsUrlOrType(finalUrl, contentType)
        val hlsInfo = if (hls) inspectHlsPlaylist(finalUrl) else HlsInspection(false, emptyList())
        val finalUri = runCatching { URI(finalUrl) }.getOrDefault(uri)
        val name = deriveFileName(finalUri, contentDisposition, contentType)
        DirectPreview(
            url = url,
            fileName = name,
            contentType = contentType,
            contentLength = contentLength,
            isHls = hls,
            isDrmHls = hlsInfo.isEncrypted,
            supportsRange = acceptRanges,
            variants = hlsInfo.variants,
        )
    }

    fun downloadDirect(
        job: DownloadJob,
        saveMode: SaveLocationMode,
        isCancelled: () -> Boolean,
        isPaused: () -> Boolean,
        onProgress: (TransferProgress) -> Unit,
    ): PublishedMedia {
        val initialUri = validateHttpUrl(job.url)
        val tempDir = PlayStoreStorage.tempWorkDir(context, job.id)
        val partFile = job.partPath?.let(::File)?.takeIf {
            it.exists() && runCatching { it.canonicalPath.startsWith(PlayStoreStorage.tempRoot(context).canonicalPath) }.getOrDefault(false)
        } ?: File(tempDir, "${job.id}.part")

        var existingBytes = if (partFile.exists()) partFile.length() else 0L
        val reqBuilder = Request.Builder().url(job.url)
        if (existingBytes > 0L) {
            reqBuilder.header("Range", "bytes=$existingBytes-")
            val ifRange = job.etag?.takeIf { it.isNotBlank() } ?: job.lastModified?.takeIf { it.isNotBlank() }
            if (ifRange != null) reqBuilder.header("If-Range", ifRange)
        }

        var response = executeWithRetry(job.id, reqBuilder.build(), { isCancelled() || isPaused() })
        if (response.code == 416 && existingBytes > 0L) {
            // Range no longer valid (file may have changed or completed); restart cleanly.
            response.close()
            partFile.delete()
            existingBytes = 0L
            response = executeWithRetry(job.id, Request.Builder().url(job.url).build(), { isCancelled() || isPaused() })
        }

        var completedNormally = false
        try {
            response.use { resp ->
                if (!resp.isSuccessful && resp.code != 206) {
                    error("HTTP ${resp.code}: ${resp.message}")
                }
                val contentType = resp.header("Content-Type").orEmpty()
                val finalUrl = resp.request.url.toString()
                if (isHlsUrlOrType(finalUrl, contentType)) {
                    val body = resp.body ?: error("Empty stream playlist response.")
                    val playlistText = readPlaylistText(body)
                    val published = downloadHlsFromText(
                        job = job,
                        initialUrl = finalUrl,
                        initialText = playlistText,
                        saveMode = saveMode,
                        isCancelled = isCancelled,
                        isPaused = isPaused,
                        onProgress = onProgress,
                    )
                    completedNormally = true
                    return published
                }

                val append = resp.code == 206 && existingBytes > 0L
                if (!append && existingBytes > 0L) {
                    partFile.delete()
                    existingBytes = 0L
                }
                val body = resp.body ?: error("Empty response body.")
                val bodyLen = body.contentLength()
                val totalBytes = when {
                    append -> {
                        val crTotal = resp.header("Content-Range")?.substringAfter('/', "")?.toLongOrNull()
                        crTotal ?: if (bodyLen > 0L) existingBytes + bodyLen else -1L
                    }
                    else -> bodyLen
                }
                if (totalBytes > 0L) {
                    val needed = (totalBytes - existingBytes).coerceAtLeast(0L)
                    require(PlayStoreStorage.hasSufficientSpace(context, needed)) {
                        "Insufficient storage space for this download."
                    }
                }

                val etag = resp.header("ETag")
                val lastMod = resp.header("Last-Modified")
                val finalUri = runCatching { URI(finalUrl) }.getOrDefault(initialUri)
                val resolvedName = deriveFileName(
                    finalUri,
                    resp.header("Content-Disposition"),
                    contentType,
                )

                var written = existingBytes
                val startTimeMs = System.currentTimeMillis()
                var lastReportMs = 0L
                var bytesAtWindowStart = written
                var windowStartMs = startTimeMs

                body.byteStream().use { input ->
                    FileOutputStream(partFile, append).use { output ->
                        val buffer = ByteArray(32 * 1024)
                        while (true) {
                            if (isCancelled() || isPaused()) throw CancellationException("Stopped.")
                            val count = input.read(buffer)
                            if (count < 0) break
                            output.write(buffer, 0, count)
                            written += count
                            val now = System.currentTimeMillis()
                            if (now - lastReportMs >= 250L) {
                                val elapsedMs = (now - windowStartMs).coerceAtLeast(1L)
                                val speed = ((written - bytesAtWindowStart) * 1000L) / elapsedMs
                                if (elapsedMs >= 2000L) {
                                    bytesAtWindowStart = written
                                    windowStartMs = now
                                }
                                lastReportMs = now
                                val pct = if (totalBytes > 0L) {
                                    ((written * 100L) / totalBytes).toInt().coerceIn(0, 99)
                                } else {
                                    -1
                                }
                                onProgress(
                                    TransferProgress(
                                        percent = pct,
                                        bytesDownloaded = written,
                                        totalBytes = totalBytes,
                                        speedBps = speed.coerceAtLeast(0L),
                                        etag = etag,
                                        lastModified = lastMod,
                                        partPath = partFile.absolutePath,
                                    ),
                                )
                            }
                        }
                    }
                }

                if (isCancelled() || isPaused()) throw CancellationException("Stopped.")
                // Never mark an incomplete or truncated transfer as completed.
                if (totalBytes > 0L && written != totalBytes) {
                    error("Download incomplete ($written of $totalBytes bytes received).")
                }
                require(written > 0L) { "Server returned an empty file." }

                val published = PlayStoreStorage.publishFile(
                    context = context,
                    sourceFile = partFile,
                    mode = saveMode,
                    subfolder = PlayStoreStorage.categoryFolder(job.route),
                    preferredName = job.title.takeIf { it.isNotBlank() && it.contains('.') && !it.endsWith("item") }
                        ?: resolvedName,
                    mimeHint = contentType,
                )
                completedNormally = true
                onProgress(
                    TransferProgress(
                        percent = 100,
                        bytesDownloaded = written,
                        totalBytes = written,
                        speedBps = 0L,
                    ),
                )
                return published
            }
        } finally {
            if (completedNormally || isCancelled()) {
                runCatching { tempDir.deleteRecursively() }
            }
        }
    }

    fun downloadHls(
        job: DownloadJob,
        saveMode: SaveLocationMode,
        isCancelled: () -> Boolean,
        isPaused: () -> Boolean,
        onProgress: (TransferProgress) -> Unit,
    ): PublishedMedia {
        val targetUrl = job.selectedVariantUrl?.takeIf { it.isNotBlank() } ?: job.url
        val text = fetchPlaylistText(targetUrl, job.id) { isCancelled() || isPaused() }
        return downloadHlsFromText(job, targetUrl, text, saveMode, isCancelled, isPaused, onProgress)
    }

    private fun resolveMediaPlaylist(
        jobId: String,
        initialUrl: String,
        initialText: String,
        preferredVariantUrl: String?,
        isCancelled: () -> Boolean,
    ): Triple<String, ParsedHlsPlaylist.Media, String?> {
        var playlistUrl = initialUrl
        var playlistText = initialText
        var audioPlaylistUrl: String? = null
        repeat(5) {
            if (HlsPlaylistParser.isEncrypted(playlistText)) {
                error("Encrypted or DRM-protected streams are not supported.")
            }
            when (val playlist = HlsPlaylistParser.parse(playlistUrl, playlistText)) {
                is ParsedHlsPlaylist.Master -> {
                    val chosen = preferredVariantUrl?.let { pref ->
                        playlist.variants.firstOrNull { it.url == pref }
                    } ?: playlist.variants.first()
                    playlistUrl = chosen.url
                    audioPlaylistUrl = chosen.audioPlaylistUrl
                    playlistText = fetchPlaylistText(playlistUrl, jobId, isCancelled)
                }
                is ParsedHlsPlaylist.Media -> return Triple(playlistUrl, playlist, audioPlaylistUrl)
            }
        }
        error("The stream playlist has too many nested variants.")
    }

    private fun downloadHlsFromText(
        job: DownloadJob,
        initialUrl: String,
        initialText: String,
        saveMode: SaveLocationMode,
        isCancelled: () -> Boolean,
        isPaused: () -> Boolean,
        onProgress: (TransferProgress) -> Unit,
    ): PublishedMedia {
        val stopCheck = { isCancelled() || isPaused() }
        val (_, videoMedia, audioPlaylistUrl) = resolveMediaPlaylist(
            jobId = job.id,
            initialUrl = initialUrl,
            initialText = initialText,
            preferredVariantUrl = job.selectedVariantUrl,
            isCancelled = stopCheck,
        )

        val tempDir = PlayStoreStorage.tempWorkDir(context, job.id)
        try {
            val videoFile = File(tempDir, "video.${videoMedia.outputExtension}")
            var bytesWritten = 0L
            val audioMedia = audioPlaylistUrl?.let { aUrl ->
                val aText = fetchPlaylistText(aUrl, job.id, stopCheck)
                val (_, media, _) = resolveMediaPlaylist(job.id, aUrl, aText, null, stopCheck)
                media
            }
            val totalSegments = (if (videoMedia.initSegment != null) 1 else 0) +
                videoMedia.segments.size +
                (if (audioMedia != null) (if (audioMedia.initSegment != null) 1 else 0) + audioMedia.segments.size else 0)
            var doneSegments = 0

            val reportSeg: (Long) -> Unit = { delta ->
                bytesWritten += delta
                doneSegments++
                val pct = ((doneSegments * 94) / totalSegments.coerceAtLeast(1)).coerceIn(1, 94)
                onProgress(
                    TransferProgress(
                        percent = pct,
                        bytesDownloaded = bytesWritten,
                        totalBytes = -1L,
                        speedBps = 0L,
                    ),
                )
            }

            downloadHlsSegmentsToFile(job.id, videoMedia, videoFile, stopCheck, reportSeg)

            val outputFile: File
            val finalExt: String
            val finalMime: String
            if (audioMedia != null) {
                val audioFile = File(tempDir, "audio.${audioMedia.outputExtension}")
                downloadHlsSegmentsToFile(job.id, audioMedia, audioFile, stopCheck, reportSeg)
                val muxed = File(tempDir, "muxed.mp4")
                muxVideoAndAudioToMp4(videoFile, audioFile, muxed)
                outputFile = muxed
                finalExt = "mp4"
                finalMime = "video/mp4"
            } else {
                outputFile = videoFile
                finalExt = videoMedia.outputExtension
                finalMime = PlayStoreStorage.inferMimeType("stream.$finalExt")
            }

            if (stopCheck()) throw CancellationException("Stopped.")
            val originalLeaf = runCatching { URI(job.url).path.orEmpty().substringAfterLast('/') }.getOrDefault("")
            val stem = originalLeaf.substringBeforeLast('.', originalLeaf)
                .takeIf { it.isNotBlank() } ?: "stream_${System.currentTimeMillis()}"
            val fileName = PlayStoreStorage.sanitizeFileName("$stem.$finalExt")
            val published = PlayStoreStorage.publishFile(
                context = context,
                sourceFile = outputFile,
                mode = saveMode,
                subfolder = PlayStoreStorage.categoryFolder(job.route),
                preferredName = fileName,
                mimeHint = finalMime,
            )
            onProgress(
                TransferProgress(
                    percent = 100,
                    bytesDownloaded = published.sizeBytes,
                    totalBytes = published.sizeBytes,
                    speedBps = 0L,
                ),
            )
            return published
        } finally {
            runCatching { tempDir.deleteRecursively() }
        }
    }

    private fun downloadHlsSegmentsToFile(
        jobId: String,
        media: ParsedHlsPlaylist.Media,
        dest: File,
        isStopped: () -> Boolean,
        onSegmentDone: (Long) -> Unit,
    ) {
        val segments = buildList {
            media.initSegment?.let(::add)
            addAll(media.segments)
        }
        FileOutputStream(dest).use { output ->
            segments.forEachIndexed { idx, seg ->
                if (isStopped()) throw CancellationException("Stopped.")
                val reqBuilder = Request.Builder().url(seg.url)
                seg.byteRange?.let { r ->
                    reqBuilder.header("Range", "bytes=${r.start}-${r.endInclusive}")
                }
                executeWithRetry(jobId, reqBuilder.build(), isStopped).use { response ->
                    if (!response.isSuccessful && response.code != 206) {
                        error("Segment ${idx + 1} failed (HTTP ${response.code}).")
                    }
                    if (seg.byteRange != null && response.code != 206) {
                        error("Server ignored byte-range request for segment ${idx + 1}.")
                    }
                    val body = response.body ?: error("Empty stream segment ${idx + 1}.")
                    var segBytes = 0L
                    body.byteStream().use { input ->
                        val buf = ByteArray(32 * 1024)
                        while (true) {
                            if (isStopped()) throw CancellationException("Stopped.")
                            val n = input.read(buf)
                            if (n < 0) break
                            output.write(buf, 0, n)
                            segBytes += n
                        }
                    }
                    if (seg.byteRange != null && segBytes != seg.byteRange.length) {
                        error("Incomplete byte-range segment ${idx + 1}.")
                    }
                    onSegmentDone(segBytes)
                }
            }
        }
    }

    private fun muxVideoAndAudioToMp4(videoFile: File, audioFile: File, outFile: File) {
        val videoEx = MediaExtractor()
        val audioEx = MediaExtractor()
        val muxer = MediaMuxer(outFile.absolutePath, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
        var muxerStarted = false
        try {
            videoEx.setDataSource(videoFile.absolutePath)
            audioEx.setDataSource(audioFile.absolutePath)

            val vTrackIdx = (0 until videoEx.trackCount).firstOrNull {
                videoEx.getTrackFormat(it).getString(MediaFormat.KEY_MIME)?.startsWith("video/") == true
            } ?: error("Video track missing from stream.")
            val aTrackIdx = (0 until audioEx.trackCount).firstOrNull {
                audioEx.getTrackFormat(it).getString(MediaFormat.KEY_MIME)?.startsWith("audio/") == true
            } ?: error("Audio track missing from stream.")

            videoEx.selectTrack(vTrackIdx)
            audioEx.selectTrack(aTrackIdx)
            val vOutTrack = muxer.addTrack(videoEx.getTrackFormat(vTrackIdx))
            val aOutTrack = muxer.addTrack(audioEx.getTrackFormat(aTrackIdx))
            muxer.start()
            muxerStarted = true

            val buffer = ByteBuffer.allocate(1024 * 1024)
            val info = MediaCodec.BufferInfo()
            copyExtractorTrack(videoEx, muxer, vOutTrack, buffer, info)
            copyExtractorTrack(audioEx, muxer, aOutTrack, buffer, info)
        } finally {
            runCatching { videoEx.release() }
            runCatching { audioEx.release() }
            if (muxerStarted) runCatching { muxer.stop() }
            runCatching { muxer.release() }
        }
    }

    private fun copyExtractorTrack(
        extractor: MediaExtractor,
        muxer: MediaMuxer,
        trackIndex: Int,
        buffer: ByteBuffer,
        info: MediaCodec.BufferInfo,
    ) {
        while (true) {
            buffer.clear()
            val size = extractor.readSampleData(buffer, 0)
            if (size < 0) break
            info.offset = 0
            info.size = size
            info.presentationTimeUs = extractor.sampleTime.coerceAtLeast(0L)
            val sf = extractor.sampleFlags
            info.flags = (if ((sf and MediaExtractor.SAMPLE_FLAG_SYNC) != 0) MediaCodec.BUFFER_FLAG_KEY_FRAME else 0) or
                (if ((sf and MediaExtractor.SAMPLE_FLAG_PARTIAL_FRAME) != 0) MediaCodec.BUFFER_FLAG_PARTIAL_FRAME else 0)
            muxer.writeSampleData(trackIndex, buffer, info)
            extractor.advance()
        }
    }
}
