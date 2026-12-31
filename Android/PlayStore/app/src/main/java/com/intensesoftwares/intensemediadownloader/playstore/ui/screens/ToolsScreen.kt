package com.intensesoftwares.intensemediadownloader.playstore.ui.screens

import android.Manifest
import android.app.Activity
import android.content.ContentUris
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import com.intensesoftwares.intensemediadownloader.playstore.PlayStoreApp
import com.intensesoftwares.intensemediadownloader.playstore.data.PlayStoreStorage
import com.intensesoftwares.intensemediadownloader.playstore.data.PublishedMedia
import com.intensesoftwares.intensemediadownloader.playstore.model.LibraryAudioItem
import com.intensesoftwares.intensemediadownloader.playstore.ui.theme.GlassCard
import com.intensesoftwares.intensemediadownloader.playstore.ui.theme.LocalPlayStoreLiquidGlass
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ToolsScreen(app: PlayStoreApp) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()

    var tab by remember { mutableIntStateOf(0) }
    var targetImgFmt by remember { mutableStateOf("png") }
    var imgQuality by remember { mutableFloatStateOf(90f) }
    var targetMediaFmt by remember { mutableStateOf("mp3") }
    var resultText by remember { mutableStateOf<String?>(null) }
    var resultIsError by remember { mutableStateOf(false) }
    var lastConverted by remember { mutableStateOf<PublishedMedia?>(null) }
    var busy by remember { mutableStateOf(false) }

    var libraryItems by remember { mutableStateOf<List<LibraryAudioItem>>(emptyList()) }
    var scanAttempted by remember { mutableStateOf(false) }
    var scanning by remember { mutableStateOf(false) }
    var audioPermissionDenied by remember { mutableStateOf(false) }
    var audioPermissionPermanent by remember { mutableStateOf(false) }

    val audioPermission = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
        Manifest.permission.READ_MEDIA_AUDIO
    } else {
        Manifest.permission.READ_EXTERNAL_STORAGE
    }

    fun performScan() {
        scope.launch {
            scanning = true
            scanAttempted = true
            audioPermissionDenied = false
            audioPermissionPermanent = false
            libraryItems = withContext(Dispatchers.IO) { scanDeviceAudio(context) }
            scanning = false
        }
    }

    val audioPermLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission(),
    ) { granted ->
        if (granted) {
            performScan()
        } else {
            audioPermissionDenied = true
            val act = context as? Activity
            audioPermissionPermanent = act != null &&
                !ActivityCompat.shouldShowRequestPermissionRationale(act, audioPermission)
        }
    }

    fun requestAudioScan() {
        val granted = ContextCompat.checkSelfPermission(context, audioPermission) == PackageManager.PERMISSION_GRANTED
        if (granted) {
            performScan()
        } else {
            audioPermLauncher.launch(audioPermission)
        }
    }

    fun displayNameFor(uri: Uri, fallback: String): String =
        context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
            ?.use { if (it.moveToFirst()) it.getString(0) else null } ?: fallback

    val imgPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            busy = true
            lastConverted = null
            val res = withContext(Dispatchers.IO) {
                app.converter.convertImage(uri, targetImgFmt, imgQuality.toInt(), app.prefs.saveLocationMode)
            }
            res.onSuccess {
                lastConverted = it
                resultIsError = false
                resultText = "Saved: ${it.displayLocation}"
            }.onFailure {
                resultIsError = true
                resultText = "Image conversion failed: ${it.message}"
            }
            busy = false
        }
    }

    val mediaPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            busy = true
            lastConverted = null
            val name = displayNameFor(uri, "media")
            val res = withContext(Dispatchers.IO) {
                app.converter.convertMedia(uri, name, targetMediaFmt, app.prefs.saveLocationMode)
            }
            res.onSuccess {
                lastConverted = it
                resultIsError = false
                resultText = "Saved: ${it.displayLocation}"
            }.onFailure {
                resultIsError = true
                resultText = "Media conversion failed: ${it.message}"
            }
            busy = false
        }
    }

    val archivePicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            busy = true
            lastConverted = null
            val name = displayNameFor(uri, "archive.zip")
            val res = withContext(Dispatchers.IO) {
                app.converter.extractArchive(uri, name, app.prefs.saveLocationMode)
            }
            res.onSuccess {
                resultIsError = false
                resultText = it
            }.onFailure {
                resultIsError = true
                resultText = "Archive extraction failed: ${it.message}"
            }
            busy = false
        }
    }

    val zipCreatePicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isEmpty()) return@rememberLauncherForActivityResult
        scope.launch {
            busy = true
            lastConverted = null
            val pairs = uris.mapIndexed { idx, uri -> uri to displayNameFor(uri, "file_$idx") }
            val res = withContext(Dispatchers.IO) {
                app.converter.createZip(pairs, app.prefs.saveLocationMode)
            }
            res.onSuccess {
                lastConverted = it
                resultIsError = false
                resultText = "Created: ${it.displayLocation}"
            }.onFailure {
                resultIsError = true
                resultText = "ZIP creation failed: ${it.message}"
            }
            busy = false
        }
    }

    Column(Modifier.fillMaxSize()) {
        Text(
            "Tools & Library",
            style = MaterialTheme.typography.headlineSmall,
            fontWeight = FontWeight.SemiBold,
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 12.dp),
        )
        PrimaryTabRow(
            selectedTabIndex = tab,
            containerColor = if (LocalPlayStoreLiquidGlass.current) Color.Transparent else MaterialTheme.colorScheme.surface,
        ) {
            Tab(selected = tab == 0, onClick = { tab = 0 }, text = { Text("Converter") })
            Tab(selected = tab == 1, onClick = { tab = 1 }, text = { Text("Music Library") })
        }

        if (tab == 0) {
            LazyColumn(
                modifier = Modifier.fillMaxSize(),
                contentPadding = PaddingValues(16.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                if (busy) {
                    item { LinearProgressIndicator(modifier = Modifier.fillMaxWidth()) }
                }
                item {
                    GlassCard(Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text("Image Converter (Local)", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                listOf("png", "jpg", "webp").forEach { fmt ->
                                    FilterChip(selected = targetImgFmt == fmt, onClick = { targetImgFmt = fmt }, label = { Text(fmt.uppercase()) })
                                }
                            }
                            if (targetImgFmt != "png") {
                                Text("Quality: ${imgQuality.toInt()}%", style = MaterialTheme.typography.labelSmall)
                                Slider(value = imgQuality, onValueChange = { imgQuality = it }, valueRange = 20f..100f)
                            }
                            Button(enabled = !busy, onClick = { imgPicker.launch(arrayOf("image/*")) }) {
                                Text("Choose Image & Convert")
                            }
                        }
                    }
                }
                item {
                    GlassCard(Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text("Audio & Video Converter (FFmpeg)", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                            FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                listOf("mp3", "m4a", "opus", "flac", "wav", "mp4", "mkv", "webm").forEach { fmt ->
                                    FilterChip(selected = targetMediaFmt == fmt, onClick = { targetMediaFmt = fmt }, label = { Text(fmt.uppercase()) })
                                }
                            }
                            Button(enabled = !busy, onClick = { mediaPicker.launch(arrayOf("audio/*", "video/*")) }) {
                                Text("Choose Media & Convert")
                            }
                        }
                    }
                }
                item {
                    GlassCard(Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text("Archives (ZIP / TAR.GZ)", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                Button(enabled = !busy, onClick = { archivePicker.launch(arrayOf("application/zip", "application/gzip", "*/*")) }) {
                                    Text("Extract")
                                }
                                OutlinedButton(enabled = !busy, onClick = { zipCreatePicker.launch(arrayOf("*/*")) }) {
                                    Text("Create ZIP")
                                }
                            }
                        }
                    }
                }
                resultText?.let { msg ->
                    item {
                        Surface(
                            color = if (resultIsError) MaterialTheme.colorScheme.errorContainer else MaterialTheme.colorScheme.primaryContainer,
                            shape = MaterialTheme.shapes.small,
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                Text(msg, style = MaterialTheme.typography.bodySmall)
                                lastConverted?.let { media ->
                                    FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                        TextButton(onClick = {
                                            PlayStoreStorage.openFile(context, media.contentUri.toString(), media.mimeType)
                                                .onFailure { resultIsError = true; resultText = it.message }
                                        }) { Text("Open") }
                                        TextButton(onClick = {
                                            PlayStoreStorage.openLocation(context, media.relativePath)
                                                .onFailure { resultText = media.displayLocation }
                                        }) { Text("Location") }
                                        TextButton(onClick = {
                                            PlayStoreStorage.shareFile(context, media.contentUri.toString(), media.mimeType, media.displayName)
                                        }) { Text("Share") }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        } else {
            Column(Modifier.fillMaxSize().padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Button(
                    enabled = !scanning,
                    onClick = { requestAudioScan() },
                ) {
                    Icon(Icons.Outlined.Refresh, null, Modifier.size(18.dp))
                    Spacer(Modifier.width(6.dp))
                    Text(if (scanning) "Scanning…" else "Scan Device Music")
                }
                if (audioPermissionDenied) {
                    Surface(
                        color = MaterialTheme.colorScheme.errorContainer,
                        shape = MaterialTheme.shapes.small,
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text(
                                "Audio media access is required to scan music files on this device. Only audio permission is requested.",
                                style = MaterialTheme.typography.bodySmall,
                            )
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                if (audioPermissionPermanent) {
                                    Button(
                                        onClick = {
                                            val intent = Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS).apply {
                                                data = Uri.fromParts("package", context.packageName, null)
                                                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                                            }
                                            runCatching { context.startActivity(intent) }
                                        },
                                    ) { Text("Open App Settings") }
                                } else {
                                    Button(onClick = { requestAudioScan() }) { Text("Try Again") }
                                }
                            }
                        }
                    }
                } else if (libraryItems.isEmpty()) {
                    Text(
                        if (scanAttempted) {
                            "No music files were found on this device."
                        } else {
                            "Tap Scan Device Music to list local audio files (audio permission is requested only when you tap this button)."
                        },
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                } else {
                    Text("${libraryItems.size} audio file(s) found.", style = MaterialTheme.typography.labelMedium)
                    LazyColumn(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        items(libraryItems, key = { it.id }) { item ->
                            GlassCard(
                                Modifier
                                    .fillMaxWidth()
                                    .clickable { PlayStoreStorage.openFile(context, item.contentUri, item.mimeType) },
                            ) {
                                Column(Modifier.padding(12.dp)) {
                                    Text(item.title, style = MaterialTheme.typography.titleSmall, maxLines = 1)
                                    Text(
                                        "${item.artist} · ${item.album} · ${item.durationMs / 1000}s",
                                        style = MaterialTheme.typography.bodySmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                        maxLines = 1,
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

private fun scanDeviceAudio(context: android.content.Context): List<LibraryAudioItem> {
    val out = mutableListOf<LibraryAudioItem>()
    val projection = arrayOf(
        MediaStore.Audio.Media._ID,
        MediaStore.Audio.Media.TITLE,
        MediaStore.Audio.Media.ARTIST,
        MediaStore.Audio.Media.ALBUM,
        MediaStore.Audio.Media.DURATION,
        MediaStore.Audio.Media.SIZE,
        MediaStore.Audio.Media.MIME_TYPE,
    )
    runCatching {
        context.contentResolver.query(
            MediaStore.Audio.Media.EXTERNAL_CONTENT_URI,
            projection,
            "${MediaStore.Audio.Media.IS_MUSIC} != 0",
            null,
            "${MediaStore.Audio.Media.TITLE} ASC",
        )?.use { c ->
            while (c.moveToNext() && out.size < 300) {
                val id = c.getLong(0)
                out.add(
                    LibraryAudioItem(
                        id = id,
                        title = c.getString(1) ?: "Unknown",
                        artist = c.getString(2) ?: "Unknown Artist",
                        album = c.getString(3) ?: "",
                        durationMs = c.getLong(4),
                        sizeBytes = c.getLong(5),
                        contentUri = ContentUris.withAppendedId(MediaStore.Audio.Media.EXTERNAL_CONTENT_URI, id).toString(),
                        mimeType = c.getString(6) ?: "audio/*",
                    ),
                )
            }
        }
    }
    return out
}
