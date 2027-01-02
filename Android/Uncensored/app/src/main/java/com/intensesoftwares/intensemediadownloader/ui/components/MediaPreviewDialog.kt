package com.intensesoftwares.intensemediadownloader.ui.components

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.widget.MediaController
import android.widget.VideoView
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectTransformGestures
import androidx.compose.foundation.layout.*
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.ArrowBack
import androidx.compose.material.icons.automirrored.outlined.ArrowForward
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.PlayArrow
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import com.intensesoftwares.intensemediadownloader.engine.SocialMediaItem
import com.intensesoftwares.intensemediadownloader.engine.SocialMediaKind
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.net.HttpURLConnection
import java.net.URL

private const val MAX_PREVIEW_DIM = 1440

fun calculateInSampleSize(srcW: Int, srcH: Int, maxDim: Int): Int {
    var sample = 1
    var w = srcW
    var h = srcH
    while (w > maxDim || h > maxDim) {
        w /= 2
        h /= 2
        sample *= 2
    }
    return sample.coerceAtLeast(1)
}

fun clampCarouselIndex(index: Int, size: Int): Int =
    if (size <= 0) 0 else ((index % size) + size) % size

suspend fun loadBoundedImageBitmap(urlStr: String, maxDim: Int = MAX_PREVIEW_DIM): ImageBitmap? =
    withContext(Dispatchers.IO) {
        if (!urlStr.startsWith("http://") && !urlStr.startsWith("https://")) return@withContext null
        runCatching {
            val conn = (URL(urlStr).openConnection() as HttpURLConnection).apply {
                connectTimeout = 10000
                readTimeout = 15000
                instanceFollowRedirects = true
                setRequestProperty("Accept", "image/*")
            }
            try {
                if (conn.responseCode !in 200..299) return@runCatching null
                val maxBytes = 20 * 1024 * 1024
                val out = java.io.ByteArrayOutputStream()
                val buf = ByteArray(16 * 1024)
                var total = 0
                conn.inputStream.use { ins ->
                    while (true) {
                        val n = ins.read(buf)
                        if (n < 0) break
                        total += n
                        if (total > maxBytes) return@runCatching null
                        out.write(buf, 0, n)
                    }
                }
                val bytes = out.toByteArray()
                if (bytes.size < 64) return@runCatching null
                val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
                BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
                if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return@runCatching null
                val opts = BitmapFactory.Options().apply {
                    inSampleSize = calculateInSampleSize(bounds.outWidth, bounds.outHeight, maxDim)
                    inPreferredConfig = Bitmap.Config.ARGB_8888
                }
                BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts)?.asImageBitmap()
            } finally {
                conn.disconnect()
            }
        }.getOrNull()
    }

/**
 * Full-screen in-app preview viewer for resolved images (pinch/double-tap zoom + pan + carousel nav)
 * and videos (native VideoView player with media controls). Opening a preview NEVER triggers a download.
 */
