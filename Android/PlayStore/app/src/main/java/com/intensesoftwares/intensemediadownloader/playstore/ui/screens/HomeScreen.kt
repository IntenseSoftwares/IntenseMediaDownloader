package com.intensesoftwares.intensemediadownloader.playstore.ui.screens

import android.content.ClipboardManager
import android.content.Context
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.intensesoftwares.intensemediadownloader.playstore.PlayStoreApp
import com.intensesoftwares.intensemediadownloader.playstore.data.DownloadHistory
import com.intensesoftwares.intensemediadownloader.playstore.data.PlayStoreStorage
import com.intensesoftwares.intensemediadownloader.playstore.deviceconnect.PairedDeviceView
import com.intensesoftwares.intensemediadownloader.playstore.deviceconnect.TransferQueueItem
import com.intensesoftwares.intensemediadownloader.playstore.engine.BulkImportParser
import com.intensesoftwares.intensemediadownloader.playstore.engine.DirectPreview
import com.intensesoftwares.intensemediadownloader.playstore.engine.DirectVariantOption
import com.intensesoftwares.intensemediadownloader.playstore.engine.LinkClassifier
import com.intensesoftwares.intensemediadownloader.playstore.engine.LocalSupportStatus
import com.intensesoftwares.intensemediadownloader.playstore.model.DownloadJob
import com.intensesoftwares.intensemediadownloader.playstore.model.JobStatus
import com.intensesoftwares.intensemediadownloader.playstore.ui.theme.GlassCard
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Minimal universal one-input home screen:
 * - One prominent input field ("Paste or enter a link")
 * - One primary "Download" action
 * - Automatic link validation, media-type detection, and internal route selection
 * - Zero provider names, logos, source-specific tabs, or website lists.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun HomeScreen(
    app: PlayStoreApp,
    jobs: List<DownloadJob>,
    pairedDevices: List<PairedDeviceView>,
    incomingUrl: String?,
    onConsumed: () -> Unit,
    onOpenDownloads: () -> Unit,
    onSendToDevice: (List<TransferQueueItem>, String) -> Unit,
) {
    val context = LocalContext.current
    val focusManager = LocalFocusManager.current
    val scope = rememberCoroutineScope()

    var linkText by remember { mutableStateOf("") }
    var preparing by remember { mutableStateOf(false) }
    var pendingPreview by remember { mutableStateOf<DirectPreview?>(null) }
    var selectedVariant by remember { mutableStateOf<DirectVariantOption?>(null) }
    var unsupportedMessage by remember { mutableStateOf<String?>(null) }
    var unsupportedUrls by remember { mutableStateOf<List<String>>(emptyList()) }
    var statusMessage by remember { mutableStateOf<String?>(null) }
    var statusIsError by remember { mutableStateOf(false) }
    var lastStartedJobId by remember { mutableStateOf<String?>(null) }

    val extractedUrls = remember(linkText) { LinkClassifier.extractUrls(linkText) }
    val singleAnalysis = remember(linkText, extractedUrls) {
        if (extractedUrls.size == 1 && !linkText.trim().contains('\n')) {
            LinkClassifier.analyze(extractedUrls.first())
        } else if (linkText.isNotBlank() && extractedUrls.isEmpty()) {
            LinkClassifier.analyze(linkText)
        } else {
            null
        }
    }
    val batchSummary = remember(extractedUrls) {
        if (extractedUrls.size > 1) {
            var compatible = 0
            var unsupported = 0
            for (u in extractedUrls) {
                when (LinkClassifier.analyze(u).status) {
                    LocalSupportStatus.DIRECT_FILE, LocalSupportStatus.OPEN_HLS_STREAM -> compatible++
                    else -> unsupported++
                }
            }
            compatible to unsupported
        } else {
            null
        }
    }

    LaunchedEffect(incomingUrl) {
        if (!incomingUrl.isNullOrBlank()) {
            linkText = incomingUrl.trim()
            pendingPreview = null
            selectedVariant = null
            unsupportedMessage = null
            unsupportedUrls = emptyList()
            statusMessage = null
            onConsumed()
        }
    }

    val bulkFilePicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            val name = context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                ?.use { if (it.moveToFirst()) it.getString(0) else null } ?: "links.txt"
            val res = withContext(Dispatchers.IO) { BulkImportParser.extractFromUri(context, uri, name) }
            res.onSuccess { links ->
                pendingPreview = null
                selectedVariant = null
                unsupportedMessage = null
                if (links.isEmpty()) {
                    statusIsError = true
                    statusMessage = "No links found in $name."
                } else {
                    linkText = links.joinToString("\n")
                    statusIsError = false
                    statusMessage = "Imported ${links.size} link(s) from $name."
                }
            }.onFailure {
                statusIsError = true
                statusMessage = it.message ?: "Could not read selected file."
            }
        }
    }

    fun startPrimaryDownload() {
        focusManager.clearFocus()
        statusMessage = null
        statusIsError = false
        unsupportedMessage = null
        unsupportedUrls = emptyList()

        // If user already chose a stream quality variant, start immediately.
        val existingPreview = pendingPreview
        if (existingPreview != null && selectedVariant != null && !existingPreview.isDrmHls) {
            if (app.prefs.skipDuplicateUrls && app.hasActiveDuplicate(existingPreview.url)) {
                statusIsError = false
                statusMessage = "This link is already in the download queue."
                return
            }
            val job = app.enqueueUrl(
                rawUrl = existingPreview.url,
                titleOverride = existingPreview.fileName,
                selectedVariantUrl = selectedVariant?.url,
                qualityHint = selectedVariant?.label.orEmpty(),
            )
            if (job != null) {
                lastStartedJobId = job.id
                pendingPreview = null
                selectedVariant = null
                linkText = ""
                statusIsError = false
                statusMessage = "Preparing download…"
            }
            return
        }

        val candidates = if (extractedUrls.isNotEmpty()) extractedUrls else listOf(linkText.trim()).filter { it.isNotEmpty() }
        if (candidates.isEmpty()) {
            statusIsError = true
            statusMessage = "Paste or enter a link first."
            return
        }

        if (candidates.size > 1) {
            var queued = 0
            var skippedDupes = 0
            var skippedUnsupported = 0
            val rejected = mutableListOf<String>()
            for (u in candidates) {
                val res = LinkClassifier.analyze(u)
                if (res.status == LocalSupportStatus.DIRECT_FILE || res.status == LocalSupportStatus.OPEN_HLS_STREAM) {
                    if (app.prefs.skipDuplicateUrls && app.hasActiveDuplicate(res.url)) {
                        skippedDupes++
                    } else {
                        val j = app.enqueueUrl(res.url)
                        if (j != null) {
                            lastStartedJobId = j.id
                            queued++
                        }
                    }
                } else {
                    skippedUnsupported++
                    rejected += res.url
                }
            }
            if (queued > 0) {
                linkText = ""
                statusIsError = false
                statusMessage = buildString {
                    append("Queued $queued item(s).")
                    if (skippedDupes > 0) append(" Skipped $skippedDupes duplicate(s).")
                    if (skippedUnsupported > 0) append(" Skipped $skippedUnsupported unsupported link(s).")
                }
            } else {
                statusIsError = true
                statusMessage = buildString {
                    if (skippedUnsupported > 0) append("No supported links found ($skippedUnsupported unsupported).")
                    else append("All compatible links are already in the queue.")
                }
            }
            if (rejected.isNotEmpty()) {
                unsupportedUrls = rejected
                unsupportedMessage = "$skippedUnsupported link(s) could not be downloaded directly on this device."
            }
            return
        }

        // Single-link automatic inspect + route + start
        val url = candidates.first()
        val analysis = LinkClassifier.analyze(url)
        when (analysis.status) {
            LocalSupportStatus.UNSUPPORTED -> {
                unsupportedMessage = analysis.explanation
                unsupportedUrls = emptyList()
                statusIsError = true
                statusMessage = "Unsupported link"
            }
            LocalSupportStatus.SEND_TO_WINDOWS_ONLY -> {
                unsupportedMessage = analysis.explanation
                unsupportedUrls = listOf(analysis.url)
                statusIsError = true
                statusMessage = "Unsupported link"
            }
            LocalSupportStatus.DIRECT_FILE, LocalSupportStatus.OPEN_HLS_STREAM -> {
                if (app.prefs.skipDuplicateUrls && app.hasActiveDuplicate(analysis.url)) {
                    statusIsError = false
                    statusMessage = "This link is already in the download queue."
                    return
                }
                scope.launch {
                    preparing = true
                    val previewRes = withContext(Dispatchers.IO) { app.engine.inspect(analysis.url) }
                    preparing = false
                    previewRes.onSuccess { prev ->
                        if (prev.isDrmHls) {
                            unsupportedMessage = "Encrypted or DRM-protected streams are not supported."
                            unsupportedUrls = emptyList()
                            statusIsError = true
                            statusMessage = "Unsupported link"
                        } else if (prev.variants.size > 1) {
                            // Present only genuinely necessary choice: quality variant for multi-bitrate streams.
                            pendingPreview = prev
                            selectedVariant = prev.variants.first()
                            statusIsError = false
                            statusMessage = "Select a file format option, then tap Download."
                        } else {
                            val job = app.enqueueUrl(
                                rawUrl = prev.url,
                                titleOverride = prev.fileName,
                            )
                            if (job != null) {
                                lastStartedJobId = job.id
                                pendingPreview = null
                                selectedVariant = null
                                linkText = ""
                                statusIsError = false
                                statusMessage = "Download started."
                            }
                        }
                    }.onFailure { err ->
                        statusIsError = true
                        statusMessage = err.message ?: "Could not check this link."
                    }
                }
            }
        }
    }

    val latestJob = remember(jobs, lastStartedJobId) {
        lastStartedJobId?.let { id -> jobs.firstOrNull { it.id == id } }
            ?: jobs.firstOrNull { it.status.isActive }
            ?: jobs.firstOrNull()
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .imePadding()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp, vertical = 20.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Box(
                modifier = Modifier
                    .size(44.dp)
                    .clip(RoundedCornerShape(14.dp))
                    .background(MaterialTheme.colorScheme.primaryContainer),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    Icons.Outlined.Download,
                    contentDescription = null,
                    tint = MaterialTheme.colorScheme.primary,
                    modifier = Modifier.size(24.dp),
                )
            }
            Column(Modifier.weight(1f)) {
                Text(
                    "Intense Media Downloader",
                    style = MaterialTheme.typography.titleLarge,
                    fontWeight = FontWeight.SemiBold,
                )
                Text(
                    "Media Downloader",
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }

        GlassCard(Modifier.fillMaxWidth()) {
            Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                OutlinedTextField(
                    value = linkText,
                    onValueChange = {
                        linkText = it
                        pendingPreview = null
                        selectedVariant = null
                        unsupportedMessage = null
                        unsupportedUrls = emptyList()
                        statusMessage = null
                    },
                    placeholder = { Text("Paste or enter a link") },
                    minLines = 1,
                    maxLines = 4,
                    singleLine = false,
                    keyboardOptions = KeyboardOptions(
                        keyboardType = KeyboardType.Uri,
                        imeAction = ImeAction.Done,
                    ),
                    keyboardActions = KeyboardActions(onDone = { startPrimaryDownload() }),
                    modifier = Modifier
                        .fillMaxWidth()
                        .semantics { contentDescription = "Paste or enter a link" },
                    trailingIcon = {
                        if (linkText.isNotEmpty()) {
                            IconButton(onClick = {
                                linkText = ""
                                pendingPreview = null
                                selectedVariant = null
                                unsupportedMessage = null
                                unsupportedUrls = emptyList()
                                statusMessage = null
                            }) {
                                Icon(Icons.Outlined.Clear, contentDescription = "Clear link")
                            }
                        }
                    },
                )

                // Compact live validation / detection readout
                if (singleAnalysis != null && linkText.isNotBlank()) {
                    val tone = when (singleAnalysis.status) {
                        LocalSupportStatus.DIRECT_FILE, LocalSupportStatus.OPEN_HLS_STREAM -> MaterialTheme.colorScheme.primary
                        else -> MaterialTheme.colorScheme.error
                    }
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        Icon(
                            imageVector = when (singleAnalysis.status) {
                                LocalSupportStatus.DIRECT_FILE -> Icons.Outlined.CheckCircle
                                LocalSupportStatus.OPEN_HLS_STREAM -> Icons.Outlined.Stream
                                else -> Icons.Outlined.ErrorOutline
                            },
                            contentDescription = null,
                            tint = tone,
                            modifier = Modifier.size(16.dp),
                        )
                        Text(
                            singleAnalysis.label,
                            style = MaterialTheme.typography.labelMedium,
                            color = tone,
                        )
                    }
                } else if (batchSummary != null) {
                    val (compatible, unsupported) = batchSummary
                    Text(
                        buildString {
                            append("${extractedUrls.size} links detected")
                            append(" · $compatible ready")
                            if (unsupported > 0) append(" · $unsupported unsupported")
                        },
                        style = MaterialTheme.typography.labelMedium,
                        color = if (compatible > 0) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.error,
                    )
                }

                // Primary action button
                Button(
                    enabled = linkText.isNotBlank() && !preparing,
                    onClick = { startPrimaryDownload() },
                    modifier = Modifier.fillMaxWidth().height(50.dp),
                ) {
                    if (preparing) {
                        CircularProgressIndicator(
                            modifier = Modifier.size(18.dp),
                            strokeWidth = 2.dp,
                            color = MaterialTheme.colorScheme.onPrimary,
                        )
                        Spacer(Modifier.width(8.dp))
                        Text("Preparing")
                    } else {
                        Icon(Icons.Outlined.Download, contentDescription = null, modifier = Modifier.size(20.dp))
                        Spacer(Modifier.width(8.dp))
                        Text(if (extractedUrls.size > 1) "Download (${extractedUrls.size})" else "Download")
                    }
                }

                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                    OutlinedButton(
                        onClick = {
                            val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                            cm.primaryClip?.getItemAt(0)?.coerceToText(context)?.toString()?.let { clip ->
                                val cleaned = clip.trim()
                                if (cleaned.isNotEmpty()) {
                                    linkText = cleaned
                                    pendingPreview = null
                                    selectedVariant = null
                                    unsupportedMessage = null
                                    unsupportedUrls = emptyList()
                                    statusMessage = null
                                }
                            }
                        },
                        modifier = Modifier.weight(1f),
                    ) {
                        Icon(Icons.Outlined.ContentPaste, null, Modifier.size(16.dp))
                        Spacer(Modifier.width(6.dp))
                        Text("Paste")
                    }
                    OutlinedButton(
                        onClick = {
                            bulkFilePicker.launch(
                                arrayOf("text/plain", "text/csv", "text/html", "application/json", "application/zip", "*/*"),
                            )
                        },
                        modifier = Modifier.weight(1f),
                    ) {
                        Icon(Icons.Outlined.UploadFile, null, Modifier.size(16.dp))
                        Spacer(Modifier.width(6.dp))
                        Text("Import file")
                    }
                }
            }
        }

        // Optional quality selector — shown ONLY when a multi-variant compatible stream requires a choice.
        pendingPreview?.let { prev ->
            if (prev.variants.size > 1 && !prev.isDrmHls) {
                GlassCard(Modifier.fillMaxWidth()) {
                    Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text("File format", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                        Text(
                            prev.fileName,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            prev.variants.forEach { opt ->
                                FilterChip(
                                    selected = selectedVariant?.url == opt.url,
                                    onClick = { selectedVariant = opt },
                                    label = { Text(opt.label) },
                                )
                            }
                        }
                    }
                }
            }
        }

        // Honest unsupported link message + optional paired device action (only when a device is paired)
        unsupportedMessage?.let { msg ->
            GlassCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Icon(Icons.Outlined.ErrorOutline, contentDescription = null, tint = MaterialTheme.colorScheme.error)
                        Text("Unsupported link", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold, color = MaterialTheme.colorScheme.error)
                    }
                    Text(msg, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    if (pairedDevices.isNotEmpty() && unsupportedUrls.isNotEmpty()) {
                        OutlinedButton(
                            onClick = {
                                val items = unsupportedUrls.mapIndexed { idx, u ->
                                    TransferQueueItem(itemId = "ps_$idx", url = u, mode = "auto")
                                }
                                onSendToDevice(items, "Media Downloader")
                            },
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            Icon(Icons.Outlined.Devices, null, Modifier.size(16.dp))
                            Spacer(Modifier.width(6.dp))
                            Text("Send to paired device")
                        }
                    }
                }
            }
        }

        statusMessage?.let { msg ->
            if (msg != "Unsupported link") {
                Surface(
                    color = if (statusIsError) MaterialTheme.colorScheme.errorContainer else MaterialTheme.colorScheme.primaryContainer,
                    shape = MaterialTheme.shapes.small,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text(
                        msg,
                        modifier = Modifier.padding(12.dp),
                        style = MaterialTheme.typography.bodySmall,
                        color = if (statusIsError) MaterialTheme.colorScheme.onErrorContainer else MaterialTheme.colorScheme.onPrimaryContainer,
                    )
                }
            }
        }

        // Live active / most recent download status card
        latestJob?.let { job ->
            GlassCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(
                            job.status.label,
                            style = MaterialTheme.typography.labelMedium,
                            fontWeight = FontWeight.SemiBold,
                            color = when (job.status) {
                                JobStatus.COMPLETED -> MaterialTheme.colorScheme.primary
                                JobStatus.FAILED -> MaterialTheme.colorScheme.error
                                else -> MaterialTheme.colorScheme.onSurface
                            },
                        )
                        TextButton(onClick = onOpenDownloads, contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp)) {
                            Text("Downloads")
                        }
                    }
                    Text(job.title, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    if (job.status == JobStatus.DOWNLOADING || job.status == JobStatus.PREPARING) {
                        if (job.progressPercent >= 0) {
                            LinearProgressIndicator(
                                progress = { job.progressPercent / 100f },
                                modifier = Modifier.fillMaxWidth().clip(RoundedCornerShape(4.dp)),
                            )
                        } else {
                            LinearProgressIndicator(
                                modifier = Modifier.fillMaxWidth().clip(RoundedCornerShape(4.dp)),
                            )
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
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            OutlinedButton(onClick = { app.pauseJob(job.id) }, modifier = Modifier.weight(1f)) {
                                Icon(Icons.Outlined.Pause, null, Modifier.size(16.dp))
                                Spacer(Modifier.width(4.dp))
                                Text("Pause")
                            }
                            OutlinedButton(onClick = { app.cancelJob(job.id) }, modifier = Modifier.weight(1f)) {
                                Icon(Icons.Outlined.Close, null, Modifier.size(16.dp))
                                Spacer(Modifier.width(4.dp))
                                Text("Cancel")
                            }
                        }
                    } else if (job.status == JobStatus.PAUSED) {
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            Button(onClick = { app.resumeOrRetryJob(job.id) }, modifier = Modifier.weight(1f)) {
                                Text("Resume")
                            }
                            OutlinedButton(onClick = { app.cancelJob(job.id) }, modifier = Modifier.weight(1f)) {
                                Text("Cancel")
                            }
                        }
                    } else if (job.status == JobStatus.COMPLETED && !job.outputUri.isNullOrBlank()) {
                        job.outputPath?.let {
                            Text(it, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            FilledTonalButton(
                                onClick = {
                                    PlayStoreStorage.openFile(context, job.outputUri, job.mimeType)
                                        .onFailure { statusIsError = true; statusMessage = it.message }
                                },
                                modifier = Modifier.weight(1f),
                            ) {
                                Icon(Icons.Outlined.OpenInNew, null, Modifier.size(16.dp))
                                Spacer(Modifier.width(4.dp))
                                Text("Open")
                            }
                            OutlinedButton(
                                onClick = {
                                    PlayStoreStorage.shareFile(context, job.outputUri, job.mimeType, job.title)
                                        .onFailure { statusIsError = true; statusMessage = it.message }
                                },
                                modifier = Modifier.weight(1f),
                            ) {
                                Icon(Icons.Outlined.Share, null, Modifier.size(16.dp))
                                Spacer(Modifier.width(4.dp))
                                Text("Share")
                            }
                        }
                    } else if (job.status == JobStatus.FAILED) {
                        job.errorMessage?.let {
                            Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                        }
                        Button(onClick = { app.resumeOrRetryJob(job.id) }) {
                            Icon(Icons.Outlined.Refresh, null, Modifier.size(16.dp))
                            Spacer(Modifier.width(6.dp))
                            Text("Retry")
                        }
                    }
                }
            }
        }
    }
}
