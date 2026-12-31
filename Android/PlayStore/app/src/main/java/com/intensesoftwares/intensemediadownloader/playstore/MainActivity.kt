package com.intensesoftwares.intensemediadownloader.playstore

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
import com.intensesoftwares.intensemediadownloader.playstore.deviceconnect.TransferQueueItem
import com.intensesoftwares.intensemediadownloader.playstore.deviceconnect.TransferStatus
import com.intensesoftwares.intensemediadownloader.playstore.ui.screens.DeviceConnectScreen
import com.intensesoftwares.intensemediadownloader.playstore.ui.screens.HomeScreen
import com.intensesoftwares.intensemediadownloader.playstore.ui.screens.QueueScreen
import com.intensesoftwares.intensemediadownloader.playstore.ui.screens.SettingsScreen
import com.intensesoftwares.intensemediadownloader.playstore.ui.screens.ToolsScreen
import com.intensesoftwares.intensemediadownloader.playstore.ui.theme.PlayStoreBackdrop
import com.intensesoftwares.intensemediadownloader.playstore.ui.theme.PlayStoreTheme
import com.intensesoftwares.intensemediadownloader.playstore.ui.theme.isDarkMode
import com.intensesoftwares.intensemediadownloader.playstore.ui.theme.isLiquidGlass
import com.intensesoftwares.intensemediadownloader.playstore.ui.theme.playStoreDialogColor
import com.intensesoftwares.intensemediadownloader.playstore.ui.theme.playStoreNavBarColor
import kotlinx.coroutines.launch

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
                    PlayStoreShell(
                        app = app,
                        themeMode = themeMode,
                        onThemeChanged = { next ->
                            themeMode = next
                            app.prefs.themeMode = next
                        },
                        incomingUrl = sharedUrl.value,
                        onConsumed = { sharedUrl.value = null },
                        onCheckInAppReview = {
                            PlayStoreReviewHelper.maybeRequestInAppReview(this@MainActivity, app.prefs)
                        },
                        onOpenAppSettings = {
                            runCatching {
                                startActivity(
                                    Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS).apply {
                                        data = Uri.fromParts("package", packageName, null)
                                        addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                                    },
                                )
                            }
                        },
                        isPermDeniedForever = {
                            Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
                                !app.notifications.hasPermission() &&
                                app.prefs.notificationPermissionRequestedOnce &&
                                !ActivityCompat.shouldShowRequestPermissionRationale(this@MainActivity, Manifest.permission.POST_NOTIFICATIONS)
                        },
                    )
                }
            }
        }
    }

    override fun onStart() {
        super.onStart()
        (application as PlayStoreApp).deviceConnect.startIfEnabled()
    }

    override fun onStop() {
        super.onStop()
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

@Composable
private fun PlayStoreShell(
    app: PlayStoreApp,
    themeMode: String,
    onThemeChanged: (String) -> Unit,
    incomingUrl: String?,
    onConsumed: () -> Unit,
    onCheckInAppReview: () -> Unit,
    onOpenAppSettings: () -> Unit,
    isPermDeniedForever: () -> Boolean,
) {
    val scope = rememberCoroutineScope()
    val jobs by app.jobs.collectAsState()
    val dcSnap by app.deviceConnect.snapshot.collectAsState()
    val liquid = isLiquidGlass(themeMode)

    var tab by remember { mutableIntStateOf(0) }
    var sendItems by remember { mutableStateOf<List<TransferQueueItem>?>(null) }
    var sendLabel by remember { mutableStateOf("") }
    var sendStatus by remember { mutableStateOf<String?>(null) }
    var reviewTransferId by remember { mutableStateOf<String?>(null) }

    var hasNotifPerm by remember { mutableStateOf(app.notifications.hasPermission()) }
    var notifPermanentDenied by remember { mutableStateOf(isPermDeniedForever()) }
    var showStartupRationale by remember {
        mutableStateOf(
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
                !hasNotifPerm &&
                !app.prefs.notificationPromptShown,
        )
    }

    val lifecycleOwner = LocalLifecycleOwner.current
    DisposableEffect(lifecycleOwner) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) {
                hasNotifPerm = app.notifications.hasPermission()
                notifPermanentDenied = isPermDeniedForever()
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }

    val notifPermLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        app.prefs.notificationPermissionRequestedOnce = true
        hasNotifPerm = granted || app.notifications.hasPermission()
        notifPermanentDenied = isPermDeniedForever()
        app.notifications.ensureChannels()
    }

    LaunchedEffect(incomingUrl) {
        if (!incomingUrl.isNullOrBlank()) tab = 0
    }

    val completedJobsCount = remember(jobs) { jobs.count { it.status == com.intensesoftwares.intensemediadownloader.playstore.model.JobStatus.COMPLETED } }
    LaunchedEffect(completedJobsCount, showStartupRationale, dcSnap.pendingPairings.size) {
        if (completedJobsCount > 0 && !showStartupRationale && dcSnap.pendingPairings.isEmpty()) {
            onCheckInAppReview()
        }
    }

    Scaffold(
        containerColor = if (liquid) Color.Transparent else MaterialTheme.colorScheme.background,
        bottomBar = {
            NavigationBar(
                containerColor = playStoreNavBarColor(),
                modifier = if (liquid) Modifier.border(0.5.dp, Color(0x2BFFFFFF)) else Modifier,
            ) {
                NavigationBarItem(selected = tab == 0, onClick = { tab = 0 }, icon = { Icon(Icons.Outlined.Download, null) }, label = { Text("Home") })
                NavigationBarItem(selected = tab == 1, onClick = { tab = 1 }, icon = { Icon(Icons.Outlined.Queue, null) }, label = { Text("Queue") })
                NavigationBarItem(selected = tab == 2, onClick = { tab = 2 }, icon = { Icon(Icons.Outlined.Build, null) }, label = { Text("Tools") })
                NavigationBarItem(selected = tab == 3, onClick = { tab = 3 }, icon = { Icon(Icons.Outlined.Devices, null) }, label = { Text("Devices") })
                NavigationBarItem(selected = tab == 4, onClick = { tab = 4 }, icon = { Icon(Icons.Outlined.Settings, null) }, label = { Text("Settings") })
            }
        },
    ) { padding ->
        Box(Modifier.fillMaxSize().padding(padding)) {
            when (tab) {
                0 -> HomeScreen(
                    app = app,
                    jobs = jobs,
                    incomingUrl = incomingUrl,
                    onConsumed = onConsumed,
                    onOpenDownloads = { tab = 1 },
                    onSendToDevice = { items, label ->
                        sendItems = items
                        sendLabel = label
                        sendStatus = null
                    },
                )
                1 -> QueueScreen(
                    app = app,
                    jobs = jobs,
                    onSendToDevice = { items, label ->
                        sendItems = items
                        sendLabel = label
                        sendStatus = null
                    },
                )
                2 -> ToolsScreen(app = app)
                3 -> DeviceConnectScreen(app = app, snapshot = dcSnap) { tid -> reviewTransferId = tid }
                4 -> SettingsScreen(
                    app = app,
                    themeMode = themeMode,
                    onThemeChanged = onThemeChanged,
                    hasNotificationPermission = hasNotifPerm,
                    notificationPermanentlyDenied = notifPermanentDenied,
                    onRequestNotificationPermission = {
                        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                            app.prefs.notificationPromptShown = true
                            notifPermLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
                        }
                    },
                    onOpenAppSettings = onOpenAppSettings,
                )
            }
        }
    }

    if (showStartupRationale && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
        AlertDialog(
            containerColor = playStoreDialogColor(),
            onDismissRequest = {
                app.prefs.notificationPromptShown = true
                showStartupRationale = false
            },
            title = { Text("Enable notifications?") },
            text = { Text("Allow notifications to see download progress, completed files, failures, and Device Connect alerts. You can still use the app if you decline.") },
            confirmButton = {
                Button(onClick = {
                    app.prefs.notificationPromptShown = true
                    showStartupRationale = false
                    notifPermLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
                }) { Text("Allow") }
            },
            dismissButton = {
                TextButton(onClick = {
                    app.prefs.notificationPromptShown = true
                    showStartupRationale = false
                }) { Text("Not now") }
            },
        )
    }

    val incomingPair = dcSnap.pendingPairings.firstOrNull { it.direction == "incoming" }
    val outgoingPair = dcSnap.pendingPairings.firstOrNull { it.direction == "outgoing" }
    if (incomingPair != null) {
        AlertDialog(
            containerColor = playStoreDialogColor(),
            onDismissRequest = { app.deviceConnect.respondToPairing(incomingPair.requestId, false) },
            title = { Text("Confirm pairing") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("${incomingPair.peerDeviceName} wants to pair with Intense Media Downloader.")
                    Text("${incomingPair.sasCode.take(3)} ${incomingPair.sasCode.drop(3)}", style = MaterialTheme.typography.headlineMedium, fontFamily = FontFamily.Monospace, fontWeight = FontWeight.Bold)
                    Text("ID: ${incomingPair.peerDeviceId} · Key: ${incomingPair.peerFingerprint}", style = MaterialTheme.typography.labelSmall, fontFamily = FontFamily.Monospace)
                }
            },
            confirmButton = { Button(onClick = { app.deviceConnect.respondToPairing(incomingPair.requestId, true) }) { Text("Accept") } },
            dismissButton = { TextButton(onClick = { app.deviceConnect.respondToPairing(incomingPair.requestId, false) }) { Text("Reject") } },
        )
    } else if (outgoingPair != null) {
        AlertDialog(
            containerColor = playStoreDialogColor(),
            onDismissRequest = {},
            title = { Text("Verify pairing code") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Confirm this 6-digit code matches ${outgoingPair.peerDeviceName}:")
                    Text("${outgoingPair.sasCode.take(3)} ${outgoingPair.sasCode.drop(3)}", style = MaterialTheme.typography.headlineMedium, fontFamily = FontFamily.Monospace, fontWeight = FontWeight.Bold)
                }
            },
            confirmButton = {},
        )
    }

    val awaitingTx = reviewTransferId?.let { id -> dcSnap.incomingTransfers.firstOrNull { it.transferId == id && it.status == TransferStatus.AWAITING_APPROVAL } }
        ?: dcSnap.incomingTransfers.firstOrNull { it.status == TransferStatus.AWAITING_APPROVAL }
    if (awaitingTx != null && incomingPair == null && outgoingPair == null && !showStartupRationale) {
        AlertDialog(
            containerColor = playStoreDialogColor(),
            onDismissRequest = { reviewTransferId = null },
            title = { Text("Incoming links") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text("Sender: ${awaitingTx.peerDeviceName}")
                    Text("Items: ${awaitingTx.itemCount}")
                    awaitingTx.items.take(5).forEach { it -> Text("• ${it.title ?: it.url}", style = MaterialTheme.typography.bodySmall, maxLines = 1) }
                }
            },
            confirmButton = {
                Button(onClick = {
                    app.acceptIncomingTransfer(awaitingTx.transferId)
                    reviewTransferId = null
                    tab = 1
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

    sendItems?.let { itemsToSend ->
        AlertDialog(
            containerColor = playStoreDialogColor(),
            onDismissRequest = { sendItems = null },
            title = { Text("Send to paired device") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("${itemsToSend.size} link(s) from $sendLabel", style = MaterialTheme.typography.bodySmall)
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
                                            when {
                                                dev.requiresRepair -> "Re-pair required"
                                                dev.online -> "${dev.deviceType} · Online"
                                                else -> "Offline"
                                            },
                                            style = MaterialTheme.typography.bodySmall,
                                        )
                                    }
                                    Button(
                                        enabled = dev.online && !dev.requiresRepair,
                                        onClick = {
                                            scope.launch {
                                                val res = app.deviceConnect.sendQueue(dev.deviceId, itemsToSend)
                                                sendStatus = res.fold(
                                                    { "Sent ${it.itemCount} link(s) to ${dev.deviceName}." },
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
            confirmButton = { TextButton(onClick = { sendItems = null }) { Text("Close") } },
        )
    }
}
