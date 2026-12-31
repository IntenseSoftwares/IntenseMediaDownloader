package com.intensesoftwares.intensemediadownloader.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color

// Matches Intense Media Downloader desktop palette (Intense Indigo)
private val DarkColors = darkColorScheme(
    primary = Color(0xFF5D78FF),
    onPrimary = Color.White,
    primaryContainer = Color(0xFF233063),
    onPrimaryContainer = Color(0xFFDDE3FF),
    secondary = Color(0xFF8EA1F5),
    background = Color(0xFF13161C),
    surface = Color(0xFF1C2129),
    surfaceVariant = Color(0xFF252B36),
    onBackground = Color(0xFFE7ECF3),
    onSurface = Color(0xFFE7ECF3),
    onSurfaceVariant = Color(0xFFA0AAB8),
    outline = Color(0xFF333B49),
    error = Color(0xFFEF6B6B),
)

private val LightColors = lightColorScheme(
    primary = Color(0xFF3159CF),
    onPrimary = Color.White,
    primaryContainer = Color(0xFFE3EAFF),
    onPrimaryContainer = Color(0xFF15296B),
    secondary = Color(0xFF4F6AC7),
    background = Color(0xFFF2F4F8),
    surface = Color.White,
    surfaceVariant = Color(0xFFEAEFF7),
    onBackground = Color(0xFF1A202C),
    onSurface = Color(0xFF1A202C),
    onSurfaceVariant = Color(0xFF5A6577),
    outline = Color(0xFFD4DBE6),
    error = Color(0xFFC53030),
)

@Composable
fun ImdTheme(
    themeMode: String = "system",
    content: @Composable () -> Unit,
) {
    val dark = when (themeMode) {
        "dark" -> true
        "light" -> false
        else -> isSystemInDarkTheme()
    }
    MaterialTheme(
        colorScheme = if (dark) DarkColors else LightColors,
        content = content,
    )
}
