package com.intensesoftwares.intensemediadownloader

import android.Manifest
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.border
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.*
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.core.app.ActivityCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.intensesoftwares.intensemediadownloader.deviceconnect.TransferQueueItem
import com.intensesoftwares.intensemediadownloader.deviceconnect.TransferStatus
import com.intensesoftwares.intensemediadownloader.ui.screens.*
import com.intensesoftwares.intensemediadownloader.ui.theme.ImdAppBackground
import com.intensesoftwares.intensemediadownloader.ui.theme.ImdTheme
import com.intensesoftwares.intensemediadownloader.ui.theme.imdDialogContainerColor
import com.intensesoftwares.intensemediadownloader.ui.theme.imdNavBarContainerColor
import com.intensesoftwares.intensemediadownloader.ui.theme.isDarkThemeMode
import com.intensesoftwares.intensemediadownloader.ui.theme.isLiquidGlassTheme
import com.intensesoftwares.intensemediadownloader.updater.AppUpdateCheckResult
import com.intensesoftwares.intensemediadownloader.updater.AppUpdateInfo
import com.intensesoftwares.intensemediadownloader.updater.GitHubAppUpdater
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File

class MainActivity : ComponentActivity() {
    private var sharedTextState = mutableStateOf<String?>(null)

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        extractSharedText(intent)
        val app = application as ImdApplication

        setContent {
            var themeMode by remember { mutableStateOf(app.prefs.themeMode) }
            var currentTab by remember { mutableIntStateOf(0) }
            val jobs by app.jobs.collectAsState()
            val dcSnap by app.deviceConnect.snapshot.collectAsState()
            val sharedUrl by sharedTextState
            val scope = rememberCoroutineScope()

            var sendItems by remember { mutableStateOf<List<TransferQueueItem>?>(null) }
            var sendLabel by remember { mutableStateOf("") }
            var reviewTransferId by remember { mutableStateOf<String?>(null) }
            var sendStatus by remember { mutableStateOf<String?>(null) }

            // GitHub Releases app updater (Uncensored edition only; checks once per foreground session)
            var availableUpdate by remember { mutableStateOf<AppUpdateInfo?>(null) }
            var updateDismissedForTag by remember { mutableStateOf<String?>(null) }
            var updateDownloading by remember { mutableStateOf(false) }
            var updateProgressPct by remember { mutableIntStateOf(0) }
            var updateError by remember { mutableStateOf<String?>(null) }
            var downloadedUpdateApk by remember { mutableStateOf<File?>(null) }
            var updateCancelled by remember { mutableStateOf(false) }

            var hasNotifPermission by remember { mutableStateOf(app.notifications.hasNotificationPermission()) }
            var notifPermanentlyDenied by remember {
                mutableStateOf(
                    Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
                        !hasNotifPermission &&
                        app.prefs.notificationPermissionRequestedOnce &&
                        !ActivityCompat.shouldShowRequestPermissionRationale(this@MainActivity, Manifest.permission.POST_NOTIFICATIONS),
                )
            }
            var showStartupNotifRationale by remember {
                mutableStateOf(
                    Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
                        !hasNotifPermission &&
                        !app.prefs.notificationPromptShown,
                )
            }

            fun refreshNotifState() {
                val granted = app.notifications.hasNotificationPermission()
                hasNotifPermission = granted
                notifPermanentlyDenied = Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
                    !granted &&
                    app.prefs.notificationPermissionRequestedOnce &&
                    !ActivityCompat.shouldShowRequestPermissionRationale(this@MainActivity, Manifest.permission.POST_NOTIFICATIONS)
            }

            val lifecycleOwner = LocalLifecycleOwner.current
            DisposableEffect(lifecycleOwner) {
                val observer = LifecycleEventObserver { _, event ->
                    if (event == Lifecycle.Event.ON_RESUME) {
                        refreshNotifState()
                    }
                    if (event == Lifecycle.Event.ON_START) {
                        scope.launch {
                            val res = withContext(Dispatchers.IO) { GitHubAppUpdater.checkForUpdate(force = false) }
                            if (res is AppUpdateCheckResult.UpdateAvailable && res.info.tagName != updateDismissedForTag) {
                                availableUpdate = res.info
                                updateError = null
                            }
                        }
                    }
                }
                lifecycleOwner.lifecycle.addObserver(observer)
                onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
            }

            val notifPermissionLauncher = rememberLauncherForActivityResult(
                ActivityResultContracts.RequestPermission(),
            ) { granted ->
                app.prefs.notificationPermissionRequestedOnce = true
                if (granted && !hasNotifPermission) {
                    app.notifications.ensureChannels()
                }
                refreshNotifState()
            }

            fun openAppSettings() {
                val intent = Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS).apply {
                    data = Uri.fromParts("package", packageName, null)
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                }
                runCatching { startActivity(intent) }
            }

