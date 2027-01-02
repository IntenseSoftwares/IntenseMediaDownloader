package com.intensesoftwares.intensemediadownloader.ui.screens

import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.intensesoftwares.intensemediadownloader.BuildConfig
import com.intensesoftwares.intensemediadownloader.ImdApplication
import com.intensesoftwares.intensemediadownloader.R
import com.intensesoftwares.intensemediadownloader.model.NotificationPreferences
import com.intensesoftwares.intensemediadownloader.model.NotificationSoundChoice
import com.intensesoftwares.intensemediadownloader.notify.NotificationHelper
import com.intensesoftwares.intensemediadownloader.ui.theme.ImdCard
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private const val WINDOWS_RELEASES_URL =
    "https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest"
private const val PLAY_STORE_GROUP_URL =
    "https://groups.google.com/g/intensemediadownloader"
private const val PLAY_STORE_TESTING_URL =
    "https://play.google.com/apps/testing/com.intensesoftwares.intensemediadownloader"
private const val PLAY_STORE_LISTING_URL =
    "https://play.google.com/store/apps/details?id=com.intensesoftwares.intensemediadownloader"

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun SettingsScreen(
    app: ImdApplication,
    themeMode: String,
    onThemeChanged: (String) -> Unit,
    hasNotificationPermission: Boolean,
    notificationPermanentlyDenied: Boolean,
    onRequestNotificationPermission: () -> Unit,
    onOpenAppSettings: () -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var np by remember { mutableStateOf(app.prefs.getNotificationPrefs()) }
    var resourceProfile by remember { mutableStateOf(app.prefs.resourceProfile) }
    var maxConcurrent by remember { mutableIntStateOf(app.prefs.maxConcurrentDownloads) }
    var defaultImgQuality by remember { mutableIntStateOf(app.prefs.defaultImageQuality) }
    var statusMsg by remember { mutableStateOf<String?>(null) }
    var updatingEngine by remember { mutableStateOf(false) }

    fun saveNp(next: NotificationPreferences, recreateChannels: Boolean = false) {
        np = next
        app.prefs.saveNotificationPrefs(next)
        if (recreateChannels) app.notifications.ensureChannels(recreateForNewSound = true)
    }

    fun openExternalUrl(url: String, label: String) {
        runCatching {
            context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        }.onFailure {
            statusMsg = "Could not open $label: no browser app found."
        }
    }

    val soundPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        runCatching {
            context.contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        val name = context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
            ?.use { if (it.moveToFirst()) it.getString(0) else null } ?: "custom_sound"
        saveNp(np.copy(soundChoice = NotificationSoundChoice.CUSTOM, customSoundUri = uri.toString(), customSoundName = name), recreateChannels = true)
        statusMsg = "Imported custom sound: $name (updated notification channels)."
    }

    LazyColumn(
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            Text("Settings", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold)
        }

        item {
            ImdCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Device Resource Profile", style = MaterialTheme.typography.titleMedium)
                    Text(
                        "Controls concurrency on this Android device only (never synced to desktop). Respects Android battery saver and thermal limits.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        listOf(
                            "battery_saver" to "Battery Saver",
                            "balanced" to "Balanced",
                            "performance" to "Performance",
                            "max_throughput" to "Max Throughput",
                        ).forEach { (key, label) ->
                            FilterChip(
                                selected = resourceProfile == key,
                                onClick = {
                                    app.prefs.applyResourceProfile(key)
                                    resourceProfile = app.prefs.resourceProfile
                                    maxConcurrent = app.prefs.maxConcurrentDownloads
                                    statusMsg = "Resource profile set to $label (max $maxConcurrent concurrent downloads)."
                                },
                                label = { Text(label) },
                                modifier = Modifier.heightIn(min = 48.dp),
                            )
                        }
                    }
                    Text(
                        "Active limit: $maxConcurrent concurrent download(s) · Default image quality: $defaultImgQuality (best quality for lossy JPEG/WebP; lossless PNG ignores lossy quality).",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Slider(
                        value = defaultImgQuality.toFloat(),
                        onValueChange = {
                            val q = it.toInt().coerceIn(50, 100)
                            defaultImgQuality = q
                            app.prefs.defaultImageQuality = q
                        },
                        valueRange = 50f..100f,
                    )
                }
            }
        }

        item {
            ImdCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Appearance", style = MaterialTheme.typography.titleMedium)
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
                                modifier = Modifier.heightIn(min = 48.dp),
                            )
                        }
                    }
                    if (themeMode == "liquid_glass") {
                        Text(
                            "Liquid Glass uses a layered radial backdrop with translucent specular-bordered surfaces and a higher-opacity fallback on older Android versions.",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
            }
        }

        item {
            ImdCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text("Notifications & Android Channels", style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
                        AssistChip(
                            onClick = {},
                            label = {
                                Text(
                                    when {
                                        hasNotificationPermission -> "Allowed"
                                        notificationPermanentlyDenied -> "Blocked"
                                        else -> "Denied"
                                    },
                                )
                            },
                        )
                    }
                    if (!hasNotificationPermission) {
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            if (!notificationPermanentlyDenied) {
                                Button(onClick = onRequestNotificationPermission) { Text("Grant Notification Permission") }
                            } else {
                                Button(onClick = onOpenAppSettings) { Text("Open App Settings") }
                            }
                        }
                        Text(
                            if (notificationPermanentlyDenied) {
                                "Notification permission is blocked in Android Settings. Open App Settings to enable alerts."
                            } else {
                                "Grant notification permission to receive download progress, completion, failure, and Device Connect alerts."
                            },
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.error,
                        )
                    }
                    Text(
                        "Android lets you customize or mute each notification channel in System Settings. App preferences do not override Android channel settings.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    SwitchRow("Queue completed", np.notifyQueueComplete) { saveNp(np.copy(notifyQueueComplete = it)) }
                    SwitchRow("Download failed", np.notifyIndividualFailed) { saveNp(np.copy(notifyIndividualFailed = it)) }
                    SwitchRow("Attention required", np.notifyAttention) { saveNp(np.copy(notifyAttention = it)) }
                    SwitchRow("Individual download completed", np.notifyIndividualComplete) { saveNp(np.copy(notifyIndividualComplete = it)) }
                    SwitchRow("App update available", np.notifyAppUpdate) { saveNp(np.copy(notifyAppUpdate = it)) }
                    SwitchRow("External tool updates", np.notifyToolUpdate) { saveNp(np.copy(notifyToolUpdate = it)) }
                    SwitchRow("Device Connect queue received", np.notifyDeviceConnect) { saveNp(np.copy(notifyDeviceConnect = it)) }
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedButton(onClick = { app.notifications.openSystemChannelSettings(NotificationHelper.CH_QUEUE) }) {
                            Text("System Channel Settings")
                        }
                        OutlinedButton(onClick = { app.notifications.notifyEvent("queue_complete", context.getString(R.string.app_name), "Notification channel test succeeded.") }) {
                            Text("Test")
                        }
                    }
                }
            }
        }

        item {
            ImdCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Notification Sounds", style = MaterialTheme.typography.titleMedium)
                    SwitchRow("Enable notification sounds", np.soundEnabled) { saveNp(np.copy(soundEnabled = it), recreateChannels = true) }
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        NotificationSoundChoice.entries.forEach { ch ->
                            FilterChip(
                                selected = np.soundChoice == ch,
                                onClick = {
                                    if (ch == NotificationSoundChoice.CUSTOM && np.customSoundUri == null) {
                                        soundPicker.launch(arrayOf("audio/*"))
                                    } else {
                                        saveNp(np.copy(soundChoice = ch), recreateChannels = true)
                                    }
                                },
                                label = { Text(ch.label.substringBefore(" (")) },
                            )
                        }
                    }
                    np.customSoundName?.let { Text("Custom: $it", style = MaterialTheme.typography.labelSmall) }
                    Text("Preview volume: ${np.soundVolumePercent}%", style = MaterialTheme.typography.bodySmall)
                    Slider(
                        value = np.soundVolumePercent.toFloat(),
                        onValueChange = { saveNp(np.copy(soundVolumePercent = it.toInt())) },
                        valueRange = 0f..100f,
                    )
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Button(onClick = {
                            val res = app.notifications.previewSound(np)
                            statusMsg = res.fold({ "Preview played." }, { it.message ?: "Preview failed." })
                        }) { Text("Preview") }
                        OutlinedButton(onClick = { soundPicker.launch(arrayOf("audio/*")) }) { Text("Import Sound") }
                        TextButton(onClick = {
                            saveNp(NotificationPreferences(), recreateChannels = true)
                            statusMsg = "Notification and sound settings restored to defaults."
                        }) { Text("Defaults") }
                    }
                }
            }
        }

        item {
            ImdCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Media Engine", style = MaterialTheme.typography.titleMedium)
                    Button(
                        enabled = !updatingEngine,
                        onClick = {
                            scope.launch {
                                updatingEngine = true
                                val res = withContext(Dispatchers.IO) { app.ytDlpEngine.updateYtDlp() }
                                statusMsg = res.fold({ "yt-dlp status: $it" }, { "Update failed: ${it.message}" })
                                updatingEngine = false
                            }
                        },
                    ) { Text(if (updatingEngine) "Updating yt-dlp…" else "Update yt-dlp") }
                }
            }
        }

        item {
            ImdCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Other Editions", style = MaterialTheme.typography.titleMedium)
                    Text(
                        "You can also download Intense Media Downloader for Windows (installer & portable ZIP from GitHub Releases), or try the Google Play Store edition on Android.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Button(onClick = { openExternalUrl(WINDOWS_RELEASES_URL, "Windows downloads") }) {
                            Text("Download for Windows")
                        }
                        OutlinedButton(onClick = { openExternalUrl(PLAY_STORE_GROUP_URL, "Google Group") }) {
                            Text("1. Join Group")
                        }
                        OutlinedButton(onClick = { openExternalUrl(PLAY_STORE_TESTING_URL, "Play Store opt-in") }) {
                            Text("2. Opt In")
                        }
                        OutlinedButton(onClick = { openExternalUrl(PLAY_STORE_LISTING_URL, "Google Play Store") }) {
                            Text("3. Play Store")
                        }
                    }
                    Text(
                        "For Play Store access: join the Google Group, opt in on the testing page, wait ~1 minute, then open the Play Store link.",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        }

        item {
            ImdCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text("About & Privacy", style = MaterialTheme.typography.titleMedium)
                    Text("${stringResource(R.string.app_name)} v${BuildConfig.VERSION_NAME}", style = MaterialTheme.typography.bodyMedium)
                    Text("Downloads folder: Internal Storage/Download/IMD/", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Text("Publisher: Intense Softwares · MIT Attribution License", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Text("No ads, no analytics, no accounts, no cloud servers. Only download media you have permission to save.", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            }
        }

        statusMsg?.let { msg ->
            item {
                Surface(color = MaterialTheme.colorScheme.primaryContainer, shape = MaterialTheme.shapes.small, modifier = Modifier.fillMaxWidth()) {
                    Text(msg, Modifier.padding(12.dp), style = MaterialTheme.typography.bodySmall)
                }
            }
        }
    }
}

@Composable
private fun SwitchRow(label: String, checked: Boolean, onCheckedChange: (Boolean) -> Unit) {
    Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(label, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
        Switch(checked = checked, onCheckedChange = onCheckedChange)
    }
}