@Composable
fun MediaPreviewDialog(
    items: List<SocialMediaItem>,
    initialIndex: Int,
    onDismiss: () -> Unit,
) {
    if (items.isEmpty()) return
    var currentIndex by remember(items, initialIndex) { mutableIntStateOf(clampCarouselIndex(initialIndex, items.size)) }
    val item = items[clampCarouselIndex(currentIndex, items.size)]
    var scale by remember(currentIndex) { mutableFloatStateOf(1f) }
    var offsetX by remember(currentIndex) { mutableFloatStateOf(0f) }
    var offsetY by remember(currentIndex) { mutableFloatStateOf(0f) }

    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false),
    ) {
        Box(
            modifier = Modifier
                .fillMaxSize()
                .background(Color(0xF005080F)),
        ) {
            if (item.kind == SocialMediaKind.VIDEO) {
                var videoFailed by remember(item.mediaUrl) { mutableStateOf(false) }
                if (videoFailed) {
                    Column(
                        Modifier.align(Alignment.Center).padding(24.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Icon(Icons.Outlined.PlayArrow, null, tint = Color.White, modifier = Modifier.size(48.dp))
                        Text("Video preview is unavailable for this stream.", color = Color.White)
                    }
                } else {
                    key(item.mediaUrl) {
                        AndroidView(
                            modifier = Modifier.fillMaxSize().padding(vertical = 72.dp),
                            factory = { ctx ->
                                VideoView(ctx).apply {
                                    val controller = MediaController(ctx)
                                    controller.setAnchorView(this)
                                    setMediaController(controller)
                                    setOnErrorListener { _, _, _ ->
                                        videoFailed = true
                                        true
                                    }
                                    setVideoURI(Uri.parse(item.mediaUrl))
                                    setOnPreparedListener { mp ->
                                        mp.isLooping = false
                                        start()
                                    }
                                }
                            },
                        )
                    }
                }
            } else {
                var bitmap by remember(item.mediaUrl) { mutableStateOf<ImageBitmap?>(null) }
                LaunchedEffect(item.mediaUrl) {
                    bitmap = loadBoundedImageBitmap(item.mediaUrl)
                }
                val img = bitmap
                if (img == null) {
                    CircularProgressIndicator(
                        color = Color.White,
                        modifier = Modifier.align(Alignment.Center),
                    )
                } else {
                    Image(
                        bitmap = img,
                        contentDescription = "Preview image ${currentIndex + 1} of ${items.size}",
                        contentScale = ContentScale.Fit,
                        modifier = Modifier
                            .fillMaxSize()
                            .pointerInput(currentIndex) {
                                detectTapGestures(
                                    onDoubleTap = {
                                        if (scale > 1.2f) {
                                            scale = 1f; offsetX = 0f; offsetY = 0f
                                        } else {
                                            scale = 2.5f
                                        }
                                    },
                                )
                            }
                            .pointerInput(currentIndex) {
                                detectTransformGestures { _, pan, zoom, _ ->
                                    val nextScale = (scale * zoom).coerceIn(1f, 4f)
                                    scale = nextScale
                                    if (nextScale > 1f) {
                                        offsetX += pan.x
                                        offsetY += pan.y
                                    } else {
                                        offsetX = 0f
                                        offsetY = 0f
                                    }
                                }
                            }
                            .graphicsLayer(
                                scaleX = scale,
                                scaleY = scale,
                                translationX = offsetX,
                                translationY = offsetY,
                            ),
                    )
                }
            }

            // Top bar
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .align(Alignment.TopCenter)
                    .padding(horizontal = 12.dp, vertical = 18.dp),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Surface(color = Color(0x99000000), shape = MaterialTheme.shapes.small) {
                    Text(
                        "${if (item.kind == SocialMediaKind.VIDEO) "Video" else "Image"} ${currentIndex + 1} / ${items.size} · ${item.extension.uppercase()}",
                        color = Color.White,
                        style = MaterialTheme.typography.labelLarge,
                        modifier = Modifier.padding(horizontal = 10.dp, vertical = 6.dp),
                    )
                }
                IconButton(onClick = onDismiss) {
                    Icon(Icons.Outlined.Close, contentDescription = "Close preview", tint = Color.White)
                }
            }

            // Bottom carousel navigation
            if (items.size > 1) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .align(Alignment.BottomCenter)
                        .padding(16.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    FilledTonalIconButton(onClick = { currentIndex = clampCarouselIndex(currentIndex - 1, items.size) }) {
                        Icon(Icons.AutoMirrored.Outlined.ArrowBack, contentDescription = "Previous item")
                    }
                    FilledTonalIconButton(onClick = { currentIndex = clampCarouselIndex(currentIndex + 1, items.size) }) {
                        Icon(Icons.AutoMirrored.Outlined.ArrowForward, contentDescription = "Next item")
                    }
                }
            }
        }
    }
}
