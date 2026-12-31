package com.intensesoftwares.intensemediadownloader.playstore

import android.Manifest
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.*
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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.intensesoftwares.intensemediadownloader.playstore.data.DownloadHistory
import com.intensesoftwares.intensemediadownloader.playstore.data.PairedWindowsDevice
import com.intensesoftwares.intensemediadownloader.playstore.data.SavedDownloadFile
import com.intensesoftwares.intensemediadownloader.playstore.engine.DirectDownloadService
import com.intensesoftwares.intensemediadownloader.playstore.engine.DirectPreview
import com.intensesoftwares.intensemediadownloader.playstore.engine.LinkAnalysis
import com.intensesoftwares.intensemediadownloader.playstore.engine.LinkClassifier
import com.intensesoftwares.intensemediadownloader.playstore.engine.LocalSupportStatus
import com.intensesoftwares.intensemediadownloader.playstore.ui.theme.GlassCard
import com.intensesoftwares.intensemediadownloader.playstore.ui.theme.PlayStoreBackdrop
import com.intensesoftwares.intensemediadownloader.playstore.ui.theme.PlayStoreTheme
import com.intensesoftwares.intensemediadownloader.playstore.ui.theme.SupportsPlayStoreBlur
import com.intensesoftwares.intensemediadownloader.playstore.ui.theme.isDarkMode
import com.intensesoftwares.intensemediadownloader.playstore.ui.theme.isLiquidGlass
import com.intensesoftwares.intensemediadownloader.playstore.ui.theme.playStoreDialogColor
import com.intensesoftwares.intensemediadownloader.playstore.ui.theme.playStoreNavBarColor
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private const val PRIVACY_POLICY_URL =
    "https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/privacy-policy/"
private const val TERMS_CONDITIONS_URL =
    "https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/terms-and-conditions/"
private const val SUPPORT_EMAIL = "contact.intensenetwork@gmail.com"

class MainActivity : ComponentActivity() {
    private val sharedUrl = mutableStateOf<String?>(null)

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        readShare(intent)
        val app = application as PlayStoreApp

