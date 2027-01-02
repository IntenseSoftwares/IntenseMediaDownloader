package com.intensesoftwares.intensemediadownloader.ui.screens

import android.graphics.BitmapFactory
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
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
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.intensesoftwares.intensemediadownloader.ImdApplication
import com.intensesoftwares.intensemediadownloader.deviceconnect.TransferQueueItem
import com.intensesoftwares.intensemediadownloader.engine.DirectAudioMetadata
import com.intensesoftwares.intensemediadownloader.engine.MediaStorageHelper
import com.intensesoftwares.intensemediadownloader.engine.YtDlpEngine
import com.intensesoftwares.intensemediadownloader.model.DownloadJob
import com.intensesoftwares.intensemediadownloader.model.JobStatus
import com.intensesoftwares.intensemediadownloader.ui.theme.ImdCard
import com.intensesoftwares.intensemediadownloader.ui.theme.LocalIsLiquidGlass
import com.intensesoftwares.intensemediadownloader.ui.theme.imdDialogContainerColor
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.net.HttpURLConnection
import java.net.URL

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun QueueScreen(
    app: ImdApplication,
    jobs: List<DownloadJob>,
    onSendToDevice: (List<TransferQueueItem>, String) -> Unit,
) {
    val context = LocalContext.current
    var tab by remember { mutableIntStateOf(0) }
    var feedbackMsg by remember { mutableStateOf<String?>(null) }
    var folderFallbackJob by remember { mutableStateOf<DownloadJob?>(null) }
    val filtered = remember(jobs, tab) {
        when (tab) {
            0 -> jobs.filter { it.status.isActive || it.status == JobStatus.PAUSED }
            1 -> jobs.filter { it.status == JobStatus.FAILED || it.status == JobStatus.AWAITING_ATTENTION }
            else -> jobs.filter { it.status == JobStatus.COMPLETED || it.status == JobStatus.CANCELLED }
        }
    }

    folderFallbackJob?.let { fj ->
        val folderText = fj.relativePath ?: "Download/IMD"
        AlertDialog(
            containerColor = imdDialogContainerColor(),
            onDismissRequest = { folderFallbackJob = null },
            title = { Text("Saved file location") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(fj.title, fontWeight = FontWeight.Medium)
                    Text("Folder: Internal Storage/$folderText", style = MaterialTheme.typography.bodySmall)
                    Text(
                        "Your device does not have a file manager that opens this folder directly. You can open the file now or browse to Download/IMD in Files.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            },
            confirmButton = {
                if (!fj.outputUri.isNullOrBlank()) {
                    Button(
                        onClick = {
                            MediaStorageHelper.openFile(context, fj.outputUri, fj.mimeType)
                                .onFailure { feedbackMsg = it.message }
                            folderFallbackJob = null
                        },
                    ) { Text("Open File") }
                }
            },
            dismissButton = {
                TextButton(onClick = { folderFallbackJob = null }) { Text("Close") }
            },
        )
    }

    Column(Modifier.fillMaxSize()) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp, vertical = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Text("Downloads", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold)
            Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                if (filtered.isNotEmpty()) {
                    TextButton(
                        onClick = {
                            onSendToDevice(
                                filtered.mapIndexed { i, j ->
                                    TransferQueueItem("q_$i", j.url, j.title, j.mode.wire, j.outputFormat, j.qualityHint)
                                },
                                "Queue",
                            )
                        },
                    ) {
                        Text("Send")
                    }
                }
                if (tab == 2 && filtered.isNotEmpty()) {
                    TextButton(onClick = { app.clearCompleted() }) { Text("Clear") }
                }
            }
        }

        TabRow(
            selectedTabIndex = tab,
            containerColor = if (LocalIsLiquidGlass.current) androidx.compose.ui.graphics.Color.Transparent else MaterialTheme.colorScheme.surface,
        ) {
            Tab(selected = tab == 0, onClick = { tab = 0 }, text = { Text("Active") })
            Tab(selected = tab == 1, onClick = { tab = 1 }, text = { Text("Failed") })
            Tab(selected = tab == 2, onClick = { tab = 2 }, text = { Text("History") })
        }

        feedbackMsg?.let { msg ->
            Surface(
                color = MaterialTheme.colorScheme.secondaryContainer,
                modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
                shape = MaterialTheme.shapes.small,
            ) {
                Row(
                    Modifier.padding(horizontal = 12.dp, vertical = 8.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(msg, style = MaterialTheme.typography.bodySmall, modifier = Modifier.weight(1f))
                    TextButton(onClick = { feedbackMsg = null }) { Text("Dismiss") }
                }
            }
        }

        if (filtered.isEmpty()) {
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
                    ImdCard(Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            Row(
                                Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.spacedBy(10.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                if (job.thumbnailUrl != null || job.directAudio) {
                                    DirectAudioThumbnail(job.id, job.thumbnailUrl)
                                }
                                Text(job.title, style = MaterialTheme.typography.titleSmall, maxLines = 2, modifier = Modifier.weight(1f))
                                AssistChip(onClick = {}, label = { Text(job.status.label) })
                            }
                            Text(
                                "${job.route.label}${if (job.directAudio) " · Direct" else ""} · ${job.outputFormat.uppercase()} · ${job.url}",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                maxLines = 1,
                            )
                            if (job.status == JobStatus.DOWNLOADING || job.status == JobStatus.CONVERTING) {
                                LinearProgressIndicator(
                                    progress = { job.progressPercent / 100f },
                                    modifier = Modifier.fillMaxWidth(),
                                )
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
                                    it,
                                    style = MaterialTheme.typography.labelSmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    maxLines = 2,
                                )
                            }
                            if (job.status == JobStatus.COMPLETED && !job.outputUri.isNullOrBlank()) {
                                FlowRow(
                                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                                    verticalArrangement = Arrangement.spacedBy(4.dp),
                                    modifier = Modifier.fillMaxWidth(),
                                ) {
                                    FilledTonalButton(
                                        onClick = {
                                            MediaStorageHelper.openFile(context, job.outputUri, job.mimeType)
                                                .onFailure { feedbackMsg = it.message ?: "Could not open file." }
                                        },
                                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp),
                                    ) {
                                        Icon(Icons.Outlined.OpenInNew, null, Modifier.size(16.dp))
                                        Spacer(Modifier.width(4.dp))
                                        Text("Open File")
                                    }
                                    OutlinedButton(
                                        onClick = {
                                            MediaStorageHelper.openLocation(context, job.relativePath)
                                                .onFailure { folderFallbackJob = job }
                                        },
                                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp),
                                    ) {
                                        Icon(Icons.Outlined.FolderOpen, null, Modifier.size(16.dp))
                                        Spacer(Modifier.width(4.dp))
                                        Text("Open Location")
                                    }
                                    OutlinedButton(
                                        onClick = {
                                            MediaStorageHelper.shareFile(context, job.outputUri, job.mimeType, job.title)
                                                .onFailure { feedbackMsg = it.message ?: "Could not share file." }
                                        },
                                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp),
                                    ) {
                                        Icon(Icons.Outlined.Share, null, Modifier.size(16.dp))
                                        Spacer(Modifier.width(4.dp))
                                        Text("Share")
                                    }
                                }
                            }
                            Row(horizontalArrangement = Arrangement.End, modifier = Modifier.fillMaxWidth()) {
                                if (job.status.isActive) {
                                    TextButton(onClick = { app.cancelJob(job.id) }) { Text("Cancel") }
                                }
                                if (job.status == JobStatus.FAILED || job.status == JobStatus.PAUSED || job.status == JobStatus.AWAITING_ATTENTION) {
                                    TextButton(onClick = { app.retryJob(job) }) { Text("Retry") }
                                }
                                TextButton(onClick = { app.removeJob(job.id) }) { Text("Remove") }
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
    var bitmap by remember(jobId, thumbnailUrl) { mutableStateOf<ImageBitmap?>(null) }
    LaunchedEffect(jobId, thumbnailUrl) {
        bitmap = withContext(Dispatchers.IO) {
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
