package com.intensesoftwares.intensemediadownloader.playstore.ui.screens

import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.OpenInNew
import androidx.compose.material.icons.outlined.ExpandLess
import androidx.compose.material.icons.outlined.ExpandMore
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.intensesoftwares.intensemediadownloader.playstore.BuildConfig
import com.intensesoftwares.intensemediadownloader.playstore.PlayStoreApp
import com.intensesoftwares.intensemediadownloader.playstore.PlayStoreReviewHelper
import com.intensesoftwares.intensemediadownloader.playstore.model.NotificationPreferences
import com.intensesoftwares.intensemediadownloader.playstore.model.NotificationSoundChoice
import com.intensesoftwares.intensemediadownloader.playstore.model.SaveLocationMode
import com.intensesoftwares.intensemediadownloader.playstore.notify.PlayStoreNotifier
import com.intensesoftwares.intensemediadownloader.playstore.ui.theme.GlassCard
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private const val PRIVACY_POLICY_URL =
    "https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/privacy/"
private const val TERMS_CONDITIONS_URL =
    "https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/terms/"
private const val PRODUCT_DOWNLOADS_URL =
    "https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/#downloads"
private const val GITHUB_RELEASES_URL =
    "https://github.com/IntenseSoftwares/IntenseMediaDownloader/releases/latest"