        setContent {
            var themeMode by remember { mutableStateOf(app.prefs.themeMode) }
            val systemDark = isSystemInDarkTheme()
            val dark = isDarkMode(themeMode, systemDark)
            SideEffect {
                val barStyle = if (dark) {
                    SystemBarStyle.dark(android.graphics.Color.TRANSPARENT)
                } else {
                    SystemBarStyle.light(
                        android.graphics.Color.TRANSPARENT,
                        android.graphics.Color.TRANSPARENT,
                    )
                }
                enableEdgeToEdge(statusBarStyle = barStyle, navigationBarStyle = barStyle)
            }
            PlayStoreTheme(themeMode = themeMode) {
                PlayStoreBackdrop {
                    PlayStoreMainScreen(
                        app = app,
                        themeMode = themeMode,
                        onThemeChanged = { next ->
                            themeMode = next
                            app.prefs.themeMode = next
                        },
                        incomingUrl = sharedUrl.value,
                    ) { sharedUrl.value = null }
                }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        readShare(intent)
    }

    private fun readShare(intent: Intent?) {
        if (intent?.action == Intent.ACTION_SEND && intent.type == "text/plain") {
            sharedUrl.value = intent.getStringExtra(Intent.EXTRA_TEXT)
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun PlayStoreMainScreen(
    app: PlayStoreApp,
    themeMode: String,
    onThemeChanged: (String) -> Unit,
    incomingUrl: String?,
    onConsumed: () -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val progress by app.progress.collectAsState()
    val liquid = isLiquidGlass(themeMode)

    var tab by remember { mutableIntStateOf(0) }
    var linkText by remember { mutableStateOf("") }
    var analysis by remember { mutableStateOf<LinkAnalysis?>(null) }
    var preview by remember { mutableStateOf<DirectPreview?>(null) }
    var inspecting by remember { mutableStateOf(false) }
    var message by remember { mutableStateOf<String?>(null) }
    var paired by remember { mutableStateOf(app.prefs.loadPaired()) }
    var winId by remember { mutableStateOf("") }
    var winPin by remember { mutableStateOf("") }
    var winHost by remember { mutableStateOf("") }
    var sasDisplay by remember { mutableStateOf<String?>(null) }
    var pairingBusy by remember { mutableStateOf(false) }

    var savedFiles by remember { mutableStateOf<List<SavedDownloadFile>>(emptyList()) }
    var selectedFile by remember { mutableStateOf<SavedDownloadFile?>(null) }
    var deleteConfirmFile by remember { mutableStateOf<SavedDownloadFile?>(null) }

    var hasNotifPerm by remember { mutableStateOf(app.notifications.hasPermission()) }
    var notifyComplete by remember { mutableStateOf(app.prefs.notifyComplete) }
    var notifyFailed by remember { mutableStateOf(app.prefs.notifyFailed) }
    var soundEnabled by remember { mutableStateOf(app.prefs.soundEnabled) }
    var soundChoice by remember { mutableStateOf(app.prefs.soundChoice) }
    var soundVolume by remember { mutableFloatStateOf(app.prefs.soundVolumePercent.toFloat()) }

    fun refreshSavedFiles() {
        scope.launch {
            savedFiles = withContext(Dispatchers.IO) { DownloadHistory.listSavedFiles(context) }
        }
    }

    fun openExternalUrl(url: String, label: String) {
        runCatching {
            val intent = Intent(Intent.ACTION_VIEW, Uri.parse(url)).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            context.startActivity(intent)
        }.onFailure {
            message = "Could not open $label: no compatible browser app found."
        }
    }

    val lifecycleOwner = LocalLifecycleOwner.current
    DisposableEffect(lifecycleOwner) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) {
                hasNotifPerm = app.notifications.hasPermission()
                refreshSavedFiles()
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }

    val notifPerm = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        hasNotifPerm = granted || app.notifications.hasPermission()
        app.notifications.ensureChannels()
    }

    LaunchedEffect(incomingUrl) {
        if (!incomingUrl.isNullOrBlank()) {
            linkText = incomingUrl
            analysis = LinkClassifier.analyze(incomingUrl)
            preview = null
            tab = 0
            onConsumed()
        }
    }

    LaunchedEffect(progress.status) {
        if (progress.status.startsWith("Saved:")) {
            refreshSavedFiles()
        }
    }

    LaunchedEffect(tab) {
        if (tab == 1) refreshSavedFiles()
    }

    selectedFile?.let { item ->
        AlertDialog(
            containerColor = playStoreDialogColor(),
            onDismissRequest = { selectedFile = null },
            title = {
                Text(
                    item.name,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    style = MaterialTheme.typography.titleMedium,
                )
            },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    DetailRow("Size", DownloadHistory.formatSize(item.sizeBytes))
                    DetailRow("Type", item.mimeType)
                    DetailRow("Saved", DownloadHistory.formatTimestamp(item.lastModifiedMs))
                    DetailRow("Location", "App Downloads / IntenseLinkDownloader")
                    Spacer(Modifier.height(4.dp))
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                        FilledTonalButton(
                            onClick = {
                                DownloadHistory.openFile(context, item)
                                    .onFailure { message = "Could not open file: ${it.message}" }
                            },
                            modifier = Modifier.weight(1f),
                        ) {
                            Icon(Icons.Outlined.OpenInNew, null, Modifier.size(16.dp))
                            Spacer(Modifier.width(4.dp))
                            Text("Open")
                        }
                        OutlinedButton(
                            onClick = {
                                DownloadHistory.shareFile(context, item)
                                    .onFailure { message = "Could not share file: ${it.message}" }
                            },
                            modifier = Modifier.weight(1f),
                        ) {
                            Icon(Icons.Outlined.Share, null, Modifier.size(16.dp))
                            Spacer(Modifier.width(4.dp))
                            Text("Share")
                        }
                    }
                }
            },
            confirmButton = {
                TextButton(onClick = { selectedFile = null }) { Text("Close") }
            },
            dismissButton = {
                TextButton(
                    onClick = {
                        selectedFile = null
                        deleteConfirmFile = item
                    },
                ) { Text("Delete", color = MaterialTheme.colorScheme.error) }
            },
        )
    }

    deleteConfirmFile?.let { item ->
        AlertDialog(
            containerColor = playStoreDialogColor(),
            onDismissRequest = { deleteConfirmFile = null },
            title = { Text("Delete saved file?") },
            text = { Text("Remove \"${item.name}\" from app storage? This cannot be undone.") },
            confirmButton = {
                Button(
                    colors = ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.error),
                    onClick = {
                        if (item.file.delete()) {
                            message = "Deleted ${item.name}."
                        } else {
                            message = "Could not delete ${item.name}."
                        }
                        deleteConfirmFile = null
                        refreshSavedFiles()
                    },
                ) { Text("Delete") }
            },
            dismissButton = {
                TextButton(onClick = { deleteConfirmFile = null }) { Text("Cancel") }
            },
        )
    }

    Scaffold(
        containerColor = if (liquid) Color.Transparent else MaterialTheme.colorScheme.background,
        bottomBar = {
            NavigationBar(
                containerColor = playStoreNavBarColor(),
                modifier = if (liquid) Modifier.border(0.5.dp, Color(0x2BFFFFFF)) else Modifier,
            ) {
                NavigationBarItem(
                    selected = tab == 0,
                    onClick = { tab = 0 },
                    icon = { Icon(Icons.Outlined.Link, null) },
                    label = { Text("Link") },
                )
                NavigationBarItem(
                    selected = tab == 1,
                    onClick = { tab = 1 },
                    icon = { Icon(Icons.Outlined.DownloadDone, null) },
                    label = { Text("Downloads") },
                )
                NavigationBarItem(
                    selected = tab == 2,
                    onClick = { tab = 2 },
                    icon = { Icon(Icons.Outlined.Devices, null) },
                    label = { Text("Connect") },
                )
                NavigationBarItem(
                    selected = tab == 3,
                    onClick = { tab = 3 },
                    icon = { Icon(Icons.Outlined.Settings, null) },
                    label = { Text("Settings") },
                )
            }
        },
    ) { padding ->
        Column(
            Modifier
                .fillMaxSize()
                .padding(padding)
                .imePadding()
                .verticalScroll(rememberScrollState())
                .padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            when (tab) {
                0 -> {
                    // Header brand card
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
                                "Direct HTTPS & non-DRM HLS streams",
                                style = MaterialTheme.typography.labelMedium,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    }

                    GlassCard(Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                            Text(
                                "Save publicly accessible HTTPS files and supported finite non-DRM HLS streams you have permission to download, or send links over local Wi-Fi to your paired Windows PC.",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                            OutlinedTextField(
                                value = linkText,
                                onValueChange = { linkText = it },
                                label = { Text("Paste HTTPS URL") },
                                placeholder = { Text("https://example.org/files/sample.pdf") },
                                singleLine = true,
                                modifier = Modifier.fillMaxWidth(),
                                trailingIcon = {
                                    if (linkText.isNotEmpty()) {
                                        IconButton(onClick = { linkText = ""; analysis = null; preview = null; message = null }) {
                                            Icon(Icons.Outlined.Clear, contentDescription = "Clear")
                                        }
                                    }
                                },
                            )
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                                OutlinedButton(
                                    onClick = {
                                        val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                                        cm.primaryClip?.getItemAt(0)?.coerceToText(context)?.toString()?.let {
                                            linkText = it.trim()
                                            message = null
                                        }
                                    },
                                    modifier = Modifier.weight(1f),
                                ) {
                                    Icon(Icons.Outlined.ContentPaste, null, Modifier.size(16.dp))
                                    Spacer(Modifier.width(6.dp))
                                    Text("Paste")
                                }
                                Button(
                                    enabled = linkText.isNotBlank() && !inspecting,
                                    onClick = {
                                        val res = LinkClassifier.analyze(linkText)
                                        analysis = res
                                        preview = null
                                        message = null
                                        if (res.status == LocalSupportStatus.DIRECT_FILE || res.status == LocalSupportStatus.OPEN_HLS_STREAM) {
                                            scope.launch {
                                                inspecting = true
                                                val prev = withContext(Dispatchers.IO) { app.engine.inspect(res.url) }
                                                prev.onSuccess { preview = it }.onFailure { message = it.message }
                                                inspecting = false
                                            }
                                        }
                                    },
                                    modifier = Modifier.weight(1f),
                                ) {
                                    if (inspecting) {
                                        CircularProgressIndicator(
                                            modifier = Modifier.size(16.dp),
                                            strokeWidth = 2.dp,
                                            color = MaterialTheme.colorScheme.onPrimary,
                                        )
                                        Spacer(Modifier.width(6.dp))
                                        Text("Checking")
                                    } else {
                                        Icon(Icons.Outlined.Search, null, Modifier.size(16.dp))
                                        Spacer(Modifier.width(6.dp))
                                        Text("Process")
                                    }
                                }
                            }
                        }
                    }

                    analysis?.let { a ->
                        val statusColor = when (a.status) {
                            LocalSupportStatus.DIRECT_FILE, LocalSupportStatus.OPEN_HLS_STREAM -> MaterialTheme.colorScheme.primary
                            LocalSupportStatus.SEND_TO_WINDOWS_ONLY -> MaterialTheme.colorScheme.secondary
                            LocalSupportStatus.UNSUPPORTED -> MaterialTheme.colorScheme.error
                        }
                        GlassCard(Modifier.fillMaxWidth()) {
                            Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                Row(
                                    Modifier.fillMaxWidth(),
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    Text(a.label, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                                    AssistChip(
                                        onClick = {},
                                        label = {
                                            Text(
                                                when (a.status) {
                                                    LocalSupportStatus.DIRECT_FILE -> "Direct"
                                                    LocalSupportStatus.OPEN_HLS_STREAM -> "HLS"
                                                    LocalSupportStatus.SEND_TO_WINDOWS_ONLY -> "Windows"
                                                    LocalSupportStatus.UNSUPPORTED -> "Unsupported"
                                                },
                                                color = statusColor,
                                            )
                                        },
                                    )
                                }
                                Text(a.explanation, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                preview?.let { p ->
                                    HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                                    DetailRow("File", p.fileName)
                                    DetailRow("Type", p.contentType.substringBefore(';').trim().ifBlank { "Unknown" })
                                    if (p.contentLength > 0L) {
                                        DetailRow("Size", DownloadHistory.formatSize(p.contentLength))
                                    }
                                    if (p.isDrmHls) {
                                        Text(
                                            "Encrypted or DRM-protected HLS streams cannot be downloaded by this app.",
                                            style = MaterialTheme.typography.bodySmall,
                                            color = MaterialTheme.colorScheme.error,
                                        )
                                    }
                                }
                                if ((a.status == LocalSupportStatus.DIRECT_FILE || a.status == LocalSupportStatus.OPEN_HLS_STREAM) && preview?.isDrmHls != true) {
                                    Button(
                                        onClick = { DirectDownloadService.start(context, a.url) },
                                        modifier = Modifier.fillMaxWidth(),
                                    ) {
                                        Icon(Icons.Outlined.Download, null, Modifier.size(18.dp))
                                        Spacer(Modifier.width(6.dp))
                                        Text("Download Locally")
                                    }
                                }
                                if (paired.isNotEmpty() && a.status != LocalSupportStatus.UNSUPPORTED) {
                                    paired.forEach { dev: PairedWindowsDevice ->
                                        OutlinedButton(
                                            onClick = {
                                                scope.launch {
                                                    val r = app.deviceConnect.sendLinkToWindows(dev, a.url)
                                                    message = r.fold({ it }, { it.message ?: "Transfer failed." })
                                                }
                                            },
                                            modifier = Modifier.fillMaxWidth(),
                                        ) {
                                            Icon(Icons.Outlined.Devices, null, Modifier.size(16.dp))
                                            Spacer(Modifier.width(6.dp))
                                            Text("Send to ${dev.deviceName}")
                                        }
                                    }
                                }
                            }
                        }
                    }

                    if (progress.status.isNotBlank()) {
                        GlassCard(Modifier.fillMaxWidth()) {
                            Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                                    Text(
                                        if (progress.percent in 1..99) "Downloading" else "Latest download",
                                        style = MaterialTheme.typography.labelMedium,
                                        fontWeight = FontWeight.SemiBold,
                                    )
                                    if (progress.percent in 1..99) {
                                        Text("${progress.percent}%", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary)
                                    }
                                }
                                Text(progress.status, style = MaterialTheme.typography.bodySmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
                                if (progress.percent in 1..99) {
                                    LinearProgressIndicator(
                                        progress = { progress.percent / 100f },
                                        modifier = Modifier.fillMaxWidth().clip(RoundedCornerShape(4.dp)),
                                    )
                                }
                            }
                        }
                    }
                }

                1 -> {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                        Column {
                            Text("Downloads", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold)
                            Text(
                                "Files saved inside app storage",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        IconButton(onClick = { refreshSavedFiles() }) {
                            Icon(Icons.Outlined.Refresh, contentDescription = "Refresh downloads")
                        }
                    }

                    if (progress.status.isNotBlank()) {
                        GlassCard(Modifier.fillMaxWidth()) {
                            Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                Text(
                                    if (progress.percent in 1..99) "Active download · ${progress.percent}%" else "Recent status",
                                    style = MaterialTheme.typography.titleSmall,
                                )
                                Text(progress.status, style = MaterialTheme.typography.bodySmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
                                if (progress.url.isNotBlank()) {
                                    Text(
                                        progress.url,
                                        style = MaterialTheme.typography.labelSmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                }
                                if (progress.percent in 1..99) {
                                    LinearProgressIndicator(
                                        progress = { progress.percent / 100f },
                                        modifier = Modifier.fillMaxWidth().clip(RoundedCornerShape(4.dp)),
                                    )
                                }
                            }
                        }
                    }

                    if (savedFiles.isEmpty()) {
                        GlassCard(Modifier.fillMaxWidth()) {
                            Column(
                                Modifier.padding(24.dp).fillMaxWidth(),
                                horizontalAlignment = Alignment.CenterHorizontally,
                                verticalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                Icon(
                                    Icons.Outlined.FolderOpen,
                                    contentDescription = null,
                                    modifier = Modifier.size(36.dp),
                                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                                Text("No downloaded files yet", style = MaterialTheme.typography.titleSmall)
                                Text(
                                    "Paste a direct HTTPS file or finite non-DRM HLS link on the Link tab to save it here.",
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                        }
                    } else {
                        Text("${savedFiles.size} file(s)", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        savedFiles.forEach { item ->
                            GlassCard(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clickable { selectedFile = item },
                            ) {
                                Row(
                                    Modifier.padding(14.dp).fillMaxWidth(),
                                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    Box(
                                        modifier = Modifier
                                            .size(40.dp)
                                            .clip(RoundedCornerShape(12.dp))
                                            .background(MaterialTheme.colorScheme.primaryContainer),
                                        contentAlignment = Alignment.Center,
                                    ) {
                                        Icon(
                                            when {
                                                item.mimeType.startsWith("video/") -> Icons.Outlined.Movie
                                                item.mimeType.startsWith("audio/") -> Icons.Outlined.AudioFile
                                                item.mimeType.startsWith("image/") -> Icons.Outlined.Image
                                                item.mimeType == "application/pdf" -> Icons.Outlined.PictureAsPdf
                                                else -> Icons.Outlined.InsertDriveFile
                                            },
                                            contentDescription = null,
                                            tint = MaterialTheme.colorScheme.primary,
                                        )
                                    }
                                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                        Text(
                                            item.name,
                                            style = MaterialTheme.typography.titleSmall,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                        )
                                        Text(
                                            "${DownloadHistory.formatSize(item.sizeBytes)} · ${DownloadHistory.formatTimestamp(item.lastModifiedMs)}",
                                            style = MaterialTheme.typography.bodySmall,
                                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                                        )
                                    }
                                    IconButton(onClick = { selectedFile = item }) {
                                        Icon(Icons.Outlined.Info, contentDescription = "Details")
                                    }
                                }
                            }
                        }
                    }
                }

                2 -> {
                    Text("Connect to Windows", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold)
                    Text(
                        "Pair with Intense Media Downloader on Windows over your local Wi-Fi network. Both devices must be open on the same Wi-Fi. No cloud account is used.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )

                    GlassCard(Modifier.fillMaxWidth()) {
                        Row(
                            Modifier.padding(14.dp).fillMaxWidth(),
                            horizontalArrangement = Arrangement.SpaceBetween,
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Column(Modifier.weight(1f)) {
                                Text("This phone ID", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                Text(
                                    app.prefs.deviceId.orEmpty(),
                                    fontFamily = FontFamily.Monospace,
                                    fontWeight = FontWeight.SemiBold,
                                    style = MaterialTheme.typography.bodyMedium,
                                )
                            }
                            IconButton(
                                onClick = {
                                    val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                                    cm.setPrimaryClip(ClipData.newPlainText("Device ID", app.prefs.deviceId.orEmpty()))
                                    message = "Copied Device ID."
                                },
                            ) {
                                Icon(Icons.Outlined.ContentCopy, contentDescription = "Copy Device ID")
                            }
                        }
                    }

                    GlassCard(Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text("Pair a Windows PC", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                            OutlinedTextField(value = winId, onValueChange = { winId = it }, label = { Text("Windows Device ID") }, placeholder = { Text("IMD-DESKTOP-XXXXXX") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                            OutlinedTextField(value = winHost, onValueChange = { winHost = it }, label = { Text("Windows Local IP") }, placeholder = { Text("e.g. 192.168.1.10") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                            OutlinedTextField(
                                value = winPin,
                                onValueChange = { winPin = it.filter(Char::isDigit).take(12) },
                                label = { Text("Device PIN (6–12 digits)") },
                                visualTransformation = PasswordVisualTransformation(),
                                singleLine = true,
                                modifier = Modifier.fillMaxWidth(),
                            )
                            Button(
                                enabled = !pairingBusy && winId.isNotBlank() && winHost.isNotBlank() && winPin.length >= 6,
                                onClick = {
                                    scope.launch {
                                        pairingBusy = true
                                        sasDisplay = null
                                        val res = app.deviceConnect.pairWithWindows(winId, winPin, winHost) { code ->
                                            sasDisplay = code
                                        }
                                        winPin = ""
                                        sasDisplay = null
                                        res.onSuccess {
                                            paired = app.prefs.loadPaired()
                                            message = "Paired with ${it.deviceName}."
                                        }.onFailure { message = it.message }
                                        pairingBusy = false
                                    }
                                },
                                modifier = Modifier.fillMaxWidth(),
                            ) { Text(if (pairingBusy) "Pairing…" else "Pair with Windows") }
                        }
                    }

                    sasDisplay?.let { code ->
                        Surface(
                            color = MaterialTheme.colorScheme.primaryContainer,
                            shape = MaterialTheme.shapes.medium,
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                Text("Verify code on Windows", style = MaterialTheme.typography.labelMedium)
                                Text(
                                    "${code.take(3)} ${code.drop(3)}",
                                    style = MaterialTheme.typography.headlineMedium,
                                    fontFamily = FontFamily.Monospace,
                                    fontWeight = FontWeight.Bold,
                                )
                            }
                        }
                    }

                    Text("Paired Windows PCs", style = MaterialTheme.typography.titleMedium)
                    if (paired.isEmpty()) {
                        Text(
                            "No Windows PC paired yet. You can still download supported HTTPS links directly without pairing.",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    } else {
                        paired.forEach { dev ->
                            GlassCard(Modifier.fillMaxWidth()) {
                                Row(
                                    Modifier.padding(14.dp).fillMaxWidth(),
                                    horizontalArrangement = Arrangement.SpaceBetween,
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    Column(Modifier.weight(1f)) {
                                        Text(dev.deviceName, fontWeight = FontWeight.Medium)
                                        Text(dev.deviceId, style = MaterialTheme.typography.labelSmall, fontFamily = FontFamily.Monospace, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                    }
                                    TextButton(onClick = {
                                        app.prefs.savePaired(app.prefs.loadPaired().filterNot { it.deviceId == dev.deviceId })
                                        paired = app.prefs.loadPaired()
                                        message = "Removed ${dev.deviceName}."
                                    }) { Text("Remove") }
                                }
                            }
                        }
                    }
                }

                3 -> {
                    Text("Settings & Privacy", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold)

                    GlassCard(Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text("Appearance", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                listOf(
                                    "system" to "System",
                                    "light" to "Light",
                                    "dark" to "Dark",
                                    "liquid_glass" to "Liquid Glass",
                                ).forEach { (key, label) ->
                                    FilterChip(
                                        selected = themeMode == key,
                                        onClick = { onThemeChanged(key) },
                                        label = { Text(label) },
                                    )
                                }
                            }
                            if (themeMode == "liquid_glass") {
                                Text(
                                    "Liquid Glass uses a layered radial backdrop with translucent specular-bordered surfaces and high-contrast typography.",
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                        }
                    }

                    GlassCard(Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                                Text("Notifications", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                                AssistChip(
                                    onClick = {},
                                    label = { Text(if (hasNotifPerm) "Allowed" else "Off") },
                                )
                            }
                            if (!hasNotifPerm && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                                Button(onClick = { notifPerm.launch(Manifest.permission.POST_NOTIFICATIONS) }) {
                                    Text("Allow Notifications")
                                }
                            }
                            SettingSwitchRow("Completed downloads", notifyComplete) {
                                notifyComplete = it
                                app.prefs.notifyComplete = it
                            }
                            SettingSwitchRow("Failed downloads", notifyFailed) {
                                notifyFailed = it
                                app.prefs.notifyFailed = it
                            }
                            SettingSwitchRow("Notification sound", soundEnabled) {
                                soundEnabled = it
                                app.prefs.soundEnabled = it
                                app.notifications.ensureChannels()
                            }
                            FlowRow(
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                                verticalArrangement = Arrangement.spacedBy(6.dp),
                                maxItemsInEachRow = 2,
                            ) {
                                listOf(
                                    "soft_chime" to "Soft Chime",
                                    "crystal_bell" to "Crystal Bell",
                                    "warm_tone" to "Warm Tone",
                                    "subtle_drop" to "Subtle Drop",
                                ).forEach { (key, label) ->
                                    FilterChip(
                                        selected = soundChoice == key,
                                        onClick = {
                                            soundChoice = key
                                            app.prefs.soundChoice = key
                                            app.notifications.ensureChannels()
                                        },
                                        label = { Text(label) },
                                    )
                                }
                            }
                            Text("Preview volume: ${soundVolume.toInt()}%", style = MaterialTheme.typography.labelSmall)
                            Slider(
                                value = soundVolume,
                                onValueChange = {
                                    soundVolume = it
                                    app.prefs.soundVolumePercent = it.toInt()
                                },
                                valueRange = 0f..100f,
                            )
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                OutlinedButton(onClick = {
                                    app.notifications.previewSound().onFailure { message = it.message }
                                }) { Text("Preview Sound") }
                                OutlinedButton(onClick = { app.notifications.openChannelSettings() }) {
                                    Text("Channels")
                                }
                            }
                        }
                    }

                    GlassCard(Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            Text("Legal & Policies", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                            Text(
                                "Review how this Play Store edition handles data, permissions, supported links, and local Device Connect transfers.",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                            OutlinedButton(
                                onClick = { openExternalUrl(PRIVACY_POLICY_URL, "Privacy Policy") },
                                modifier = Modifier.fillMaxWidth(),
                            ) {
                                Icon(Icons.Outlined.PrivacyTip, null, Modifier.size(18.dp))
                                Spacer(Modifier.width(8.dp))
                                Text("Privacy Policy")
                                Spacer(Modifier.weight(1f))
                                Icon(Icons.Outlined.OpenInNew, null, Modifier.size(16.dp))
                            }
                            OutlinedButton(
                                onClick = { openExternalUrl(TERMS_CONDITIONS_URL, "Terms and Conditions") },
                                modifier = Modifier.fillMaxWidth(),
                            ) {
                                Icon(Icons.Outlined.Description, null, Modifier.size(18.dp))
                                Spacer(Modifier.width(8.dp))
                                Text("Terms and Conditions")
                                Spacer(Modifier.weight(1f))
                                Icon(Icons.Outlined.OpenInNew, null, Modifier.size(16.dp))
                            }
                        }
                    }

                    GlassCard(Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Text("About & Play Store Disclosure", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                            DetailRow("Version", "${BuildConfig.VERSION_NAME} (${BuildConfig.VERSION_CODE})")
                            DetailRow("Edition", "Google Play Edition")
                            Text(
                                "App ID: ${BuildConfig.APPLICATION_ID}",
                                style = MaterialTheme.typography.labelSmall,
                                fontFamily = FontFamily.Monospace,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                            Spacer(Modifier.height(2.dp))
                            Text(
                                "• Saves locally: Direct publicly accessible HTTPS files and supported finite non-DRM HLS streams you have permission to save.",
                                style = MaterialTheme.typography.bodySmall,
                            )
                            Text(
                                "• Data safety: No ads, no analytics, no accounts, no cloud servers. Optional Device Connect sends links directly to your paired Windows PC over local Wi-Fi.",
                                style = MaterialTheme.typography.bodySmall,
                            )
                            Text(
                                "• Permissions: Internet, Foreground Service (active downloads), optional Notifications (Android 13+).",
                                style = MaterialTheme.typography.bodySmall,
                            )
                            Text(
                                "• Support: $SUPPORT_EMAIL",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                    }
                }
            }

            message?.let { msg ->
                Surface(
                    color = MaterialTheme.colorScheme.primaryContainer,
                    shape = MaterialTheme.shapes.small,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Row(
                        Modifier.padding(horizontal = 12.dp, vertical = 10.dp).fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(msg, style = MaterialTheme.typography.bodySmall, modifier = Modifier.weight(1f))
                        TextButton(onClick = { message = null }) { Text("OK") }
                    }
                }
            }
        }
    }
}

@Composable
private fun DetailRow(label: String, value: String) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(
            "$label:",
            style = MaterialTheme.typography.labelSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.width(68.dp),
        )
        Text(
            value,
            style = MaterialTheme.typography.bodySmall,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
    }
}

@Composable
private fun SettingSwitchRow(label: String, checked: Boolean, onCheckedChange: (Boolean) -> Unit) {
    Row(
        Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(label, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
        Switch(checked = checked, onCheckedChange = onCheckedChange)
    }
}
