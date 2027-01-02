package com.intensesoftwares.intensemediadownloader.ui.screens

import android.content.ClipboardManager
import android.content.Context
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.intensesoftwares.intensemediadownloader.ImdApplication
import com.intensesoftwares.intensemediadownloader.R
import com.intensesoftwares.intensemediadownloader.deviceconnect.TransferQueueItem
import com.intensesoftwares.intensemediadownloader.engine.BulkImportParser
import com.intensesoftwares.intensemediadownloader.engine.SocialExtractState
import com.intensesoftwares.intensemediadownloader.engine.SocialFilterCategory
import com.intensesoftwares.intensemediadownloader.engine.SocialMediaExtractor
import com.intensesoftwares.intensemediadownloader.engine.SocialMediaKind
import com.intensesoftwares.intensemediadownloader.engine.SocialPostResult
import com.intensesoftwares.intensemediadownloader.engine.SocialPreviewFilter
import com.intensesoftwares.intensemediadownloader.engine.UrlClassifier
import com.intensesoftwares.intensemediadownloader.engine.YtDlpUpdateChecker
import com.intensesoftwares.intensemediadownloader.engine.YtDlpUpdateState
import com.intensesoftwares.intensemediadownloader.model.MediaMode
import com.intensesoftwares.intensemediadownloader.model.RouteKind
import com.intensesoftwares.intensemediadownloader.ui.components.MediaPreviewDialog
import com.intensesoftwares.intensemediadownloader.ui.components.loadBoundedImageBitmap
import com.intensesoftwares.intensemediadownloader.ui.theme.ImdCard
import com.intensesoftwares.intensemediadownloader.updater.AppUpdateInfo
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
    availableAppUpdate: AppUpdateInfo? = null,
    onOpenAppUpdate: () -> Unit = {},
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var inputText by remember { mutableStateOf("") }
    var mode by remember { mutableStateOf(MediaMode.AUTO) }
    var audioFormat by remember { mutableStateOf(app.prefs.defaultAudioFormat) }
    var videoFormat by remember { mutableStateOf(app.prefs.defaultVideoFormat) }
    var videoQuality by remember { mutableStateOf(app.prefs.defaultVideoQuality) }
    var selectedSocialCategories by remember { mutableStateOf<Set<SocialFilterCategory>>(emptySet()) }
    var selectedSocialIndices by remember { mutableStateOf<Set<Int>>(emptySet()) }
    var extractedUrls by remember { mutableStateOf<List<String>>(emptyList()) }
    var statusMessage by remember { mutableStateOf<String?>(null) }
    var isError by remember { mutableStateOf(false) }
    var directQueueing by remember { mutableStateOf(false) }

    // Social image/carousel preview state (tapping preview NEVER starts a download)
    var socialPreview by remember { mutableStateOf<SocialPostResult?>(null) }
    var previewBusy by remember { mutableStateOf(false) }
    var viewerOpenIndex by remember { mutableStateOf<Int?>(null) }

    // First-launch / upgrade yt-dlp update prompt
    var ytDlpState by remember { mutableStateOf<YtDlpUpdateState?>(null) }
    var updatingYtDlp by remember { mutableStateOf(false) }
    var ytDlpMsg by remember { mutableStateOf<String?>(null) }

    LaunchedEffect(Unit) {
        ytDlpState = withContext(Dispatchers.IO) {
            YtDlpUpdateChecker.checkIfNeeded(context, app.prefs, app.ytDlpEngine, force = false)
        }
    }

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
    val singleSocialUrl = remember(detectedLinks) {
        detectedLinks.singleOrNull()?.takeIf { SocialMediaExtractor.isSocialImageCapableRoute(UrlClassifier.classify(it)) }
    }
    val fmt = when (mode) {
        MediaMode.AUDIO -> audioFormat
        MediaMode.VIDEO -> videoFormat
        MediaMode.AUTO -> "original"
    }

    // Clear stale preview whenever input changes
    LaunchedEffect(singleSocialUrl) {
        if (socialPreview?.permalink != singleSocialUrl) {
            socialPreview = null
            selectedSocialCategories = emptySet()
            selectedSocialIndices = emptySet()
        }
    }

    // In-app full-screen viewer (never triggers download)
    val openIdx = viewerOpenIndex
    val curPreview = socialPreview
    if (openIdx != null && curPreview != null && curPreview.items.isNotEmpty()) {
        MediaPreviewDialog(
            items = curPreview.items,
            initialIndex = openIdx,
            onDismiss = { viewerOpenIndex = null },
        )
    }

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

        // App update banner (Uncensored GitHub Releases)
        if (availableAppUpdate != null) {
            ImdCard(Modifier.fillMaxWidth()) {
                Row(
                    Modifier.padding(12.dp).fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f)) {
                        Text("App update v${availableAppUpdate.versionName} available", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                        Text("Tap to review release notes and install.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    Button(onClick = onOpenAppUpdate) { Text("View") }
                }
            }
        }

        // First-launch / outdated yt-dlp update banner directly on Home
        val yState = ytDlpState
        if (yState != null && (yState.updateAvailable || updatingYtDlp || ytDlpMsg != null)) {
            ImdCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        when {
                            yState.isMissing -> "yt-dlp setup required"
                            !yState.latestVersion.isNullOrBlank() -> "yt-dlp update available (${yState.latestVersion})"
                            else -> "yt-dlp media engine"
                        },
                        style = MaterialTheme.typography.titleSmall,
                        fontWeight = FontWeight.SemiBold,
                    )
                    Text(
                        ytDlpMsg ?: if (yState.isMissing) {
                            "Install/update yt-dlp to enable video & audio extraction across supported platforms."
                        } else {
                            "Installed: ${yState.installedVersion ?: "bundled"} · Latest: ${yState.latestVersion ?: "unknown"}"
                        },
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    if (updatingYtDlp) {
                        LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(
                            enabled = !updatingYtDlp,
                            onClick = {
                                scope.launch {
                                    updatingYtDlp = true
                                    ytDlpMsg = "Updating yt-dlp from official release…"
                                    val res = withContext(Dispatchers.IO) { app.ytDlpEngine.updateYtDlp() }
                                    updatingYtDlp = false
                                    res.onSuccess { status ->
                                        YtDlpUpdateChecker.markUpdateCompleted(context, app.prefs)
                                        ytDlpMsg = "yt-dlp ready ($status)."
                                        ytDlpState = yState.copy(updateAvailable = false, isMissing = false)
                                    }.onFailure { err ->
                                        ytDlpMsg = "Update failed: ${err.message ?: "offline"}. You can retry or continue."
                                    }
                                }
                            },
                        ) { Text(if (updatingYtDlp) "Updating…" else if (ytDlpMsg?.startsWith("Update failed") == true) "Retry update" else "Update yt-dlp now") }
                        if (!updatingYtDlp && !yState.isMissing) {
                            TextButton(onClick = {
                                app.prefs.ytDlpDismissedVersion = yState.latestVersion
                                ytDlpState = yState.copy(updateAvailable = false, dismissed = true)
                                ytDlpMsg = null
                            }) { Text("Continue with current") }
                        }
                    }
                }
            }
        }

        OutlinedTextField(
            value = inputText,
            onValueChange = { inputText = it },
            label = { Text("Paste link(s) or text") },
            placeholder = { Text("https://open.spotify.com/... or https://www.instagram.com/...") },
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

        // Mode & Format controls (default Auto preserves images on IG/FB/Threads!)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            FilterChip(
                selected = mode == MediaMode.AUTO,
                onClick = { mode = MediaMode.AUTO },
                label = { Text("Auto") },
                leadingIcon = { Icon(Icons.Outlined.AutoAwesome, null, Modifier.size(16.dp)) },
            )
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

        // Social media preview button & carousel viewer (tapping a tile opens preview; never downloads!)
        if (singleSocialUrl != null) {
            OutlinedButton(
                enabled = !previewBusy,
                onClick = {
                    scope.launch {
                        previewBusy = true
                        statusMessage = null
                        val res = withContext(Dispatchers.IO) { SocialMediaExtractor.resolvePublic(singleSocialUrl) }
                        previewBusy = false
                        socialPreview = res
                        if (res.items.isEmpty() && !res.errorMessage.isNullOrBlank()) {
                            isError = res.state != SocialExtractState.READY
                            statusMessage = res.errorMessage
                        }
                    }
                },
                modifier = Modifier.fillMaxWidth(),
            ) {
                if (previewBusy) {
                    CircularProgressIndicator(modifier = Modifier.size(16.dp), strokeWidth = 2.dp)
                    Spacer(Modifier.width(8.dp))
                    Text("Loading preview…")
                } else {
                    Icon(Icons.Outlined.Image, null, Modifier.size(18.dp))
                    Spacer(Modifier.width(6.dp))
                    Text("Preview Media (Images / Carousel / Video)")
                }
            }
        }

        if (curPreview != null && curPreview.items.isNotEmpty()) {
            ImdCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        "${curPreview.route.label} · ${curPreview.items.size} item(s) — tap a tile to preview",
                        style = MaterialTheme.typography.titleSmall,
                        fontWeight = FontWeight.SemiBold,
                    )
                    curPreview.caption?.takeIf { it.isNotBlank() }?.let {
                        Text(it, style = MaterialTheme.typography.bodySmall, maxLines = 2, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    val availCounts = remember(curPreview.items) { SocialPreviewFilter.availableCounts(curPreview.items) }
                    val visibleIndexed = remember(curPreview.items, selectedSocialCategories) {
                        curPreview.items.mapIndexedNotNull { idx, item ->
                            if (SocialPreviewFilter.matches(item, selectedSocialCategories)) idx to item else null
                        }
                    }
                    LaunchedEffect(curPreview) {
                        selectedSocialIndices = curPreview.items.indices.toSet()
                    }
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        FilterChip(
                            selected = selectedSocialCategories.isEmpty(),
                            onClick = { selectedSocialCategories = emptySet() },
                            label = { Text("All (${curPreview.items.size})") },
                            modifier = Modifier.heightIn(min = 48.dp),
                        )
                        availCounts.forEach { (cat, count) ->
                            val active = cat in selectedSocialCategories
                            FilterChip(
                                selected = active,
                                onClick = {
                                    selectedSocialCategories = if (active) {
                                        selectedSocialCategories - cat
                                    } else {
                                        selectedSocialCategories + cat
                                    }
                                },
                                label = { Text("${cat.label} ($count)") },
                                modifier = Modifier.heightIn(min = 48.dp),
                            )
                        }
                    }
                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        val allVisSelected = visibleIndexed.isNotEmpty() && visibleIndexed.all { (i, _) -> i in selectedSocialIndices }
                        TextButton(
                            onClick = {
                                val visIds = visibleIndexed.map { it.first }.toSet()
                                selectedSocialIndices = if (allVisSelected) {
                                    selectedSocialIndices - visIds
                                } else {
                                    selectedSocialIndices + visIds
                                }
                            },
                            modifier = Modifier.heightIn(min = 48.dp),
                        ) {
                            Text(if (allVisSelected) "Deselect Visible" else "Select Visible")
                        }
                        TextButton(
                            onClick = { selectedSocialIndices = emptySet() },
                            modifier = Modifier.heightIn(min = 48.dp),
                        ) {
                            Text("Deselect All")
                        }
                        Spacer(Modifier.weight(1f))
                        Text(
                            "Selected (${selectedSocialIndices.size})",
                            style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.primary,
                        )
                    }
                    LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        itemsIndexed(visibleIndexed, key = { _, pair -> pair.second.id }) { _, (idx, item) ->
                            val isSelected = idx in selectedSocialIndices
                            val thumbUrl = item.thumbnailUrl ?: if (item.kind == SocialMediaKind.IMAGE) item.mediaUrl else null
                            var bmp by remember(thumbUrl) { mutableStateOf<ImageBitmap?>(null) }
                            LaunchedEffect(thumbUrl) {
                                bmp = thumbUrl?.let { loadBoundedImageBitmap(it, maxDim = 480) }
                            }
                            Box(
                                modifier = Modifier
                                    .size(104.dp)
                                    .clip(RoundedCornerShape(10.dp))
                                    .background(
                                        if (isSelected) MaterialTheme.colorScheme.primaryContainer
                                        else MaterialTheme.colorScheme.surfaceVariant,
                                    )
                                    .clickable {
                                        selectedSocialIndices = if (isSelected) {
                                            selectedSocialIndices - idx
                                        } else {
                                            selectedSocialIndices + idx
                                        }
                                    },
                                contentAlignment = Alignment.Center,
                            ) {
                                val loaded = bmp
                                if (loaded != null) {
                                    Image(
                                        bitmap = loaded,
                                        contentDescription = "${if (isSelected) "Selected" else "Unselected"} ${SocialPreviewFilter.categoryOf(item).label} ${idx + 1}",
                                        contentScale = ContentScale.Crop,
                                        modifier = Modifier.fillMaxSize(),
                                    )
                                } else {
                                    Icon(
                                        if (item.kind == SocialMediaKind.VIDEO) Icons.Outlined.Videocam else Icons.Outlined.Image,
                                        contentDescription = null,
                                    )
                                }
                                Icon(
                                    if (isSelected) Icons.Outlined.CheckCircle else Icons.Outlined.RadioButtonUnchecked,
                                    contentDescription = if (isSelected) "Selected" else "Not selected",
                                    tint = if (isSelected) MaterialTheme.colorScheme.primary else Color.White,
                                    modifier = Modifier.align(Alignment.TopStart).padding(6.dp).size(22.dp),
                                )
                                Surface(
                                    color = Color(0xAA000000),
                                    shape = RoundedCornerShape(6.dp),
                                    modifier = Modifier
                                        .align(Alignment.TopEnd)
                                        .padding(4.dp)
                                        .clickable { viewerOpenIndex = idx },
                                ) {
                                    Icon(
                                        Icons.Outlined.OpenInFull,
                                        contentDescription = "Preview item ${idx + 1}",
                                        tint = Color.White,
                                        modifier = Modifier.padding(4.dp).size(16.dp),
                                    )
                                }
                                Surface(
                                    color = Color(0x99000000),
                                    shape = RoundedCornerShape(4.dp),
                                    modifier = Modifier.align(Alignment.BottomEnd).padding(4.dp),
                                ) {
                                    Text(
                                        when (SocialPreviewFilter.categoryOf(item)) {
                                            SocialFilterCategory.VIDEO -> "VID"
                                            SocialFilterCategory.GIF -> "GIF"
                                            SocialFilterCategory.IMAGE -> item.extension.uppercase()
                                        },
                                        color = Color.White,
                                        style = MaterialTheme.typography.labelSmall,
                                        modifier = Modifier.padding(horizontal = 4.dp, vertical = 2.dp),
                                    )
                                }
                            }
                        }
                    }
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
                    val chosenPreviewItems = socialPreview?.items?.filterIndexed { idx, _ -> idx in selectedSocialIndices }.orEmpty()
                    val queueHint = if (socialPreview != null && chosenPreviewItems.isNotEmpty()) {
                        SocialPreviewFilter.resolveQueueHint(chosenPreviewItems)
                    } else null
                    val effectiveMode = when (queueHint?.first) {
                        "video" -> MediaMode.VIDEO
                        else -> mode
                    }
                    val effectiveFmt = queueHint?.second ?: fmt
                    valid.forEach { url ->
                        app.enqueueUrl(url, effectiveMode, effectiveFmt, if (effectiveMode == MediaMode.VIDEO && videoQuality != "best") videoQuality else "320")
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
