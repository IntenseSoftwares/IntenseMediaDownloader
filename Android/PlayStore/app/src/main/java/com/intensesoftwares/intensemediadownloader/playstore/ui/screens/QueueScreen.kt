package com.intensesoftwares.intensemediadownloader.playstore.ui.screens

import android.graphics.BitmapFactory
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.intensesoftwares.intensemediadownloader.playstore.PlayStoreApp
import com.intensesoftwares.intensemediadownloader.playstore.data.DownloadHistory
import com.intensesoftwares.intensemediadownloader.playstore.data.PlayStoreStorage
import com.intensesoftwares.intensemediadownloader.playstore.data.SavedDownloadFile
import com.intensesoftwares.intensemediadownloader.playstore.deviceconnect.TransferQueueItem
import com.intensesoftwares.intensemediadownloader.playstore.engine.DirectAudioMetadata
import com.intensesoftwares.intensemediadownloader.playstore.engine.YtDlpEngine
import com.intensesoftwares.intensemediadownloader.playstore.model.DownloadJob
import com.intensesoftwares.intensemediadownloader.playstore.model.JobStatus
import com.intensesoftwares.intensemediadownloader.playstore.ui.theme.GlassCard
import com.intensesoftwares.intensemediadownloader.playstore.ui.theme.LocalPlayStoreLiquidGlass
import com.intensesoftwares.intensemediadownloader.playstore.ui.theme.playStoreDialogColor
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.net.HttpURLConnection
import java.net.URL

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun QueueScreen(
    app: PlayStoreApp,
    jobs: List<DownloadJob>,
    onSendToDevice: (List<TransferQueueItem>, String) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var tab by remember { mutableIntStateOf(0) }
    var feedback by remember { mutableStateOf<String?>(null) }
    var legacyFiles by remember { mutableStateOf<List<SavedDownloadFile>>(emptyList()) }
    var selectedLegacy by remember { mutableStateOf<SavedDownloadFile?>(null) }
    var deleteJobConfirm by remember { mutableStateOf<DownloadJob?>(null) }
    var deleteLegacyConfirm by remember { mutableStateOf<SavedDownloadFile?>(null) }
    var folderFallbackJob by remember { mutableStateOf<DownloadJob?>(null) }

    fun refreshLegacy() {
        scope.launch {
            legacyFiles = withContext(Dispatchers.IO) { DownloadHistory.listSavedFiles(context) }
        }
    }

    LaunchedEffect(tab, jobs.size) {
        if (tab == 2) refreshLegacy()
    }

    val filtered = remember(jobs, tab) {
        when (tab) {
            0 -> jobs.filter { it.status.isActive || it.status == JobStatus.PAUSED }
            1 -> jobs.filter { it.status == JobStatus.FAILED || it.status == JobStatus.AWAITING_ATTENTION }
            else -> jobs.filter { it.status == JobStatus.COMPLETED || it.status == JobStatus.CANCELLED }
        }
    }

    folderFallbackJob?.let { fj ->
        AlertDialog(
            containerColor = playStoreDialogColor(),
            onDismissRequest = { folderFallbackJob = null },
            title = { Text("Save location") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(fj.title, fontWeight = FontWeight.Medium)
                    Text(fj.outputPath ?: fj.relativePath.orEmpty(), style = MaterialTheme.typography.bodySmall)
                }
            },
            confirmButton = {
                if (!fj.outputUri.isNullOrBlank()) {
                    Button(onClick = {
                        PlayStoreStorage.openFile(context, fj.outputUri, fj.mimeType).onFailure { feedback = it.message }
                        folderFallbackJob = null
                    }) { Text("Open") }
                }
            },
            dismissButton = { TextButton(onClick = { folderFallbackJob = null }) { Text("Close") } },
        )
    }

    deleteJobConfirm?.let { job ->
        AlertDialog(
            containerColor = playStoreDialogColor(),
            onDismissRequest = { deleteJobConfirm = null },
            title = { Text("Delete download?") },
            text = { Text("Remove \"${job.title}\" from history and delete the saved file?") },
            confirmButton = {
                Button(
                    colors = ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.error),
                    onClick = {
                        app.removeJob(job.id, deleteSavedFile = true)
                        deleteJobConfirm = null
                        refreshLegacy()
                    },
                ) { Text("Delete") }
            },
            dismissButton = { TextButton(onClick = { deleteJobConfirm = null }) { Text("Cancel") } },
        )
    }

    selectedLegacy?.let { item ->
        AlertDialog(
            containerColor = playStoreDialogColor(),
            onDismissRequest = { selectedLegacy = null },
            title = { Text(item.name, maxLines = 2, overflow = TextOverflow.Ellipsis) },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text("Size: ${DownloadHistory.formatSize(item.sizeBytes)}", style = MaterialTheme.typography.bodySmall)
                    Text("Type: ${item.mimeType}", style = MaterialTheme.typography.bodySmall)
                    Text("Saved: ${DownloadHistory.formatTimestamp(item.lastModifiedMs)}", style = MaterialTheme.typography.bodySmall)
                    Text("Location: ${item.locationLabel}", style = MaterialTheme.typography.bodySmall)
                    Spacer(Modifier.height(4.dp))
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                        FilledTonalButton(
                            onClick = { DownloadHistory.openFile(context, item).onFailure { feedback = it.message } },
                            modifier = Modifier.weight(1f),
                        ) { Text("Open") }
                        OutlinedButton(
                            onClick = { DownloadHistory.shareFile(context, item).onFailure { feedback = it.message } },
                            modifier = Modifier.weight(1f),
                        ) { Text("Share") }
                    }
                }
            },
            confirmButton = { TextButton(onClick = { selectedLegacy = null }) { Text("Close") } },
            dismissButton = {
                TextButton(onClick = {
                    selectedLegacy = null
                    deleteLegacyConfirm = item
                }) { Text("Delete", color = MaterialTheme.colorScheme.error) }
            },
        )
    }

    deleteLegacyConfirm?.let { item ->
        AlertDialog(
            containerColor = playStoreDialogColor(),
            onDismissRequest = { deleteLegacyConfirm = null },
            title = { Text("Delete saved file?") },
            text = { Text("Remove \"${item.name}\" from storage? This cannot be undone.") },
            confirmButton = {
                Button(
                    colors = ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.error),
                    onClick = {
                        feedback = if (item.file.delete()) "Deleted ${item.name}." else "Could not delete ${item.name}."
                        deleteLegacyConfirm = null
                        refreshLegacy()
                    },
                ) { Text("Delete") }
            },
            dismissButton = { TextButton(onClick = { deleteLegacyConfirm = null }) { Text("Cancel") } },
        )
    }

    Column(Modifier.fillMaxSize()) {
        Row(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Text("Downloads", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold)
            Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                if (filtered.isNotEmpty()) {
                    TextButton(
                        onClick = {
                            onSendToDevice(
                                filtered.mapIndexed { idx, j ->
                                    TransferQueueItem("q_$idx", j.url, j.title, j.mode.wire, j.outputFormat, j.qualityHint)
                                },
                                "Queue",
                            )
                        },
                    ) { Text("Send") }
                }
                if (tab == 2 && filtered.isNotEmpty()) {
                    TextButton(onClick = { app.clearHistory() }) { Text("Clear") }
                }
            }
        }

        PrimaryTabRow(
            selectedTabIndex = tab,
            containerColor = if (LocalPlayStoreLiquidGlass.current) Color.Transparent else MaterialTheme.colorScheme.surface,
        ) {
            Tab(selected = tab == 0, onClick = { tab = 0 }, text = { Text("Queue") })
            Tab(selected = tab == 1, onClick = { tab = 1 }, text = { Text("Failed") })
            Tab(selected = tab == 2, onClick = { tab = 2 }, text = { Text("History") })
        }

        feedback?.let { msg ->
            Surface(
                color = MaterialTheme.colorScheme.secondaryContainer,
                shape = MaterialTheme.shapes.small,
                modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
            ) {
                Row(
                    Modifier.padding(horizontal = 12.dp, vertical = 8.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(msg, style = MaterialTheme.typography.bodySmall, modifier = Modifier.weight(1f))
                    TextButton(onClick = { feedback = null }) { Text("OK") }
                }
            }
        }

        // Track filenames already displayed via DB jobs so we don't duplicate them in legacy file listing.
        val jobFileNames = remember(filtered) { filtered.mapNotNull { it.outputPath?.substringAfterLast('/') }.toSet() }
        val extraFiles = remember(legacyFiles, jobFileNames, tab) {
            if (tab == 2) legacyFiles.filterNot { it.name in jobFileNames } else emptyList()
        }

        if (filtered.isEmpty() && extraFiles.isEmpty()) {
            Box(Modifier.fillMaxSize().padding(32.dp), contentAlignment = Alignment.Center) {
                Text(
                    when (tab) {
                        0 -> "No active downloads."
                        1 -> "No failed downloads."
                        else -> "No completed downloads yet."
                    },
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        } else {
            LazyColumn(
                contentPadding = PaddingValues(16.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                items(filtered, key = { it.id }) { job ->
                    GlassCard(Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            Row(
                                Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.spacedBy(10.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                if (job.thumbnailUrl != null || job.directAudio) {
                                    DirectAudioThumbnail(job.id, job.thumbnailUrl)
                                }
                                Text(job.title, style = MaterialTheme.typography.titleSmall, maxLines = 2, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                                AssistChip(onClick = {}, label = { Text(job.status.label) })
                            }
                            Text(
                                "${job.route.label}${if (job.directAudio) " · Direct" else ""} · ${job.outputFormat.uppercase()} · ${job.url}",
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            if (job.status == JobStatus.DOWNLOADING || job.status == JobStatus.PREPARING ||
                                job.status == JobStatus.RESOLVING || job.status == JobStatus.CONVERTING
                            ) {
                                if (job.progressPercent >= 0) {
                                    LinearProgressIndicator(
                                        progress = { job.progressPercent / 100f },
                                        modifier = Modifier.fillMaxWidth().clip(RoundedCornerShape(4.dp)),
                                    )
                                } else {
                                    LinearProgressIndicator(modifier = Modifier.fillMaxWidth().clip(RoundedCornerShape(4.dp)))
                                }
                                val detail = buildString {
                                    if (job.progressPercent >= 0) append("${job.progressPercent}%")
                                    if (job.bytesDownloaded > 0L) {
                                        if (isNotEmpty()) append(" · ")
                                        append(DownloadHistory.formatSize(job.bytesDownloaded))
                                        if (job.totalBytes > 0L) append(" / ${DownloadHistory.formatSize(job.totalBytes)}")
                                    }
                                    if (job.speedBps > 0L) append(" · ${DownloadHistory.formatSpeed(job.speedBps)}")
                                }
                                if (detail.isNotBlank()) {
                                    Text(detail, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                }
                            }
                            job.metadataWarning?.takeIf { it.isNotBlank() }?.let {
                                Text(it, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.tertiary)
                            }
                            job.artworkWarning?.takeIf { it.isNotBlank() }?.let {
                                Text(it, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.tertiary)
                            }
                            job.errorMessage?.let {
                                Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                            }
                            job.outputPath?.let {
                                Text(
                                    it + if (job.totalBytes > 0L) " · ${DownloadHistory.formatSize(job.totalBytes)}" else "",
                                    style = MaterialTheme.typography.labelSmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    maxLines = 2,
                                )
                            }
                            if (job.status == JobStatus.COMPLETED && !job.outputUri.isNullOrBlank()) {
                                FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                    FilledTonalButton(
                                        onClick = { PlayStoreStorage.openFile(context, job.outputUri, job.mimeType).onFailure { feedback = it.message } },
                                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp),
                                    ) {
                                        Icon(Icons.Outlined.OpenInNew, null, Modifier.size(16.dp))
                                        Spacer(Modifier.width(4.dp))
                                        Text("Open")
                                    }
                                    OutlinedButton(
                                        onClick = { PlayStoreStorage.openLocation(context, job.relativePath).onFailure { folderFallbackJob = job } },
                                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp),
                                    ) {
                                        Icon(Icons.Outlined.FolderOpen, null, Modifier.size(16.dp))
                                        Spacer(Modifier.width(4.dp))
                                        Text("Location")
                                    }
                                    OutlinedButton(
                                        onClick = { PlayStoreStorage.shareFile(context, job.outputUri, job.mimeType, job.title).onFailure { feedback = it.message } },
                                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp),
                                    ) {
                                        Icon(Icons.Outlined.Share, null, Modifier.size(16.dp))
                                        Spacer(Modifier.width(4.dp))
                                        Text("Share")
                                    }
                                }
                            }
                            Row(horizontalArrangement = Arrangement.End, modifier = Modifier.fillMaxWidth()) {
                                if (job.status == JobStatus.DOWNLOADING || job.status == JobStatus.PREPARING || job.status == JobStatus.RESOLVING) {
                                    TextButton(onClick = { app.pauseJob(job.id) }) { Text("Pause") }
                                }
                                if (job.status.isActive) {
                                    TextButton(onClick = { app.cancelJob(job.id) }) { Text("Cancel") }
                                }
                                if (job.status == JobStatus.PAUSED) {
                                    TextButton(onClick = { app.resumeOrRetryJob(job.id) }) { Text("Resume") }
                                    TextButton(onClick = { app.cancelJob(job.id) }) { Text("Cancel") }
                                }
                                if (job.status == JobStatus.FAILED || job.status == JobStatus.AWAITING_ATTENTION) {
                                    TextButton(onClick = { app.resumeOrRetryJob(job.id) }) { Text("Retry") }
                                }
                                if (job.status == JobStatus.COMPLETED && !job.outputUri.isNullOrBlank()) {
                                    TextButton(onClick = { deleteJobConfirm = job }) { Text("Delete", color = MaterialTheme.colorScheme.error) }
                                } else {
                                    TextButton(onClick = { app.removeJob(job.id) }) { Text("Remove") }
                                }
                            }
                        }
                    }
                }

                if (extraFiles.isNotEmpty()) {
                    item {
                        Text(
                            "Saved files in app storage (${extraFiles.size})",
                            style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.padding(top = 6.dp),
                        )
                    }
                    items(extraFiles, key = { "file:${it.file.absolutePath}" }) { item ->
                        GlassCard(Modifier.fillMaxWidth().clickable { selectedLegacy = item }) {
                            Row(
                                Modifier.padding(14.dp).fillMaxWidth(),
                                horizontalArrangement = Arrangement.spacedBy(12.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Icon(Icons.Outlined.InsertDriveFile, contentDescription = null, tint = MaterialTheme.colorScheme.primary)
                                Column(Modifier.weight(1f)) {
                                    Text(item.name, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                    Text(
                                        "${DownloadHistory.formatSize(item.sizeBytes)} · ${DownloadHistory.formatTimestamp(item.lastModifiedMs)}",
                                        style = MaterialTheme.typography.bodySmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    )
                                }
                                Icon(Icons.Outlined.ChevronRight, contentDescription = "Details")
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun DirectAudioThumbnail(jobId: String, thumbnailUrl: String?) {
    val context = LocalContext.current
    val bitmap by produceState<ImageBitmap?>(initialValue = null, jobId, thumbnailUrl) {
        value = withContext(Dispatchers.IO) {
            val cached = YtDlpEngine.cachedThumbnailFile(context, jobId)
            if (cached.isFile && cached.length() > 128L) {
                val bmp = runCatching { BitmapFactory.decodeFile(cached.absolutePath) }.getOrNull()
                if (bmp != null) return@withContext bmp.asImageBitmap()
            }
            val urlStr = thumbnailUrl?.takeIf { DirectAudioMetadata.isValidThumbnailHttpUrl(it) } ?: return@withContext null
            val host = runCatching { java.net.URI(urlStr).host }.getOrNull() ?: return@withContext null
            if (!DirectAudioMetadata.isPublicAddress(host)) return@withContext null
            runCatching {
                val conn = (URL(urlStr).openConnection() as HttpURLConnection).apply {
                    connectTimeout = 8000
                    readTimeout = 10000
                    instanceFollowRedirects = true
                    setRequestProperty("Accept", "image/*")
                }
                try {
                    if (conn.responseCode !in 200..299) return@runCatching null
                    val bytes = conn.inputStream.use { it.readBytes() }
                    if (!DirectAudioMetadata.looksLikeRasterImage(bytes, conn.contentType)) return@runCatching null
                    cached.parentFile?.mkdirs()
                    runCatching { cached.writeBytes(bytes) }
                    BitmapFactory.decodeByteArray(bytes, 0, bytes.size)?.asImageBitmap()
                } finally {
                    conn.disconnect()
                }
            }.getOrNull()
        }
    }
    val img = bitmap
    if (img != null) {
        Image(
            bitmap = img,
            contentDescription = "Source thumbnail",
            contentScale = ContentScale.Crop,
            modifier = Modifier
                .size(width = 64.dp, height = 38.dp)
                .clip(RoundedCornerShape(6.dp)),
        )
    } else {
        Box(
            contentAlignment = Alignment.Center,
            modifier = Modifier
                .size(width = 48.dp, height = 38.dp)
                .clip(RoundedCornerShape(6.dp))
                .background(MaterialTheme.colorScheme.surfaceVariant),
        ) {
            Icon(
                Icons.Outlined.MusicNote,
                contentDescription = null,
                modifier = Modifier.size(18.dp),
                tint = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}