            val systemDark = isSystemInDarkTheme()
            val isDark = isDarkThemeMode(themeMode, systemDark)
            SideEffect {
                val barStyle = if (isDark) {
                    SystemBarStyle.dark(android.graphics.Color.TRANSPARENT)
                } else {
                    SystemBarStyle.light(
                        android.graphics.Color.TRANSPARENT,
                        android.graphics.Color.TRANSPARENT,
                    )
                }
                enableEdgeToEdge(statusBarStyle = barStyle, navigationBarStyle = barStyle)
            }

            ImdTheme(themeMode = themeMode) {
                ImdAppBackground {
                    Scaffold(
                        containerColor = if (isLiquidGlassTheme(themeMode)) Color.Transparent else MaterialTheme.colorScheme.background,
                        bottomBar = {
                            NavigationBar(
                                containerColor = imdNavBarContainerColor(),
                                modifier = if (isLiquidGlassTheme(themeMode)) {
                                    Modifier.border(0.5.dp, Color(0x2BFFFFFF))
                                } else {
                                    Modifier
                                },
                            ) {
                                NavigationBarItem(selected = currentTab == 0, onClick = { currentTab = 0 }, icon = { Icon(Icons.Outlined.Download, null) }, label = { Text("Home") })
                                NavigationBarItem(selected = currentTab == 1, onClick = { currentTab = 1 }, icon = { Icon(Icons.Outlined.Queue, null) }, label = { Text("Queue") })
                                NavigationBarItem(selected = currentTab == 2, onClick = { currentTab = 2 }, icon = { Icon(Icons.Outlined.Build, null) }, label = { Text("Tools") })
                                NavigationBarItem(selected = currentTab == 3, onClick = { currentTab = 3 }, icon = { Icon(Icons.Outlined.Devices, null) }, label = { Text("Devices") })
                                NavigationBarItem(selected = currentTab == 4, onClick = { currentTab = 4 }, icon = { Icon(Icons.Outlined.Settings, null) }, label = { Text("Settings") })
                            }
                        },
                    ) { padding ->
                    Box(Modifier.fillMaxSize().padding(padding)) {
                        when (currentTab) {
                            0 -> HomeScreen(
                                app = app,
                                sharedUrl = sharedUrl,
                                onSharedUrlConsumed = { sharedTextState.value = null },
                                onQueued = { currentTab = 1 },
                                onSendToDevice = { items, label ->
                                    sendItems = items
                                    sendLabel = label
                                    sendStatus = null
                                },
                                availableAppUpdate = availableUpdate?.takeIf { it.tagName != updateDismissedForTag },
                                onOpenAppUpdate = { updateDismissedForTag = null },
                            )
                            1 -> QueueScreen(app, jobs) { items, label ->
                                sendItems = items
                                sendLabel = label
                                sendStatus = null
                            }
                            2 -> ToolsScreen(app)
                            3 -> DeviceConnectScreen(app, dcSnap) { tid -> reviewTransferId = tid }
                            4 -> SettingsScreen(
                                app = app,
                                themeMode = themeMode,
                                onThemeChanged = {
                                    themeMode = it
                                    app.prefs.themeMode = it
                                },
                                hasNotificationPermission = hasNotifPermission,
                                notificationPermanentlyDenied = notifPermanentlyDenied,
                                onRequestNotificationPermission = {
                                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                                        app.prefs.notificationPromptShown = true
                                        notifPermissionLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
                                    }
                                },
                                onOpenAppSettings = { openAppSettings() },
                            )
                        }
                    }
                }

                // First-launch notification permission explanation (Android 13+ only, shown once).
                if (showStartupNotifRationale && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    AlertDialog(
                        containerColor = imdDialogContainerColor(),
                        onDismissRequest = {
                            app.prefs.notificationPromptShown = true
                            showStartupNotifRationale = false
                        },
                        title = { Text("Enable notifications?") },
                        text = {
                            Text(
                                "${getString(R.string.app_name)} uses notifications to show download progress, completed queues, failures, and incoming Device Connect requests. You can still use the app if you decline.",
                            )
                        },
                        confirmButton = {
                            Button(
                                onClick = {
                                    app.prefs.notificationPromptShown = true
                                    showStartupNotifRationale = false
                                    notifPermissionLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
                                },
                            ) { Text("Allow") }
                        },
                        dismissButton = {
                            TextButton(
                                onClick = {
                                    app.prefs.notificationPromptShown = true
                                    showStartupNotifRationale = false
                                },
                            ) { Text("Not now") }
                        },
                    )
                }

                // Incoming or outgoing pairing SAS confirmation dialog
                val incomingPair = dcSnap.pendingPairings.firstOrNull { it.direction == "incoming" }
                val outgoingPair = dcSnap.pendingPairings.firstOrNull { it.direction == "outgoing" }
                if (incomingPair != null) {
                    AlertDialog(
                        containerColor = imdDialogContainerColor(),
                        onDismissRequest = { app.deviceConnect.respondToPairing(incomingPair.requestId, false) },
                        title = { Text("Confirm device pairing") },
                        text = {
                            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                Text("${incomingPair.peerDeviceName} (${incomingPair.peerDeviceType}) wants to pair with ${getString(R.string.app_name)}.")
                                Text(
                                    "${incomingPair.sasCode.take(3)} ${incomingPair.sasCode.drop(3)}",
                                    style = MaterialTheme.typography.headlineMedium,
                                    fontFamily = FontFamily.Monospace,
                                    fontWeight = FontWeight.Bold,
                                )
                                Text("ID: ${incomingPair.peerDeviceId} · Key: ${incomingPair.peerFingerprint}", style = MaterialTheme.typography.labelSmall, fontFamily = FontFamily.Monospace)
                                Text("Only accept if this 6-digit code matches the other device.", style = MaterialTheme.typography.bodySmall)
                            }
                        },
                        confirmButton = {
                            Button(onClick = { app.deviceConnect.respondToPairing(incomingPair.requestId, true) }) { Text("Accept") }
                        },
                        dismissButton = {
                            TextButton(onClick = { app.deviceConnect.respondToPairing(incomingPair.requestId, false) }) { Text("Reject") }
                        },
                    )
                } else if (outgoingPair != null) {
                    AlertDialog(
                        containerColor = imdDialogContainerColor(),
                        onDismissRequest = {},
                        title = { Text("Verify pairing code") },
                        text = {
                            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                Text("Confirm this 6-digit code matches ${outgoingPair.peerDeviceName}:")
                                Text(
                                    "${outgoingPair.sasCode.take(3)} ${outgoingPair.sasCode.drop(3)}",
                                    style = MaterialTheme.typography.headlineMedium,
                                    fontFamily = FontFamily.Monospace,
                                    fontWeight = FontWeight.Bold,
                                )
                                Text("Waiting for acceptance on ${outgoingPair.peerDeviceName}…", style = MaterialTheme.typography.bodySmall)
                            }
                        },
                        confirmButton = {},
                    )
                }

                // Incoming queue transfer review dialog
                val awaitingTx = reviewTransferId?.let { id -> dcSnap.incomingTransfers.firstOrNull { it.transferId == id && it.status == TransferStatus.AWAITING_APPROVAL } }
                    ?: dcSnap.incomingTransfers.firstOrNull { it.status == TransferStatus.AWAITING_APPROVAL }
                if (awaitingTx != null && incomingPair == null && outgoingPair == null && !showStartupNotifRationale) {
                    AlertDialog(
                        containerColor = imdDialogContainerColor(),
                        onDismissRequest = { reviewTransferId = null },
                        title = { Text("Incoming download queue") },
                        text = {
                            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                Text("Sender: ${awaitingTx.peerDeviceName}")
                                Text("Items: ${awaitingTx.itemCount}")
                                awaitingTx.items.take(5).forEach { it ->
                                    Text("• ${it.title ?: it.url}", style = MaterialTheme.typography.bodySmall, maxLines = 1)
                                }
                            }
                        },
                        confirmButton = {
                            Button(onClick = {
                                app.acceptIncomingTransfer(awaitingTx.transferId)
                                reviewTransferId = null
                                currentTab = 1
                            }) { Text("Accept") }
                        },
                        dismissButton = {
                            TextButton(onClick = {
                                app.deviceConnect.markIncomingDecision(awaitingTx.transferId, TransferStatus.REJECTED, "Rejected by user.", 0)
                                reviewTransferId = null
                            }) { Text("Reject") }
                        },
                    )
                }

                // GitHub Releases Update Dialog (Uncensored edition only; never silent install)
                val upd = availableUpdate?.takeIf { it.tagName != updateDismissedForTag }
                if (upd != null && incomingPair == null && outgoingPair == null && !showStartupNotifRationale && awaitingTx == null) {
                    AlertDialog(
                        containerColor = imdDialogContainerColor(),
                        onDismissRequest = {
                            if (!updateDownloading) updateDismissedForTag = upd.tagName
                        },
                        title = { Text("Update available: v${upd.versionName}") },
                        text = {
                            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                Text(
                                    "Current: v${BuildConfig.VERSION_NAME} → Available: v${upd.versionName}",
                                    style = MaterialTheme.typography.labelLarge,
                                )
                                Text(
                                    "Package: ${upd.apkAsset.name} (${"%.1f".format(upd.apkAsset.sizeBytes / 1048576.0)} MB)",
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                                if (upd.releaseNotes.isNotBlank()) {
                                    Text(
                                        upd.releaseNotes.take(400),
                                        style = MaterialTheme.typography.bodySmall,
                                        maxLines = 8,
                                    )
                                }
                                if (updateDownloading) {
                                    if (updateProgressPct >= 0) {
                                        LinearProgressIndicator(
                                            progress = { updateProgressPct / 100f },
                                            modifier = Modifier.fillMaxWidth(),
                                        )
                                        Text("Downloading & verifying… $updateProgressPct%", style = MaterialTheme.typography.labelSmall)
                                    } else {
                                        LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
                                        Text("Downloading & verifying…", style = MaterialTheme.typography.labelSmall)
                                    }
                                }
                                updateError?.let {
                                    Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                                }
                                if (downloadedUpdateApk != null && !updateDownloading) {
                                    Text(
                                        "Verified package integrity, version code, and signing certificate. Ready to open Android Package Installer.",
                                        style = MaterialTheme.typography.bodySmall,
                                        color = MaterialTheme.colorScheme.primary,
                                    )
                                }
                            }
                        },
                        confirmButton = {
                            val readyApk = downloadedUpdateApk
                            when {
                                updateDownloading -> {
                                    TextButton(onClick = {
                                        updateCancelled = true
                                        GitHubAppUpdater.cancelActiveDownload()
                                    }) { Text("Cancel") }
                                }
                                readyApk != null && readyApk.isFile -> {
                                    Button(onClick = {
                                        if (!GitHubAppUpdater.canRequestPackageInstalls(this@MainActivity)) {
                                            GitHubAppUpdater.openInstallUnknownAppsSettings(this@MainActivity)
                                            updateError = "Enable 'Install unknown apps' for Intense Media Downloader +, then tap Install again."
                                        } else {
                                            GitHubAppUpdater.launchPackageInstaller(this@MainActivity, readyApk)
                                                .onFailure { updateError = it.message ?: "Could not launch Package Installer." }
                                        }
                                    }) { Text("Install") }
                                }
                                else -> {
                                    Button(onClick = {
                                        updateCancelled = false
                                        updateError = null
                                        updateProgressPct = 0
                                        updateDownloading = true
                                        scope.launch {
                                            val res = withContext(Dispatchers.IO) {
                                                GitHubAppUpdater.downloadAndVerifyApk(
                                                    context = this@MainActivity,
                                                    info = upd,
                                                    isCancelled = { updateCancelled },
                                                    onProgress = { pct, _, _ -> updateProgressPct = pct },
                                                )
                                            }
                                            updateDownloading = false
                                            res.onSuccess { apk ->
                                                downloadedUpdateApk = apk
                                            }.onFailure { err ->
                                                updateError = err.message ?: "Update download failed."
                                            }
                                        }
                                    }) { Text(if (updateError != null) "Retry" else "Download update") }
                                }
                            }
                        },
                        dismissButton = {
                            if (!updateDownloading) {
                                TextButton(onClick = { updateDismissedForTag = upd.tagName }) { Text("Later") }
                            }
                        },
                    )
                }

                // Send to Device picker dialog
                if (sendItems != null) {
                    val itemsToSend = sendItems!!
                    AlertDialog(
                        containerColor = imdDialogContainerColor(),
                        onDismissRequest = { sendItems = null },
                        title = { Text("Send queue to device") },
                        text = {
                            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                Text("${itemsToSend.size} item(s) from $sendLabel", style = MaterialTheme.typography.bodySmall)
                                if (!dcSnap.running) {
                                    Text("Enable Device Connect in the Devices tab first.", color = MaterialTheme.colorScheme.error)
                                } else if (dcSnap.pairedDevices.isEmpty()) {
                                    Text("No paired devices yet. Pair a PC or phone in the Devices tab.")
                                } else {
                                    dcSnap.pairedDevices.forEach { dev ->
                                        OutlinedCard(Modifier.fillMaxWidth()) {
                                            Row(Modifier.padding(10.dp).fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                                                Column(Modifier.weight(1f)) {
                                                    Text(dev.deviceName, fontWeight = FontWeight.Medium)
                                                    Text(
                                                        if (dev.requiresRepair) "Re-pair required" else if (dev.online) "${dev.deviceType} · Online" else "Offline — IMD must be open",
                                                        style = MaterialTheme.typography.bodySmall,
                                                    )
                                                }
                                                Button(
                                                    enabled = dev.online && !dev.requiresRepair,
                                                    onClick = {
                                                        scope.launch {
                                                            val res = app.deviceConnect.sendQueue(dev.deviceId, itemsToSend)
                                                            sendStatus = res.fold(
                                                                { "Sent ${it.itemCount} item(s) to ${dev.deviceName}." },
                                                                { it.message ?: "Transfer failed." },
                                                            )
                                                        }
                                                    },
                                                ) { Text("Send") }
                                            }
                                        }
                                    }
                                }
                                sendStatus?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.primary) }
                            }
                        },
                        confirmButton = {
                            TextButton(onClick = { sendItems = null }) { Text("Close") }
                        },
                    )
                }
                }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        extractSharedText(intent)
    }

    private fun extractSharedText(intent: Intent?) {
        if (intent?.action == Intent.ACTION_SEND && intent.type == "text/plain") {
            intent.getStringExtra(Intent.EXTRA_TEXT)?.let { sharedTextState.value = it }
        }
    }
}