private const val SUPPORT_EMAIL = "contact.intensenetwork@gmail.com"

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun SettingsScreen(
    app: PlayStoreApp,
    themeMode: String,
    onThemeChanged: (String) -> Unit,
    hasNotificationPermission: Boolean,
    notificationPermanentlyDenied: Boolean,
    onRequestNotificationPermission: () -> Unit,
    onOpenAppSettings: () -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var saveLocation by remember { mutableStateOf(app.prefs.saveLocationMode) }
    var resourceProfile by remember { mutableStateOf(app.prefs.resourceProfile) }
    var maxConcurrent by remember { mutableIntStateOf(app.prefs.maxConcurrentDownloads) }
    var defaultImgQuality by remember { mutableIntStateOf(app.prefs.defaultImageQuality) }
    var skipDuplicates by remember { mutableStateOf(app.prefs.skipDuplicateUrls) }
    var np by remember { mutableStateOf(app.prefs.getNotificationPrefs()) }
    var showAdvancedAlerts by remember { mutableStateOf(false) }
    var showAboutDetails by remember { mutableStateOf(false) }
    var updatingEngine by remember { mutableStateOf(false) }
    var statusMsg by remember { mutableStateOf<String?>(null) }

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
        saveNp(
            np.copy(soundChoice = NotificationSoundChoice.CUSTOM, customSoundUri = uri.toString(), customSoundName = name),
            recreateChannels = true,
        )
        statusMsg = "Custom sound: $name"
    }

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        item {
            Text("Settings", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold)
        }

        // 1. Appearance (compact)
        item {
            GlassCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Appearance", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        listOf("system" to "System", "light" to "Light", "dark" to "Dark", "liquid_glass" to "Liquid Glass").forEach { (key, label) ->
                            FilterChip(
                                selected = themeMode == key,
                                onClick = { onThemeChanged(key) },
                                label = { Text(label) },
                                modifier = Modifier.heightIn(min = 48.dp),
                            )
                        }
                    }
                }
            }
        }

        // 1b. Device Resource Profile (v7.1.0, per-device)
        item {
            GlassCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Device Resource Profile", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                    Text(
                        "Tunes concurrency on this device only while respecting Android battery saver and thermal limits.",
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
                                    statusMsg = "Profile set to $label (max $maxConcurrent concurrent)."
                                },
                                label = { Text(label) },
                                modifier = Modifier.heightIn(min = 48.dp),
                            )
                        }
                    }
                    Text(
                        "Default image quality: $defaultImgQuality (best quality for JPEG/WebP; lossless PNG ignores lossy quality).",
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

        // 2. Downloads & Storage (compact defaults; per-link overrides live on Home)
        item {
            GlassCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Downloads", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        SaveLocationMode.entries.forEach { mode ->
                            FilterChip(
                                selected = saveLocation == mode,
                                onClick = {
                                    saveLocation = mode
                                    app.prefs.saveLocationMode = mode
                                },
                                label = { Text(mode.label) },
                            )
                        }
                    }
                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text("Concurrent downloads", style = MaterialTheme.typography.bodyMedium)
                        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            listOf(1, 2, 3, 4).forEach { count ->
                                FilterChip(
                                    selected = maxConcurrent == count,
                                    onClick = {
                                        maxConcurrent = count
                                        app.prefs.maxConcurrentDownloads = count
                                        app.prefs.resourceProfile = "custom"
                                        resourceProfile = "custom"
                                    },
                                    label = { Text("$count") },
                                    modifier = Modifier.heightIn(min = 48.dp),
                                )
                            }
                        }
                    }
                    SwitchRow("Skip duplicate links", skipDuplicates) {
                        skipDuplicates = it
                        app.prefs.skipDuplicateUrls = it
                    }
                }
            }
        }

        // 3. Notifications (minimal by default; full options expandable)
        item {
            GlassCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text("Notifications", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                        AssistChip(
                            onClick = {},
                            label = {
                                Text(
                                    when {
                                        hasNotificationPermission -> "Allowed"
                                        notificationPermanentlyDenied -> "Blocked"
                                        else -> "Off"
                                    },
                                )
                            },
                        )
                    }
                    if (!hasNotificationPermission) {
                        if (!notificationPermanentlyDenied) {
                            Button(onClick = onRequestNotificationPermission) { Text("Allow Notifications") }
                        } else {
                            Button(onClick = onOpenAppSettings) { Text("Open App Settings") }
                        }
                    }
                    SwitchRow("Sounds", np.soundEnabled) {
                        saveNp(np.copy(soundEnabled = it), recreateChannels = true)
                    }
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .clickable { showAdvancedAlerts = !showAdvancedAlerts }
                            .padding(vertical = 4.dp),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(
                            "Customize alerts & sounds",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.primary,
                            fontWeight = FontWeight.Medium,
                        )
                        Icon(
                            if (showAdvancedAlerts) Icons.Outlined.ExpandLess else Icons.Outlined.ExpandMore,
                            contentDescription = null,
                            tint = MaterialTheme.colorScheme.primary,
                        )
                    }
                    AnimatedVisibility(visible = showAdvancedAlerts) {
                        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            HorizontalDivider(Modifier.padding(vertical = 2.dp))
                            SwitchRow("Queue completed", np.notifyQueueComplete) { saveNp(np.copy(notifyQueueComplete = it)) }
                            SwitchRow("Download failed", np.notifyIndividualFailed) { saveNp(np.copy(notifyIndividualFailed = it)) }
                            SwitchRow("Attention required", np.notifyAttention) { saveNp(np.copy(notifyAttention = it)) }
                            SwitchRow("Individual download completed", np.notifyIndividualComplete) { saveNp(np.copy(notifyIndividualComplete = it)) }
                            SwitchRow("App update available", np.notifyAppUpdate) { saveNp(np.copy(notifyAppUpdate = it)) }
                            SwitchRow("External tool updates", np.notifyToolUpdate) { saveNp(np.copy(notifyToolUpdate = it)) }
                            SwitchRow("Device Connect alerts", np.notifyDeviceConnect) { saveNp(np.copy(notifyDeviceConnect = it)) }
                            HorizontalDivider(Modifier.padding(vertical = 2.dp))
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                NotificationSoundChoice.entries.forEach { choice ->
                                    FilterChip(
                                        selected = np.soundChoice == choice,
                                        onClick = {
                                            if (choice == NotificationSoundChoice.CUSTOM && np.customSoundUri == null) {
                                                soundPicker.launch(arrayOf("audio/*"))
                                            } else {
                                                saveNp(np.copy(soundChoice = choice), recreateChannels = true)
                                            }
                                        },
                                        label = { Text(choice.label) },
                                    )
                                }
                            }
                            np.customSoundName?.let { Text("Custom: $it", style = MaterialTheme.typography.labelSmall) }
                            Text("Preview volume: ${np.soundVolumePercent}%", style = MaterialTheme.typography.labelSmall)
                            Slider(
                                value = np.soundVolumePercent.toFloat(),
                                onValueChange = { saveNp(np.copy(soundVolumePercent = it.toInt())) },
                                valueRange = 0f..100f,
                            )
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                OutlinedButton(onClick = {
                                    app.notifications.previewSound(np)
                                        .onSuccess { statusMsg = "Preview played." }
                                        .onFailure { statusMsg = it.message }
                                }) { Text("Preview") }
                                OutlinedButton(onClick = { soundPicker.launch(arrayOf("audio/*")) }) { Text("Import") }
                                OutlinedButton(onClick = { app.notifications.openChannelSettings(PlayStoreNotifier.CH_QUEUE) }) { Text("Channels") }
                                OutlinedButton(onClick = {
                                    app.notifications.notifyEvent("queue_complete", "Intense Media Downloader", "Notification test succeeded.")
                                }) { Text("Test") }
                                TextButton(onClick = {
                                    saveNp(NotificationPreferences(), recreateChannels = true)
                                    statusMsg = "Restored default alert settings."
                                }) { Text("Defaults") }
                            }
                        }
                    }
                }
            }
        }

        // 4. Media Engine (single compact row)
        item {
            GlassCard(Modifier.fillMaxWidth()) {
                Row(
                    Modifier.padding(horizontal = 14.dp, vertical = 10.dp).fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f)) {
                        Text("Media Engine", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                        Text("yt-dlp & FFmpeg", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    OutlinedButton(
                        enabled = !updatingEngine,
                        onClick = {
                            scope.launch {
                                updatingEngine = true
                                val res = withContext(Dispatchers.IO) { app.ytDlpEngine.updateYtDlp() }
                                statusMsg = res.fold({ "yt-dlp status: $it" }, { "Update failed: ${it.message}" })
                                updatingEngine = false
                            }
                        },
                    ) { Text(if (updatingEngine) "Updating…" else "Update") }
                }
            }
        }

        // 5. Other Editions (Windows & Uncensored for more frequent updates)
        item {
            GlassCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text("Other Editions", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                    Text(
                        "Get Intense Media Downloader for Windows, or get the Android Uncensored edition (+) for more frequent updates.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        OutlinedButton(onClick = { openExternalUrl(GITHUB_RELEASES_URL, "GitHub Releases") }) {
                            Text("Uncensored + & Windows")
                            Spacer(Modifier.width(4.dp))
                            Icon(Icons.AutoMirrored.Outlined.OpenInNew, null, Modifier.size(14.dp))
                        }
                        OutlinedButton(onClick = { openExternalUrl(PRODUCT_DOWNLOADS_URL, "Product Page") }) {
                            Text("All Downloads")
                            Spacer(Modifier.width(4.dp))
                            Icon(Icons.AutoMirrored.Outlined.OpenInNew, null, Modifier.size(14.dp))
                        }
                    }
                }
            }
        }

        // 6. About & Legal (minimal)
        item {
            GlassCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Row(
                        Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text("Intense Media Downloader", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                        Text("v${BuildConfig.VERSION_NAME}", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                        TextButton(
                            onClick = {
                                PlayStoreReviewHelper.openPlayStoreListing(context)
                                    .onFailure { statusMsg = "Could not open Google Play Store listing." }
                            },
                            contentPadding = PaddingValues(0.dp),
                        ) {
                            Text("Rate on Play Store", style = MaterialTheme.typography.bodySmall)
                            Spacer(Modifier.width(4.dp))
                            Icon(Icons.AutoMirrored.Outlined.OpenInNew, null, Modifier.size(14.dp))
                        }
                        TextButton(
                            onClick = { openExternalUrl(PRIVACY_POLICY_URL, "Privacy Policy") },
                            contentPadding = PaddingValues(0.dp),
                        ) {
                            Text("Privacy Policy", style = MaterialTheme.typography.bodySmall)
                            Spacer(Modifier.width(4.dp))
                            Icon(Icons.AutoMirrored.Outlined.OpenInNew, null, Modifier.size(14.dp))
                        }
                        TextButton(
                            onClick = { openExternalUrl(TERMS_CONDITIONS_URL, "Terms") },
                            contentPadding = PaddingValues(0.dp),
                        ) {
                            Text("Terms", style = MaterialTheme.typography.bodySmall)
                            Spacer(Modifier.width(4.dp))
                            Icon(Icons.AutoMirrored.Outlined.OpenInNew, null, Modifier.size(14.dp))
                        }
                        Spacer(Modifier.weight(1f))
                        TextButton(
                            onClick = { showAboutDetails = !showAboutDetails },
                            contentPadding = PaddingValues(0.dp),
                        ) {
                            Text(if (showAboutDetails) "Less" else "Info", style = MaterialTheme.typography.bodySmall)
                        }
                    }
                    AnimatedVisibility(visible = showAboutDetails) {
                        Column(verticalArrangement = Arrangement.spacedBy(4.dp), modifier = Modifier.padding(top = 4.dp)) {
                            Text("Downloads: Internal Storage/Download/IntenseMediaDownloader/", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            Text("No ads, no analytics, no accounts, no cloud servers. Only download media you have permission to save.", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                            Text("Support: $SUPPORT_EMAIL", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                }
            }
        }

        statusMsg?.let { msg ->
            item {
                Surface(color = MaterialTheme.colorScheme.primaryContainer, shape = MaterialTheme.shapes.small, modifier = Modifier.fillMaxWidth()) {
                    Row(
                        Modifier.padding(horizontal = 12.dp, vertical = 10.dp).fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(msg, style = MaterialTheme.typography.bodySmall, modifier = Modifier.weight(1f))
                        TextButton(onClick = { statusMsg = null }) { Text("OK") }
                    }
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
