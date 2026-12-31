package com.intensesoftwares.intensemediadownloader.playstore

import android.Manifest
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.dp
import com.intensesoftwares.intensemediadownloader.playstore.data.PairedWindowsDevice
import com.intensesoftwares.intensemediadownloader.playstore.engine.DirectDownloadService
import com.intensesoftwares.intensemediadownloader.playstore.engine.DirectPreview
import com.intensesoftwares.intensemediadownloader.playstore.engine.LinkAnalysis
import com.intensesoftwares.intensemediadownloader.playstore.engine.LinkClassifier
import com.intensesoftwares.intensemediadownloader.playstore.engine.LocalSupportStatus
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

class MainActivity : ComponentActivity() {
    private val sharedUrl = mutableStateOf<String?>(null)

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        readShare(intent)
        val app = application as PlayStoreApp

        setContent {
            val dark = when (app.prefs.themeMode) {
                "dark" -> true
                "light" -> false
                else -> isSystemInDarkTheme()
            }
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
            val colors = if (dark) {
                darkColorScheme(
                    primary = Color(0xFF5D78FF),
                    background = Color(0xFF13161C),
                    surface = Color(0xFF1C2129),
                    onBackground = Color(0xFFE7ECF3),
                    onSurface = Color(0xFFE7ECF3),
                )
            } else {
                lightColorScheme(
                    primary = Color(0xFF3159CF),
                    background = Color(0xFFF2F4F8),
                    surface = Color.White,
                    onBackground = Color(0xFF1A202C),
                    onSurface = Color(0xFF1A202C),
                )
            }
            MaterialTheme(colorScheme = colors) {
                PlayStoreMainScreen(app = app, incomingUrl = sharedUrl.value) { sharedUrl.value = null }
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

@Composable
private fun PlayStoreMainScreen(
    app: PlayStoreApp,
    incomingUrl: String?,
    onConsumed: () -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val progress by app.progress.collectAsState()
    var tab by remember { mutableIntStateOf(0) }
    var linkText by remember { mutableStateOf("") }
    var analysis by remember { mutableStateOf<LinkAnalysis?>(null) }
    var preview by remember { mutableStateOf<DirectPreview?>(null) }
    var message by remember { mutableStateOf<String?>(null) }
    var paired by remember { mutableStateOf(app.prefs.loadPaired()) }
    var winId by remember { mutableStateOf("") }
    var winPin by remember { mutableStateOf("") }
    var winHost by remember { mutableStateOf("") }
    var sasDisplay by remember { mutableStateOf<String?>(null) }

    val notifPerm = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        app.notifications.ensureChannels()
    }

    LaunchedEffect(incomingUrl) {
        if (!incomingUrl.isNullOrBlank()) {
            linkText = incomingUrl
            analysis = LinkClassifier.analyze(incomingUrl)
            onConsumed()
        }
    }

    Scaffold(
        bottomBar = {
            NavigationBar {
                NavigationBarItem(selected = tab == 0, onClick = { tab = 0 }, icon = { Icon(Icons.Outlined.Link, null) }, label = { Text("Link") })
                NavigationBarItem(selected = tab == 1, onClick = { tab = 1 }, icon = { Icon(Icons.Outlined.Devices, null) }, label = { Text("Connect") })
                NavigationBarItem(selected = tab == 2, onClick = { tab = 2 }, icon = { Icon(Icons.Outlined.Settings, null) }, label = { Text("Settings") })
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
                    Text("Intense Link Downloader", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold)
                    Text(
                        "Save publicly accessible HTTPS files and non-DRM playlists you have permission to download, or send links over local Wi-Fi to your paired Windows PC.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    OutlinedTextField(
                        value = linkText,
                        onValueChange = { linkText = it },
                        label = { Text("Paste URL") },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), modifier = Modifier.fillMaxWidth()) {
                        OutlinedButton(
                            onClick = {
                                val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                                cm.primaryClip?.getItemAt(0)?.coerceToText(context)?.toString()?.let { linkText = it }
                            },
                            modifier = Modifier.weight(1f),
                        ) { Text("Paste") }
                        Button(
                            enabled = linkText.isNotBlank(),
                            onClick = {
                                val res = LinkClassifier.analyze(linkText)
                                analysis = res
                                preview = null
                                message = null
                                if (res.status == LocalSupportStatus.DIRECT_FILE || res.status == LocalSupportStatus.OPEN_HLS_STREAM) {
                                    scope.launch {
                                        val prev = withContext(Dispatchers.IO) { app.engine.inspect(res.url) }
                                        prev.onSuccess { preview = it }.onFailure { message = it.message }
                                    }
                                }
                            },
                            modifier = Modifier.weight(1f),
                        ) { Text("Process") }
                    }

                    analysis?.let { a ->
                        ElevatedCard(Modifier.fillMaxWidth()) {
                            Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                Text(a.label, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                                Text(a.explanation, style = MaterialTheme.typography.bodySmall)
                                preview?.let { p ->
                                    Text("File: ${p.fileName} (${p.contentType.ifBlank { "unknown type" }})", style = MaterialTheme.typography.labelSmall)
                                    if (p.isDrmHls) {
                                        Text(
                                            "Encrypted or DRM-protected HLS streams cannot be downloaded by this app.",
                                            style = MaterialTheme.typography.bodySmall,
                                            color = MaterialTheme.colorScheme.error,
                                        )
                                    }
                                }
                                if ((a.status == LocalSupportStatus.DIRECT_FILE || a.status == LocalSupportStatus.OPEN_HLS_STREAM) && preview?.isDrmHls != true) {
                                    Button(onClick = { DirectDownloadService.start(context, a.url) }, modifier = Modifier.fillMaxWidth()) {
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
                                        ) { Text("Send to ${dev.deviceName} (Windows)") }
                                    }
                                }
                            }
                        }
                    }

                    if (progress.status.isNotBlank()) {
                        ElevatedCard(Modifier.fillMaxWidth()) {
                            Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                Text(progress.status, style = MaterialTheme.typography.bodySmall)
                                if (progress.percent in 1..99) {
                                    LinearProgressIndicator(progress = { progress.percent / 100f }, modifier = Modifier.fillMaxWidth())
                                }
                            }
                        }
                    }
                }

                1 -> {
                    Text("Connect to Windows", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold)
                    Text(
                        "Pair with Intense Media Downloader on Windows over your local Wi-Fi network. Both devices must be open on the same Wi-Fi. No cloud account is used.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Text("This phone ID: ${app.prefs.deviceId.orEmpty()}", fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.labelMedium)
                    OutlinedTextField(value = winId, onValueChange = { winId = it }, label = { Text("Windows Device ID") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                    OutlinedTextField(value = winHost, onValueChange = { winHost = it }, label = { Text("Windows Local IP (e.g. 192.168.1.10)") }, singleLine = true, modifier = Modifier.fillMaxWidth())
                    OutlinedTextField(
                        value = winPin,
                        onValueChange = { winPin = it.filter(Char::isDigit).take(12) },
                        label = { Text("Device PIN") },
                        visualTransformation = PasswordVisualTransformation(),
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                    Button(
                        enabled = winId.isNotBlank() && winHost.isNotBlank() && winPin.length >= 6,
                        onClick = {
                            scope.launch {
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
                            }
                        },
                        modifier = Modifier.fillMaxWidth(),
                    ) { Text("Pair with Windows") }
                    sasDisplay?.let { code ->
                        Surface(color = MaterialTheme.colorScheme.primaryContainer, modifier = Modifier.fillMaxWidth()) {
                            Text("Confirm code on Windows: ${code.take(3)} ${code.drop(3)}", Modifier.padding(12.dp), fontFamily = FontFamily.Monospace)
                        }
                    }
                    paired.forEach { dev ->
                        ElevatedCard(Modifier.fillMaxWidth()) {
                            Row(Modifier.padding(12.dp).fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                                Column {
                                    Text(dev.deviceName, fontWeight = FontWeight.Medium)
                                    Text(dev.deviceId, style = MaterialTheme.typography.labelSmall, fontFamily = FontFamily.Monospace)
                                }
                                TextButton(onClick = {
                                    app.prefs.savePaired(app.prefs.loadPaired().filterNot { it.deviceId == dev.deviceId })
                                    paired = app.prefs.loadPaired()
                                }) { Text("Remove") }
                            }
                        }
                    }
                }

                2 -> {
                    Text("Settings & Privacy", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold)
                    if (!app.notifications.hasPermission()) {
                        Button(onClick = {
                            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                                notifPerm.launch(Manifest.permission.POST_NOTIFICATIONS)
                            }
                        }) { Text("Allow Notifications") }
                    }
                    OutlinedButton(onClick = { app.notifications.openChannelSettings() }) { Text("Android Notification Channels") }
                    OutlinedButton(onClick = {
                        app.notifications.previewSound().onFailure { message = it.message }
                    }) { Text("Preview Notification Sound") }
                    ElevatedCard(Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            Text("Privacy & Play Store Disclosure", style = MaterialTheme.typography.titleSmall)
                            Text("• Version: ${BuildConfig.VERSION_NAME} (Play Store Edition)", style = MaterialTheme.typography.bodySmall)
                            Text("• Application ID: ${BuildConfig.APPLICATION_ID}", style = MaterialTheme.typography.bodySmall)
                            Text("• What it saves locally: Direct publicly accessible HTTPS files and non-DRM HLS playlists you have permission to save.", style = MaterialTheme.typography.bodySmall)
                            Text("• Data safety: No ads, no analytics, no accounts, no cloud servers. Optional Device Connect sends links directly to your paired Windows PC over local Wi-Fi.", style = MaterialTheme.typography.bodySmall)
                            Text("• Permissions: Internet, Network State, Foreground Service (active downloads), Notifications (optional).", style = MaterialTheme.typography.bodySmall)
                        }
                    }
                }
            }

            message?.let { msg ->
                Surface(color = MaterialTheme.colorScheme.primaryContainer, shape = MaterialTheme.shapes.small, modifier = Modifier.fillMaxWidth()) {
                    Text(msg, Modifier.padding(12.dp), style = MaterialTheme.typography.bodySmall)
                }
            }
        }
    }
}
