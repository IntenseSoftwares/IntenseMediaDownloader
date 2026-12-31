package com.intensesoftwares.intensemediadownloader.playstore.ui.screens

import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.OpenInNew
import androidx.compose.material.icons.outlined.PrivacyTip
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.intensesoftwares.intensemediadownloader.playstore.BuildConfig
import com.intensesoftwares.intensemediadownloader.playstore.PlayStoreApp
import com.intensesoftwares.intensemediadownloader.playstore.model.NotificationPreferences
import com.intensesoftwares.intensemediadownloader.playstore.model.NotificationSoundChoice
import com.intensesoftwares.intensemediadownloader.playstore.model.SaveLocationMode
import com.intensesoftwares.intensemediadownloader.playstore.notify.PlayStoreNotifier
import com.intensesoftwares.intensemediadownloader.playstore.ui.theme.GlassCard

private const val PRIVACY_POLICY_URL =
    "https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/privacy/"
private const val TERMS_CONDITIONS_URL =
    "https://intensesoftwares.github.io/IntenseSoftwares/intense-media-downloader/terms/"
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
    var saveLocation by remember { mutableStateOf(app.prefs.saveLocationMode) }
    var maxConcurrent by remember { mutableIntStateOf(app.prefs.maxConcurrentDownloads) }
    var skipDuplicates by remember { mutableStateOf(app.prefs.skipDuplicateUrls) }
    var np by remember { mutableStateOf(app.prefs.getNotificationPrefs()) }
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
        statusMsg = "Selected custom sound: $name."
    }

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            Text("Settings", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold)
        }

        item {
            GlassCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Appearance", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        listOf("system" to "System", "light" to "Light", "dark" to "Dark", "liquid_glass" to "Liquid Glass").forEach { (key, label) ->
                            FilterChip(selected = themeMode == key, onClick = { onThemeChanged(key) }, label = { Text(label) })
                        }
                    }
                }
            }
        }

        item {
            GlassCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Save location", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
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
                    Text(saveLocation.description, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    HorizontalDivider(Modifier.padding(vertical = 4.dp))
                    Text("Concurrent downloads: $maxConcurrent", style = MaterialTheme.typography.bodyMedium)
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        listOf(1, 2, 3).forEach { count ->
                            FilterChip(
                                selected = maxConcurrent == count,
                                onClick = {
                                    maxConcurrent = count
                                    app.prefs.maxConcurrentDownloads = count
                                    statusMsg = "Applies to newly started downloads."
                                },
                                label = { Text("$count") },
                            )
                        }
                    }
                    SwitchRow("Skip duplicate active links", skipDuplicates) {
                        skipDuplicates = it
                        app.prefs.skipDuplicateUrls = it
                    }
                }
            }
        }

        item {
            GlassCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                        Text("Notifications", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                        AssistChip(onClick = {}, label = {
                            Text(
                                when {
                                    hasNotificationPermission -> "Allowed"
                                    notificationPermanentlyDenied -> "Blocked"
                                    else -> "Off"
                                },
                            )
                        })
                    }
                    if (!hasNotificationPermission) {
                        if (!notificationPermanentlyDenied) {
                            Button(onClick = onRequestNotificationPermission) { Text("Allow Notifications") }
                        } else {
                            Button(onClick = onOpenAppSettings) { Text("Open App Settings") }
                        }
                    }
                    SwitchRow("Completed downloads", np.notifyIndividualComplete) { saveNp(np.copy(notifyIndividualComplete = it)) }
                    SwitchRow("Failed downloads", np.notifyIndividualFailed) { saveNp(np.copy(notifyIndividualFailed = it)) }
                    SwitchRow("Queue completed", np.notifyQueueComplete) { saveNp(np.copy(notifyQueueComplete = it)) }
                    SwitchRow("Device Connect alerts", np.notifyDeviceConnect) { saveNp(np.copy(notifyDeviceConnect = it)) }
                    SwitchRow("Notification sounds", np.soundEnabled) { saveNp(np.copy(soundEnabled = it), recreateChannels = true) }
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
                    np.customSoundName?.let { Text("Custom sound: $it", style = MaterialTheme.typography.labelSmall) }
                    Text("Preview volume: ${np.soundVolumePercent}%", style = MaterialTheme.typography.labelSmall)
                    Slider(
                        value = np.soundVolumePercent.toFloat(),
                        onValueChange = { saveNp(np.copy(soundVolumePercent = it.toInt())) },
                        valueRange = 0f..100f,
                    )
                    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        OutlinedButton(onClick = {
                            app.notifications.previewSound(np).onFailure { statusMsg = it.message }
                        }) { Text("Preview") }
                        OutlinedButton(onClick = { soundPicker.launch(arrayOf("audio/*")) }) { Text("Import Sound") }
                        OutlinedButton(onClick = { app.notifications.openChannelSettings(PlayStoreNotifier.CH_DONE) }) { Text("Channels") }
                        TextButton(onClick = {
                            saveNp(NotificationPreferences(), recreateChannels = true)
                            statusMsg = "Notification settings restored to defaults."
                        }) { Text("Defaults") }
                    }
                }
            }
        }

        item {
            GlassCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text("Legal & Policies", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                    OutlinedButton(onClick = { openExternalUrl(PRIVACY_POLICY_URL, "Privacy Policy") }, modifier = Modifier.fillMaxWidth()) {
                        Icon(Icons.Outlined.PrivacyTip, null, Modifier.size(18.dp))
                        Spacer(Modifier.width(8.dp))
                        Text("Privacy Policy")
                        Spacer(Modifier.weight(1f))
                        Icon(Icons.Outlined.OpenInNew, null, Modifier.size(16.dp))
                    }
                    OutlinedButton(onClick = { openExternalUrl(TERMS_CONDITIONS_URL, "Terms and Conditions") }, modifier = Modifier.fillMaxWidth()) {
                        Icon(Icons.Outlined.Description, null, Modifier.size(18.dp))
                        Spacer(Modifier.width(8.dp))
                        Text("Terms and Conditions")
                        Spacer(Modifier.weight(1f))
                        Icon(Icons.Outlined.OpenInNew, null, Modifier.size(16.dp))
                    }
                }
            }
        }

        item {
            GlassCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text("About & Disclosure", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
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
                        "• Supported links: Publicly accessible HTTPS files, multimedia files, and compatible non-DRM streams. Live streams, encrypted/DRM streams, embedded credentials, and unsupported links are not downloaded on this device.",
                        style = MaterialTheme.typography.bodySmall,
                    )
                    Text(
                        "• Local tools: On-device image conversion (PNG, JPG, WebP), built-in Android media conversion/remux (M4A, WAV, MP4), and archive tools (ZIP, TAR.GZ).",
                        style = MaterialTheme.typography.bodySmall,
                    )
                    Text(
                        "• Data & privacy: No ads, no analytics, no accounts, no developer-operated cloud servers. Download requests go directly from your device to the user-entered HTTPS URL. Optional Device Connect runs only on local Wi-Fi when enabled.",
                        style = MaterialTheme.typography.bodySmall,
                    )
                    Text(
                        "• Permissions: Internet, Network/Wi-Fi state (local Device Connect discovery), Foreground Service (active user-started downloads), and optional Notifications (Android 13+). No broad storage or media-library permissions are requested.",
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

        statusMsg?.let { msg ->
            item {
                Surface(color = MaterialTheme.colorScheme.primaryContainer, shape = MaterialTheme.shapes.small, modifier = Modifier.fillMaxWidth()) {
                    Row(Modifier.padding(horizontal = 12.dp, vertical = 10.dp).fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                        Text(msg, style = MaterialTheme.typography.bodySmall, modifier = Modifier.weight(1f))
                        TextButton(onClick = { statusMsg = null }) { Text("OK") }
                    }
                }
            }
        }
    }
}

@Composable
private fun DetailRow(label: String, value: String) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Text("$label:", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.width(68.dp))
        Text(value, style = MaterialTheme.typography.bodySmall, maxLines = 2, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
    }
}

@Composable
private fun SwitchRow(label: String, checked: Boolean, onCheckedChange: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
        Text(label, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.weight(1f))
        Switch(checked = checked, onCheckedChange = onCheckedChange)
    }
}
