package com.intensesoftwares.intensemediadownloader.playstore.ui.screens

import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.intensesoftwares.intensemediadownloader.playstore.PlayStoreApp
import com.intensesoftwares.intensemediadownloader.playstore.data.PlayStoreStorage
import com.intensesoftwares.intensemediadownloader.playstore.data.PublishedMedia
import com.intensesoftwares.intensemediadownloader.playstore.ui.theme.GlassCard
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ToolsScreen(app: PlayStoreApp) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()

    var targetImgFmt by remember { mutableStateOf("png") }
    var imgQuality by remember { mutableFloatStateOf(90f) }
    var targetMediaFmt by remember { mutableStateOf("m4a") }
    var resultText by remember { mutableStateOf<String?>(null) }
    var resultIsError by remember { mutableStateOf(false) }
    var lastConverted by remember { mutableStateOf<PublishedMedia?>(null) }
    var busy by remember { mutableStateOf(false) }

    fun displayNameFor(uri: android.net.Uri, fallback: String): String =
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

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        item {
            Column {
                Text("Tools", style = MaterialTheme.typography.headlineSmall, fontWeight = FontWeight.SemiBold)
                Text(
                    "Local file conversion and archives. Everything runs on your device with no uploads.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }

        if (busy) {
            item { LinearProgressIndicator(modifier = Modifier.fillMaxWidth()) }
        }

        item {
            GlassCard(Modifier.fillMaxWidth()) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("Image Converter", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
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
                    Text("Media Converter", style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                    Text(
                        "Uses built-in Android media codecs. M4A extracts or encodes AAC audio; WAV writes 16-bit PCM; MP4 remuxes compatible video and audio tracks.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        listOf("m4a", "wav", "mp4").forEach { fmt ->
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
                                TextButton(onClick = { PlayStoreStorage.openFile(context, media.contentUri.toString(), media.mimeType).onFailure { resultIsError = true; resultText = it.message } }) {
                                    Text("Open")
                                }
                                TextButton(onClick = { PlayStoreStorage.openLocation(context, media.relativePath).onFailure { resultText = media.displayLocation } }) {
                                    Text("Location")
                                }
                                TextButton(onClick = { PlayStoreStorage.shareFile(context, media.contentUri.toString(), media.mimeType, media.displayName) }) {
                                    Text("Share")
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
