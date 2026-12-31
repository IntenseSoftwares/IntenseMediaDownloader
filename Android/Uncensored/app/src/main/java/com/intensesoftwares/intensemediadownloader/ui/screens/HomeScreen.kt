package com.intensesoftwares.intensemediadownloader.ui.screens

import android.content.ClipboardManager
import android.content.Context
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.intensesoftwares.intensemediadownloader.ImdApplication
import com.intensesoftwares.intensemediadownloader.R
import com.intensesoftwares.intensemediadownloader.deviceconnect.TransferQueueItem
import com.intensesoftwares.intensemediadownloader.engine.BulkImportParser
import com.intensesoftwares.intensemediadownloader.engine.UrlClassifier
import com.intensesoftwares.intensemediadownloader.model.MediaMode
import com.intensesoftwares.intensemediadownloader.model.RouteKind
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
fun HomeScreen(
    app: ImdApplication,
    sharedUrl: String?,
    onSharedUrlConsumed: () -> Unit,
    onQueued: () -> Unit,
    onSendToDevice: (List<TransferQueueItem>, String) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var inputText by remember { mutableStateOf("") }
    var mode by remember { mutableStateOf(MediaMode.AUDIO) }
    var audioFormat by remember { mutableStateOf(app.prefs.defaultAudioFormat) }
    var videoFormat by remember { mutableStateOf(app.prefs.defaultVideoFormat) }
    var videoQuality by remember { mutableStateOf(app.prefs.defaultVideoQuality) }
    var extractedUrls by remember { mutableStateOf<List<String>>(emptyList()) }
    var statusMessage by remember { mutableStateOf<String?>(null) }
    var isError by remember { mutableStateOf(false) }
    var directQueueing by remember { mutableStateOf(false) }

    LaunchedEffect(sharedUrl) {
        if (!sharedUrl.isNullOrBlank()) {
            inputText = sharedUrl
            extractedUrls = UrlClassifier.extractUrls(sharedUrl)
            onSharedUrlConsumed()
        }
    }

    val bulkFilePicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            val name = context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                ?.use { if (it.moveToFirst()) it.getString(0) else null } ?: "export.txt"
            val res = withContext(Dispatchers.IO) { BulkImportParser.extractFromUri(context, uri, name) }
            res.onSuccess { links ->
                extractedUrls = links
                inputText = links.joinToString("\n")
                isError = false
                statusMessage = "Extracted ${links.size} link(s) from $name."
            }.onFailure {
                isError = true
                statusMessage = it.message ?: "Could not parse export file."
            }
        }
    }

    val detectedLinks = remember(inputText) { UrlClassifier.extractUrls(inputText) }
    val fmt = if (mode == MediaMode.AUDIO) audioFormat else videoFormat

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Text(stringResource(R.string.app_name), style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold)
        Text(
            "YouTube, YouTube Music, Spotify, Instagram, Threads, Facebook, M3U8/HLS, direct links, and Telegram exports.",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )

        OutlinedTextField(
            value = inputText,
            onValueChange = { inputText = it },
            label = { Text("Paste link(s) or text") },
            placeholder = { Text("https://open.spotify.com/... or https://youtube.com/...") },
            minLines = 3,
            maxLines = 6,
            modifier = Modifier.fillMaxWidth(),
        )

        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
            OutlinedButton(
                onClick = {
                    val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                    val clip = cm.primaryClip?.getItemAt(0)?.coerceToText(context)?.toString().orEmpty()
                    if (clip.isNotBlank()) {
                        inputText = clip
                        statusMessage = null
                    }
                },
                modifier = Modifier.weight(1f),
            ) {
                Icon(Icons.Outlined.ContentPaste, contentDescription = null, modifier = Modifier.size(18.dp))
                Spacer(Modifier.width(6.dp))
                Text("Paste")
            }
            OutlinedButton(
                onClick = {
                    bulkFilePicker.launch(arrayOf("application/zip", "text/html", "application/json", "text/plain", "text/csv", "*/*"))
                },
                modifier = Modifier.weight(1f),
            ) {
                Icon(Icons.Outlined.UploadFile, contentDescription = null, modifier = Modifier.size(18.dp))
                Spacer(Modifier.width(6.dp))
                Text("Bulk File")
            }
        }

        // Mode & Format controls
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilterChip(
                selected = mode == MediaMode.AUDIO,
                onClick = { mode = MediaMode.AUDIO },
                label = { Text("Audio") },
                leadingIcon = { Icon(Icons.Outlined.MusicNote, null, Modifier.size(16.dp)) },
            )
            FilterChip(
                selected = mode == MediaMode.VIDEO,
                onClick = { mode = MediaMode.VIDEO },
                label = { Text("Video") },
                leadingIcon = { Icon(Icons.Outlined.Videocam, null, Modifier.size(16.dp)) },
            )
            FilterChip(
                selected = mode == MediaMode.AUTO,
                onClick = { mode = MediaMode.AUTO },
                label = { Text("Auto") },
            )
        }

        if (mode == MediaMode.AUDIO) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                listOf("mp3", "m4a", "opus", "flac", "wav").forEach { f ->
                    FilterChip(selected = audioFormat == f, onClick = { audioFormat = f }, label = { Text(f.uppercase()) })
                }
            }
        } else if (mode == MediaMode.VIDEO) {
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                listOf("mp4", "mkv", "webm").forEach { f ->
                    FilterChip(selected = videoFormat == f, onClick = { videoFormat = f }, label = { Text(f.uppercase()) })
                }
                listOf("best", "1080", "720", "480").forEach { q ->
                    FilterChip(selected = videoQuality == q, onClick = { videoQuality = q }, label = { Text(if (q == "best") "Best" else "${q}p") })
                }
            }
        }

        if (detectedLinks.isNotEmpty()) {
            val grouped = detectedLinks.groupingBy { UrlClassifier.classify(it).label }.eachCount()
            Text(
                "Detected ${detectedLinks.size} link(s): " + grouped.entries.joinToString(", ") { "${it.value} ${it.key}" },
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.primary,
            )
        }

        Row(horizontalArrangement = Arrangement.spacedBy(10.dp), modifier = Modifier.fillMaxWidth()) {
            Button(
                enabled = detectedLinks.isNotEmpty() && !directQueueing,
                onClick = {
                    val valid = detectedLinks.filter { UrlClassifier.classify(it) != RouteKind.UNSUPPORTED }
                    valid.forEach { url ->
                        app.enqueueUrl(url, mode, fmt, if (mode == MediaMode.VIDEO && videoQuality != "best") videoQuality else "320")
                    }
                    isError = false
                    statusMessage = "Queued ${valid.size} item(s)."
                    extractedUrls = emptyList()
                    onQueued()
                },
                modifier = Modifier.weight(1f),
            ) {
                Icon(Icons.Outlined.Download, null, Modifier.size(18.dp))
                Spacer(Modifier.width(6.dp))
                Text("Download (${detectedLinks.size})")
            }

            OutlinedButton(
                enabled = detectedLinks.isNotEmpty() && !directQueueing,
                onClick = {
                    val items = detectedLinks.mapIndexed { idx, u ->
                        TransferQueueItem(
                            itemId = "mob_$idx",
                            url = u,
                            mode = mode.wire,
                            outputFormat = fmt,
                            qualityHint = if (mode == MediaMode.VIDEO) videoQuality else "320",
                            clientCategoryHint = UrlClassifier.classify(u).wire,
                        )
                    }
                    onSendToDevice(items, context.getString(R.string.app_name))
                },
            ) {
                Icon(Icons.Outlined.Devices, null, Modifier.size(18.dp))
                Spacer(Modifier.width(4.dp))
                Text("Send")
            }
        }

        if (mode == MediaMode.AUDIO) {
            val rawLines = remember(inputText) { inputText.lines().map { it.trim() }.filter { it.isNotEmpty() } }
            OutlinedButton(
                enabled = rawLines.isNotEmpty() && !directQueueing,
                onClick = {
                    if (directQueueing) return@OutlinedButton
                    directQueueing = true
                    var queued = 0
                    val errors = mutableListOf<String>()
                    val warnings = mutableListOf<String>()
                    try {
                        for (line in rawLines) {
                            app.enqueueDirectAudioUrl(line, audioFormat, "320")
                                .onSuccess { (_, warning) ->
                                    queued++
                                    if (!warning.isNullOrBlank()) warnings.add(warning)
                                }
                                .onFailure { err ->
                                    val label = if (line.length > 60) "${line.take(57)}…" else line
                                    errors.add("$label: ${err.message ?: "Unsupported URL."}")
                                }
                        }
                        if (queued > 0 && errors.isEmpty()) {
                            isError = false
                            statusMessage = buildString {
                                append("Queued $queued direct audio download(s).")
                                if (warnings.isNotEmpty()) append(" ${warnings.first()}")
                            }
                            extractedUrls = emptyList()
                            onQueued()
                        } else if (queued > 0) {
                            isError = true
                            statusMessage = "Queued $queued direct audio download(s); ${errors.size} failed:\n" + errors.joinToString("\n")
                            extractedUrls = emptyList()
                        } else {
                            isError = true
                            statusMessage = errors.joinToString("\n").ifBlank { "Paste one or more HTTP/HTTPS media URLs first." }
                        }
                    } finally {
                        directQueueing = false
                    }
                },
                modifier = Modifier.fillMaxWidth(),
            ) {
                Icon(Icons.Outlined.Link, contentDescription = null, modifier = Modifier.size(18.dp))
                Spacer(Modifier.width(6.dp))
                Text(if (directQueueing) "Queueing…" else "Direct Download (exact URL, no matching)")
            }
        }

        statusMessage?.let { msg ->
            Surface(
                color = if (isError) MaterialTheme.colorScheme.errorContainer else MaterialTheme.colorScheme.primaryContainer,
                shape = MaterialTheme.shapes.small,
                modifier = Modifier.fillMaxWidth(),
            ) {
                Text(msg, modifier = Modifier.padding(12.dp), style = MaterialTheme.typography.bodySmall)
            }
        }

        if (extractedUrls.isNotEmpty()) {
            Text("Extracted links (${extractedUrls.size})", style = MaterialTheme.typography.titleSmall)
            extractedUrls.take(15).forEach { u ->
                Text(
                    "${UrlClassifier.classify(u).label} · $u",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                )
            }
        }
    }
}
