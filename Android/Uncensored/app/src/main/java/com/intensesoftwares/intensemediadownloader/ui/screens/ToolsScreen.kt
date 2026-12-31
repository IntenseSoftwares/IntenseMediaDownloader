package com.intensesoftwares.intensemediadownloader.ui.screens

import android.content.ContentUris
import android.provider.MediaStore
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.*
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.intensesoftwares.intensemediadownloader.ImdApplication
import com.intensesoftwares.intensemediadownloader.model.LibraryAudioItem
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
fun ToolsScreen(app: ImdApplication) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var tab by remember { mutableIntStateOf(0) }
    var targetImgFmt by remember { mutableStateOf("png") }
    var targetMediaFmt by remember { mutableStateOf("mp3") }
    var resultText by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    var libraryItems by remember { mutableStateOf<List<LibraryAudioItem>>(emptyList()) }

    val imgPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            busy = true
            val res = withContext(Dispatchers.IO) { app.converterEngine.convertImage(uri, targetImgFmt) }
            resultText = res.fold(
                onSuccess = { "Saved converted image: ${it.absolutePath}" },
                onFailure = { "Image conversion failed: ${it.message}" },
            )
            busy = false
        }
    }

    val mediaPicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            busy = true
            val res = withContext(Dispatchers.IO) { app.converterEngine.convertMediaWithYtDlp(uri, targetMediaFmt) }
            resultText = res.fold(
                onSuccess = { "Saved converted media: ${it.absolutePath}" },
                onFailure = { "Media conversion failed: ${it.message}" },
            )
            busy = false
        }
    }

    val archivePicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri == null) return@rememberLauncherForActivityResult
        scope.launch {
            busy = true
            val name = context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                ?.use { if (it.moveToFirst()) it.getString(0) else null } ?: "archive.zip"
            val res = withContext(Dispatchers.IO) { app.converterEngine.extractArchive(uri, name) }
            resultText = res.fold(
                onSuccess = { "Extracted archive to: ${it.absolutePath}" },
                onFailure = { "Archive extraction failed: ${it.message}" },
            )
            busy = false
        }
    }

    val zipCreatePicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isEmpty()) return@rememberLauncherForActivityResult
        scope.launch {
            busy = true
            val pairs = uris.mapIndexed { idx, uri ->
                val name = context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                    ?.use { if (it.moveToFirst()) it.getString(0) else null } ?: "file_$idx"
                uri to name
            }
            val res = withContext(Dispatchers.IO) { app.converterEngine.createZip(pairs) }
            resultText = res.fold(
                onSuccess = { "Created ZIP: ${it.absolutePath}" },
                onFailure = { "ZIP creation failed: ${it.message}" },
            )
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
        TabRow(selectedTabIndex = tab) {
            Tab(selected = tab == 0, onClick = { tab = 0 }, text = { Text("Converter") })
            Tab(selected = tab == 1, onClick = { tab = 1 }, text = { Text("Music Library") })
        }

        if (tab == 0) {
            LazyColumn(contentPadding = PaddingValues(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                item {
                    ElevatedCard(Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text("Image Converter (100% Local)", style = MaterialTheme.typography.titleSmall)
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                listOf("png", "jpg", "webp").forEach { f ->
                                    FilterChip(selected = targetImgFmt == f, onClick = { targetImgFmt = f }, label = { Text(f.uppercase()) })
                                }
                            }
                            Button(enabled = !busy, onClick = { imgPicker.launch(arrayOf("image/*")) }) {
                                Text("Choose Image & Convert")
                            }
                        }
                    }
                }
                item {
                    ElevatedCard(Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text("Audio & Video Converter (FFmpeg)", style = MaterialTheme.typography.titleSmall)
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                listOf("mp3", "m4a", "flac", "mp4").forEach { f ->
                                    FilterChip(selected = targetMediaFmt == f, onClick = { targetMediaFmt = f }, label = { Text(f.uppercase()) })
                                }
                            }
                            Button(enabled = !busy, onClick = { mediaPicker.launch(arrayOf("audio/*", "video/*")) }) {
                                Text("Choose Media & Convert")
                            }
                        }
                    }
                }
                item {
                    ElevatedCard(Modifier.fillMaxWidth()) {
                        Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text("Archives (ZIP / TAR.GZ)", style = MaterialTheme.typography.titleSmall)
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
                        Surface(color = MaterialTheme.colorScheme.primaryContainer, shape = MaterialTheme.shapes.small, modifier = Modifier.fillMaxWidth()) {
                            Text(msg, Modifier.padding(12.dp), style = MaterialTheme.typography.bodySmall)
                        }
                    }
                }
            }
        } else {
            Column(Modifier.fillMaxSize().padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Button(
                    onClick = {
                        scope.launch {
                            libraryItems = withContext(Dispatchers.IO) { scanDeviceAudio(context) }
                        }
                    },
                ) {
                    Icon(Icons.Outlined.Refresh, null, Modifier.size(18.dp))
                    Spacer(Modifier.width(6.dp))
                    Text("Scan Device Music")
                }
                if (libraryItems.isEmpty()) {
                    Text(
                        "Tap Scan Device Music to list local audio files (requires audio media permission).",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                } else {
                    LazyColumn(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        items(libraryItems, key = { it.id }) { item ->
                            ElevatedCard(Modifier.fillMaxWidth()) {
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
