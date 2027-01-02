package com.intensesoftwares.intensemediadownloader.playstore.ui.screens

import android.content.ClipboardManager
import android.content.Context
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.OpenInNew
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
import com.intensesoftwares.intensemediadownloader.playstore.deviceconnect.TransferQueueItem
import com.intensesoftwares.intensemediadownloader.playstore.engine.BulkImportParser
import com.intensesoftwares.intensemediadownloader.playstore.engine.DirectPreview
import com.intensesoftwares.intensemediadownloader.playstore.engine.DirectVariantOption
import com.intensesoftwares.intensemediadownloader.playstore.engine.LinkClassifier
import com.intensesoftwares.intensemediadownloader.playstore.engine.SocialExtractState
import com.intensesoftwares.intensemediadownloader.playstore.engine.SocialFilterCategory
import com.intensesoftwares.intensemediadownloader.playstore.engine.SocialMediaExtractor
import com.intensesoftwares.intensemediadownloader.playstore.engine.SocialMediaKind
import com.intensesoftwares.intensemediadownloader.playstore.engine.SocialPostResult
import com.intensesoftwares.intensemediadownloader.playstore.engine.SocialPreviewFilter
import com.intensesoftwares.intensemediadownloader.playstore.engine.YtDlpUpdateChecker
import com.intensesoftwares.intensemediadownloader.playstore.engine.YtDlpUpdateState
import com.intensesoftwares.intensemediadownloader.playstore.model.DownloadJob
import com.intensesoftwares.intensemediadownloader.playstore.model.JobStatus
import com.intensesoftwares.intensemediadownloader.playstore.model.MediaMode
import com.intensesoftwares.intensemediadownloader.playstore.model.RouteKind
import com.intensesoftwares.intensemediadownloader.playstore.model.SaveLocationMode
import com.intensesoftwares.intensemediadownloader.playstore.ui.components.MediaPreviewDialog
import com.intensesoftwares.intensemediadownloader.playstore.ui.components.loadBoundedImageBitmap
import com.intensesoftwares.intensemediadownloader.playstore.ui.theme.GlassCard
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * Single-input universal downloader home screen:
 * - One input area with placeholder "Input link to download"
 * - Per-download settings card appears automatically after putting a link
 * - Supports all routes (YouTube, YouTube Music, Spotify, Instagram, Threads, Facebook, M3U8/HLS, Direct, Bulk exports)
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun HomeScreen(
    app: PlayStoreApp,
    jobs: List<DownloadJob>,
    incomingUrl: String?,
    onConsumed: () -> Unit,
    onOpenDownloads: () -> Unit,
    onSendToDevice: (List<TransferQueueItem>, String) -> Unit,
) {
    val context = LocalContext.current
    val focusManager = LocalFocusManager.current
    val scope = rememberCoroutineScope()

    var inputText by remember { mutableStateOf("") }
    var mode by remember { mutableStateOf(MediaMode.AUTO) }
    var audioFormat by remember { mutableStateOf(app.prefs.defaultAudioFormat) }
    var videoFormat by remember { mutableStateOf(app.prefs.defaultVideoFormat) }
    var videoQuality by remember { mutableStateOf(app.prefs.defaultVideoQuality) }
    var audioQuality by remember { mutableStateOf("best") }
    var customFileName by remember { mutableStateOf("") }
    var saveLocation by remember { mutableStateOf(app.prefs.saveLocationMode) }
    var showMoreOptions by remember { mutableStateOf(false) }

    var lastConfiguredSignature by remember { mutableStateOf("") }
    var inspectingHls by remember { mutableStateOf(false) }
    var directQueueing by remember { mutableStateOf(false) }
    var hlsPreview by remember { mutableStateOf<DirectPreview?>(null) }
    var selectedVariant by remember { mutableStateOf<DirectVariantOption?>(null) }
    var statusMessage by remember { mutableStateOf<String?>(null) }
    var statusIsError by remember { mutableStateOf(false) }
    var lastStartedJobId by remember { mutableStateOf<String?>(null) }

    // Social image/carousel preview state (tapping preview NEVER starts a download)
    var selectedSocialCategories by remember { mutableStateOf<Set<SocialFilterCategory>>(emptySet()) }
    var selectedSocialIndices by remember { mutableStateOf<Set<Int>>(emptySet()) }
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

    val detectedLinks = remember(inputText) { LinkClassifier.extractUrls(inputText) }
    val singleSocialUrl = remember(detectedLinks) {
        detectedLinks.singleOrNull()?.takeIf { SocialMediaExtractor.isSocialImageCapableRoute(LinkClassifier.classify(it)) }
    }
    val singleAnalysis = remember(inputText, detectedLinks) {
        when {
            detectedLinks.size == 1 -> LinkClassifier.analyze(detectedLinks.first())
            inputText.isNotBlank() && detectedLinks.isEmpty() -> LinkClassifier.analyze(inputText)
            else -> null
        }
    }
    val validLinks = remember(detectedLinks) {
        detectedLinks.filter { LinkClassifier.classify(it) != RouteKind.UNSUPPORTED }
    }

    // Apply smart per-link defaults whenever the user puts a new link or batch into the input area.
    LaunchedEffect(detectedLinks) {
        if (detectedLinks.isEmpty()) {
            lastConfiguredSignature = ""
            hlsPreview = null
            selectedVariant = null
            customFileName = ""
            showMoreOptions = false
            return@LaunchedEffect
        }
        val firstRoute = LinkClassifier.classify(detectedLinks.first())
        val sig = if (detectedLinks.size == 1) detectedLinks.first() else "batch:${detectedLinks.size}:${firstRoute.wire}"
        if (sig != lastConfiguredSignature) {
            lastConfiguredSignature = sig
            hlsPreview = null
            selectedVariant = null
            customFileName = ""
            saveLocation = app.prefs.saveLocationMode
            mode = when {
                detectedLinks.size == 1 && (firstRoute == RouteKind.SPOTIFY || firstRoute == RouteKind.YOUTUBE_MUSIC) -> MediaMode.AUDIO
                detectedLinks.size == 1 && firstRoute == RouteKind.YOUTUBE -> MediaMode.VIDEO
                else -> MediaMode.AUTO
            }
            audioFormat = app.prefs.defaultAudioFormat
            videoFormat = app.prefs.defaultVideoFormat
            videoQuality = app.prefs.defaultVideoQuality
            audioQuality = "best"
        }
    }

    LaunchedEffect(incomingUrl) {
        if (!incomingUrl.isNullOrBlank()) {
            inputText = incomingUrl.trim()
            statusMessage = null
            onConsumed()
        }
    }

    LaunchedEffect(singleSocialUrl) {
        if (socialPreview?.permalink != singleSocialUrl) {
            socialPreview = null
            selectedSocialCategories = emptySet()
            selectedSocialIndices = emptySet()
        }
    }

    val bulkFilePicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            val name = context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                ?.use { if (it.moveToFirst()) it.getString(0) else null } ?: "export.txt"
            val res = withContext(Dispatchers.IO) { BulkImportParser.extractFromUri(context, uri, name) }
            res.onSuccess { links ->
                if (links.isEmpty()) {
                    statusIsError = true
                    statusMessage = "No links found in $name."
                } else {
                    inputText = links.joinToString("\n")
                    statusIsError = false
                    statusMessage = "Extracted ${links.size} link(s) from $name."
                }
            }.onFailure {
                statusIsError = true
                statusMessage = it.message ?: "Could not parse export file."
            }
        }
    }

    val activeFormat = when (mode) {
        MediaMode.AUDIO -> audioFormat
        MediaMode.VIDEO -> videoFormat
        MediaMode.AUTO -> "original"
    }
    val activeQuality = when (mode) {
        MediaMode.AUDIO -> if (audioQuality == "best") "" else audioQuality
        MediaMode.VIDEO -> if (videoQuality == "best") "" else videoQuality
        MediaMode.AUTO -> ""
    }

    fun inspectCurrentHls(onReady: ((DirectPreview) -> Unit)? = null) {
        val url = detectedLinks.singleOrNull() ?: return
        scope.launch {
            inspectingHls = true
            statusMessage = null
            val res = withContext(Dispatchers.IO) { app.engine.inspect(url) }
            inspectingHls = false
            res.onSuccess { prev ->
                if (prev.isDrmHls) {
                    statusIsError = true
                    statusMessage = "DRM or encrypted HLS stream detected. This app does not bypass DRM."
                } else {
                    hlsPreview = prev
                    selectedVariant = prev.variants.firstOrNull()
                    if (onReady != null) onReady(prev)
                }
            }.onFailure { err ->
                statusIsError = true
                statusMessage = err.message ?: "Could not inspect stream."
            }
        }
    }

    fun enqueueAll(variantUrl: String? = selectedVariant?.url, qualityOverride: String? = null) {
        var queued = 0
        var skippedDupes = 0
        val singleCustomName = if (validLinks.size == 1) customFileName.trim().takeIf { it.isNotEmpty() } else null
        val chosenPreviewItems = socialPreview?.items?.filterIndexed { idx, _ -> idx in selectedSocialIndices }.orEmpty()
        val queueHint = if (socialPreview != null && chosenPreviewItems.isNotEmpty()) {
            SocialPreviewFilter.resolveQueueHint(chosenPreviewItems)
        } else null
        val effectiveMode = when (queueHint?.first) {
            "video" -> MediaMode.VIDEO
            else -> mode
        }
        val effectiveFormat = queueHint?.second ?: when (effectiveMode) {
            MediaMode.AUDIO -> audioFormat
            MediaMode.VIDEO -> videoFormat
            else -> activeFormat
        }
        val qHint = qualityOverride ?: selectedVariant?.label?.takeIf { effectiveMode == MediaMode.AUTO } ?: when (effectiveMode) {
            MediaMode.AUDIO -> if (audioQuality == "best") "" else audioQuality
            MediaMode.VIDEO -> if (videoQuality == "best") "" else videoQuality
            MediaMode.AUTO -> ""
        }
        for (url in validLinks) {
            if (app.prefs.skipDuplicateUrls && app.hasActiveDuplicate(url)) {
                skippedDupes++
                continue
            }
            val job = app.enqueueUrl(
                rawUrl = url,
                titleOverride = singleCustomName ?: if (validLinks.size == 1) hlsPreview?.fileName else null,
                selectedVariantUrl = if (validLinks.size == 1) variantUrl else null,
                qualityHint = qHint,
                mode = effectiveMode,
                outputFormat = effectiveFormat,
                saveLocation = saveLocation,
            )
            if (job != null) {
                lastStartedJobId = job.id
                queued++
            }
        }
        if (queued > 0) {
            inputText = ""
            statusIsError = false
            statusMessage = buildString {
                append("Queued $queued item(s).")
                if (skippedDupes > 0) append(" Skipped $skippedDupes duplicate(s).")
            }
            onOpenDownloads()
        } else {
            statusIsError = false
            statusMessage = if (skippedDupes > 0) "Already in the download queue." else "No valid links to download."
        }
    }

    fun startDownload() {
        focusManager.clearFocus()
        if (validLinks.isEmpty()) {
            statusIsError = true
            statusMessage = "Enter a valid HTTP or HTTPS link first."
            return
        }
        // For single M3U8 links in Auto mode not yet inspected, check variants first if multiple exist.
        if (validLinks.size == 1 && LinkClassifier.classify(validLinks.first()) == RouteKind.M3U8 && mode == MediaMode.AUTO && hlsPreview == null) {
            inspectCurrentHls { prev ->
                if (prev.variants.size > 1) {
                    statusIsError = false
                    statusMessage = "Choose a stream quality, then tap Download."
                } else {
                    enqueueAll(variantUrl = prev.variants.firstOrNull()?.url)
                }
            }
            return
        }
        enqueueAll()
    }

    val latestJob = remember(jobs, lastStartedJobId) {
        lastStartedJobId?.let { id -> jobs.firstOrNull { it.id == id } }
            ?: jobs.firstOrNull { it.status.isActive }
            ?: jobs.firstOrNull()
    }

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
            .imePadding()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp, vertical = 20.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Box(
                modifier = Modifier
                    .size(40.dp)
                    .clip(RoundedCornerShape(12.dp))
                    .background(MaterialTheme.colorScheme.primaryContainer),
                contentAlignment = Alignment.Center,
            ) {
                Icon(
                    Icons.Outlined.Download,
                    contentDescription = null,
                    tint = MaterialTheme.colorScheme.primary,
                    modifier = Modifier.size(22.dp),
                )
            }
            Text(
                "Intense Media Downloader",
                style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.SemiBold,
            )
        }

        val yState = ytDlpState
        if (yState != null && (yState.updateAvailable || updatingYtDlp || ytDlpMsg != null)) {
            GlassCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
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
                            "Update yt-dlp to enable video & audio extraction across supported platforms."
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
                        ) {
                            Text(
                                when {
                                    updatingYtDlp -> "Updating…"
                                    ytDlpMsg?.startsWith("Update failed") == true -> "Retry update"
                                    else -> "Update yt-dlp now"
                                },
                            )
                        }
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

        // ONE input area with literal placeholder "Input link to download"
        GlassCard(Modifier.fillMaxWidth()) {
            Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                OutlinedTextField(
                    value = inputText,
                    onValueChange = {
                        inputText = it
                        statusMessage = null
                    },
                    placeholder = { Text("Input link to download") },
                    minLines = 1,
                    maxLines = 5,
                    keyboardOptions = KeyboardOptions(
                        keyboardType = KeyboardType.Uri,
                        imeAction = ImeAction.Done,
                    ),
                    keyboardActions = KeyboardActions(onDone = { if (validLinks.isNotEmpty()) startDownload() }),
                    modifier = Modifier
                        .fillMaxWidth()
                        .semantics { contentDescription = "Input link to download" },
                    trailingIcon = {
                        if (inputText.isNotEmpty()) {
                            IconButton(onClick = {
                                inputText = ""
                                statusMessage = null
                            }) {
                                Icon(Icons.Outlined.Clear, contentDescription = "Clear link")
                            }
                        }
                    },
                )

                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                    OutlinedButton(
                        onClick = {
                            val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                            val clip = cm.primaryClip?.getItemAt(0)?.coerceToText(context)?.toString().orEmpty().trim()
                            if (clip.isNotBlank()) {
                                inputText = clip
                                statusMessage = null
                            }
                        },
                        modifier = Modifier.weight(1f),
                    ) {
                        Icon(Icons.Outlined.ContentPaste, contentDescription = null, modifier = Modifier.size(16.dp))
                        Spacer(Modifier.width(6.dp))
                        Text("Paste")
                    }
                    OutlinedButton(
                        onClick = {
                            bulkFilePicker.launch(
                                arrayOf("application/zip", "text/html", "application/json", "text/plain", "text/csv", "*/*"),
                            )
                        },
                        modifier = Modifier.weight(1f),
                    ) {
                        Icon(Icons.Outlined.UploadFile, contentDescription = null, modifier = Modifier.size(16.dp))
                        Spacer(Modifier.width(6.dp))
                        Text("Import file")
                    }
                }
            }
        }

        // Settings for this specific download — revealed ONLY after putting a link.
        AnimatedVisibility(visible = inputText.isNotBlank()) {
            GlassCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    // Detection badge / summary
                    if (detectedLinks.size > 1) {
                        val grouped = detectedLinks.groupingBy { LinkClassifier.classify(it).label }.eachCount()
                        Text(
                            "${detectedLinks.size} link(s): " + grouped.entries.joinToString(", ") { "${it.value} ${it.key}" },
                            style = MaterialTheme.typography.labelLarge,
                            color = MaterialTheme.colorScheme.primary,
                        )
                    } else if (singleAnalysis != null) {
                        val supported = singleAnalysis.route != RouteKind.UNSUPPORTED
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            Icon(
                                imageVector = if (supported) Icons.Outlined.CheckCircle else Icons.Outlined.ErrorOutline,
                                contentDescription = null,
                                tint = if (supported) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.error,
                                modifier = Modifier.size(18.dp),
                            )
                            Text(
                                singleAnalysis.label,
                                style = MaterialTheme.typography.labelLarge,
                                color = if (supported) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.error,
                            )
                        }
                        if (!supported || singleAnalysis.route == RouteKind.SPOTIFY) {
                            Text(
                                singleAnalysis.explanation,
                                style = MaterialTheme.typography.bodySmall,
                                color = if (supported) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.error,
                            )
                        }
                    }

                    if (validLinks.isNotEmpty()) {
                        Text("Download settings", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)

                        // Mode chips
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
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

                        // Format & Quality chips tailored to selected mode
                        if (mode == MediaMode.AUDIO) {
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                listOf("mp3", "m4a", "opus", "flac", "wav").forEach { f ->
                                    FilterChip(
                                        selected = audioFormat == f,
                                        onClick = { audioFormat = f },
                                        label = { Text(f.uppercase()) },
                                    )
                                }
                            }
                            if (audioFormat in setOf("mp3", "m4a", "opus")) {
                                FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                    listOf("best" to "Best", "320" to "320k", "192" to "192k", "128" to "128k").forEach { (key, label) ->
                                        FilterChip(
                                            selected = audioQuality == key,
                                            onClick = { audioQuality = key },
                                            label = { Text(label) },
                                        )
                                    }
                                }
                            }
                        } else if (mode == MediaMode.VIDEO) {
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                listOf("mp4", "mkv", "webm").forEach { f ->
                                    FilterChip(
                                        selected = videoFormat == f,
                                        onClick = { videoFormat = f },
                                        label = { Text(f.uppercase()) },
                                    )
                                }
                            }
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                listOf("best", "1080", "720", "480").forEach { q ->
                                    FilterChip(
                                        selected = videoQuality == q,
                                        onClick = { videoQuality = q },
                                        label = { Text(if (q == "best") "Best" else "${q}p") },
                                    )
                                }
                            }
                        }

                        // Optional HLS stream variant inspection for single .m3u8 links
                        if (validLinks.size == 1 && LinkClassifier.classify(validLinks.first()) == RouteKind.M3U8) {
                            val variants = hlsPreview?.variants.orEmpty()
                            if (variants.size > 1) {
                                Text("Stream quality", style = MaterialTheme.typography.labelMedium)
                                FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                    variants.forEach { opt ->
                                        FilterChip(
                                            selected = selectedVariant?.url == opt.url,
                                            onClick = { selectedVariant = opt },
                                            label = { Text(opt.label) },
                                        )
                                    }
                                }
                            } else if (hlsPreview == null) {
                                TextButton(
                                    enabled = !inspectingHls,
                                    onClick = { inspectCurrentHls() },
                                    contentPadding = PaddingValues(0.dp),
                                ) {
                                    Text(if (inspectingHls) "Checking qualities…" else "Check available qualities", style = MaterialTheme.typography.bodySmall)
                                }
                            }
                        }

                        // Expandable per-download overrides (custom filename & save location)
                        Row(
                            Modifier
                                .fillMaxWidth()
                                .clickable { showMoreOptions = !showMoreOptions }
                                .padding(vertical = 2.dp),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text(
                                "More options",
                                style = MaterialTheme.typography.labelMedium,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                            Icon(
                                if (showMoreOptions) Icons.Outlined.ExpandLess else Icons.Outlined.ExpandMore,
                                contentDescription = null,
                                tint = MaterialTheme.colorScheme.onSurfaceVariant,
                                modifier = Modifier.size(18.dp),
                            )
                        }
                        AnimatedVisibility(visible = showMoreOptions) {
                            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                if (validLinks.size == 1) {
                                    OutlinedTextField(
                                        value = customFileName,
                                        onValueChange = { customFileName = it },
                                        label = { Text("File name (optional)") },
                                        placeholder = { Text("Auto from source") },
                                        singleLine = true,
                                        modifier = Modifier.fillMaxWidth(),
                                    )
                                }
                                Text("Save to", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                    SaveLocationMode.entries.forEach { loc ->
                                        FilterChip(
                                            selected = saveLocation == loc,
                                            onClick = { saveLocation = loc },
                                            label = { Text(loc.label) },
                                        )
                                    }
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
                                            statusIsError = res.state != SocialExtractState.READY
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
                            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                Text(
                                    "${curPreview.route.label} · ${curPreview.items.size} item(s) — tap a tile to preview",
                                    style = MaterialTheme.typography.labelLarge,
                                    fontWeight = FontWeight.SemiBold,
                                )
                                curPreview.caption?.takeIf { it.isNotBlank() }?.let {
                                    Text(it, style = MaterialTheme.typography.bodySmall, maxLines = 2, overflow = TextOverflow.Ellipsis, color = MaterialTheme.colorScheme.onSurfaceVariant)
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
                                        val bmp by produceState<ImageBitmap?>(initialValue = null, thumbUrl) {
                                            value = thumbUrl?.let { loadBoundedImageBitmap(it, maxDim = 480) }
                                        }
                                        Box(
                                            modifier = Modifier
                                                .size(100.dp)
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

                        // Primary actions
                        Row(horizontalArrangement = Arrangement.spacedBy(10.dp), modifier = Modifier.fillMaxWidth()) {
                            Button(
                                enabled = !inspectingHls && !directQueueing,
                                onClick = { startDownload() },
                                modifier = Modifier.weight(1f).height(48.dp),
                            ) {
                                if (inspectingHls) {
                                    CircularProgressIndicator(
                                        modifier = Modifier.size(18.dp),
                                        strokeWidth = 2.dp,
                                        color = MaterialTheme.colorScheme.onPrimary,
                                    )
                                    Spacer(Modifier.width(8.dp))
                                    Text("Checking…")
                                } else {
                                    Icon(Icons.Outlined.Download, null, Modifier.size(18.dp))
                                    Spacer(Modifier.width(6.dp))
                                    Text(if (validLinks.size > 1) "Download (${validLinks.size})" else "Download")
                                }
                            }
                            OutlinedButton(
                                enabled = !directQueueing,
                                onClick = {
                                    val items = validLinks.mapIndexed { idx, u ->
                                        TransferQueueItem(
                                            itemId = "mob_$idx",
                                            url = u,
                                            mode = mode.wire,
                                            outputFormat = activeFormat,
                                            qualityHint = activeQuality,
                                            clientCategoryHint = LinkClassifier.classify(u).wire,
                                        )
                                    }
                                    onSendToDevice(items, "Intense Media Downloader")
                                },
                                modifier = Modifier.height(48.dp),
                            ) {
                                Icon(Icons.Outlined.Devices, null, Modifier.size(18.dp))
                                Spacer(Modifier.width(4.dp))
                                Text("Send")
                            }
                        }

                        if (mode == MediaMode.AUDIO) {
                            val rawLines = remember(inputText) { inputText.lines().map { it.trim() }.filter { it.isNotEmpty() } }
                            OutlinedButton(
                                enabled = rawLines.isNotEmpty() && !inspectingHls && !directQueueing,
                                onClick = {
                                    if (directQueueing) return@OutlinedButton
                                    focusManager.clearFocus()
                                    directQueueing = true
                                    var queued = 0
                                    val errors = mutableListOf<String>()
                                    val warnings = mutableListOf<String>()
                                    try {
                                        for (line in rawLines) {
                                            app.enqueueDirectAudioUrl(
                                                rawUrl = line,
                                                outputFormat = audioFormat,
                                                qualityHint = activeQuality,
                                                saveLocation = saveLocation,
                                            ).onSuccess { (job, warning) ->
                                                lastStartedJobId = job.id
                                                queued++
                                                if (!warning.isNullOrBlank()) warnings.add(warning)
                                            }.onFailure { err ->
                                                val label = if (line.length > 60) "${line.take(57)}…" else line
                                                errors.add("$label: ${err.message ?: "Unsupported URL."}")
                                            }
                                        }
                                        if (queued > 0 && errors.isEmpty()) {
                                            inputText = ""
                                            statusIsError = false
                                            statusMessage = buildString {
                                                append("Queued $queued direct audio download(s).")
                                                if (warnings.isNotEmpty()) append(" ${warnings.first()}")
                                            }
                                            onOpenDownloads()
                                        } else if (queued > 0) {
                                            statusIsError = true
                                            statusMessage = "Queued $queued direct audio download(s); ${errors.size} failed:\n" + errors.joinToString("\n")
                                        } else {
                                            statusIsError = true
                                            statusMessage = errors.joinToString("\n").ifBlank { "Paste one or more HTTP/HTTPS media URLs first." }
                                        }
                                    } finally {
                                        directQueueing = false
                                    }
                                },
                                modifier = Modifier.fillMaxWidth().height(46.dp),
                            ) {
                                Icon(Icons.Outlined.Link, contentDescription = null, modifier = Modifier.size(18.dp))
                                Spacer(Modifier.width(6.dp))
                                Text(if (directQueueing) "Queueing…" else "Direct Download (exact URL, no matching)")
                            }
                        }

                        if (detectedLinks.size > 1) {
                            HorizontalDivider(Modifier.padding(top = 4.dp))
                            detectedLinks.take(15).forEach { u ->
                                Text(
                                    "${LinkClassifier.classify(u).label} · $u",
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                            if (detectedLinks.size > 15) {
                                Text(
                                    "…and ${detectedLinks.size - 15} more",
                                    style = MaterialTheme.typography.labelSmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                        }
                    }
                }
            }
        }

        statusMessage?.let { msg ->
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

        // Compact active / most recent download card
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
                                JobStatus.FAILED, JobStatus.AWAITING_ATTENTION -> MaterialTheme.colorScheme.error
                                else -> MaterialTheme.colorScheme.onSurface
                            },
                        )
                        TextButton(onClick = onOpenDownloads, contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp)) {
                            Text("Queue")
                        }
                    }
                    Text(job.title, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    if (job.status.isActive && job.status != JobStatus.QUEUED) {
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
                                Icon(Icons.AutoMirrored.Outlined.OpenInNew, null, Modifier.size(16.dp))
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
                    } else if (job.status == JobStatus.FAILED || job.status == JobStatus.AWAITING_ATTENTION) {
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
