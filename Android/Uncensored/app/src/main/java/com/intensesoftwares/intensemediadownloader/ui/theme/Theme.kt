package com.intensesoftwares.intensemediadownloader.ui.theme

import android.os.Build
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.ElevatedCard
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Surface
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

val LocalIsLiquidGlass = staticCompositionLocalOf { false }

private val SupportsNativeBlur = Build.VERSION.SDK_INT >= Build.VERSION_CODES.S

// Matches Intense Media Downloader desktop palette (Intense Indigo)
private val DarkColors = darkColorScheme(
    primary = Color(0xFF5D78FF),
    onPrimary = Color.White,
    primaryContainer = Color(0xFF233063),
    onPrimaryContainer = Color(0xFFDDE3FF),
    secondary = Color(0xFF8EA1F5),
    secondaryContainer = Color(0xFF252D44),
    onSecondaryContainer = Color(0xFFDCE3F5),
    background = Color(0xFF13161C),
    surface = Color(0xFF1C2129),
    surfaceVariant = Color(0xFF252B36),
    surfaceContainerHigh = Color(0xFF212732),
    onBackground = Color(0xFFE7ECF3),
    onSurface = Color(0xFFE7ECF3),
    onSurfaceVariant = Color(0xFFA0AAB8),
    outline = Color(0xFF333B49),
    outlineVariant = Color(0xFF2A313E),
    error = Color(0xFFEF6B6B),
    errorContainer = Color(0xFF472024),
    onErrorContainer = Color(0xFFFFD6D9),
)

private val LightColors = lightColorScheme(
    primary = Color(0xFF3159CF),
    onPrimary = Color.White,
    primaryContainer = Color(0xFFE3EAFF),
    onPrimaryContainer = Color(0xFF15296B),
    secondary = Color(0xFF4F6AC7),
    secondaryContainer = Color(0xFFE6ECF8),
    onSecondaryContainer = Color(0xFF1A284A),
    background = Color(0xFFF2F4F8),
    surface = Color.White,
    surfaceVariant = Color(0xFFEAEFF7),
    surfaceContainerHigh = Color.White,
    onBackground = Color(0xFF1A202C),
    onSurface = Color(0xFF1A202C),
    onSurfaceVariant = Color(0xFF5A6577),
    outline = Color(0xFFD4DBE6),
    outlineVariant = Color(0xFFE0E6F0),
    error = Color(0xFFC53030),
    errorContainer = Color(0xFFFDE8E8),
    onErrorContainer = Color(0xFF741A1A),
)

// Translucent Liquid Glass palette; higher opacity fallback when Android < 12 RenderEffect blur is unavailable.
private val LiquidGlassColors = darkColorScheme(
    primary = Color(0xFF7B95FF),
    onPrimary = Color.White,
    primaryContainer = Color(0xCC24346B),
    onPrimaryContainer = Color(0xFFE8EDFF),
    secondary = Color(0xFF7DD3FC),
    secondaryContainer = Color(0xBA1E2E4A),
    onSecondaryContainer = Color(0xFFE2EEFF),
    background = Color.Transparent,
    surface = if (SupportsNativeBlur) Color(0x9C19233A) else Color(0xDB172035),
    surfaceVariant = if (SupportsNativeBlur) Color(0x88243252) else Color(0xD11F2B45),
    surfaceContainerLowest = if (SupportsNativeBlur) Color(0x88101729) else Color(0xE0101729),
    surfaceContainerLow = if (SupportsNativeBlur) Color(0x94162036) else Color(0xDB162036),
    surfaceContainer = if (SupportsNativeBlur) Color(0xA61A2540) else Color(0xDE1A2540),
    surfaceContainerHigh = if (SupportsNativeBlur) Color(0xC21B2642) else Color(0xED1B2642),
    surfaceContainerHighest = if (SupportsNativeBlur) Color(0xCF222F52) else Color(0xF2222F52),
    onBackground = Color(0xFFF4F7FD),
    onSurface = Color(0xFFF4F7FD),
    onSurfaceVariant = Color(0xFFC2CEE4),
    outline = Color(0x47FFFFFF),
    outlineVariant = Color(0x2BFFFFFF),
    error = Color(0xFFFF7A85),
    errorContainer = Color(0xCC4B1D26),
    onErrorContainer = Color(0xFFFFE1E4),
)

private val DefaultShapes = Shapes(
    small = RoundedCornerShape(10.dp),
    medium = RoundedCornerShape(14.dp),
    large = RoundedCornerShape(18.dp),
    extraLarge = RoundedCornerShape(22.dp),
)

private val LiquidGlassShapes = Shapes(
    small = RoundedCornerShape(12.dp),
    medium = RoundedCornerShape(18.dp),
    large = RoundedCornerShape(22.dp),
    extraLarge = RoundedCornerShape(26.dp),
)

fun isLiquidGlassTheme(themeMode: String): Boolean = themeMode == "liquid_glass"

fun isDarkThemeMode(themeMode: String, systemDark: Boolean): Boolean = when (themeMode) {
    "dark", "liquid_glass" -> true
    "light" -> false
    else -> systemDark
}

@Composable
fun ImdTheme(
    themeMode: String = "system",
    content: @Composable () -> Unit,
) {
    val liquidGlass = isLiquidGlassTheme(themeMode)
    val dark = isDarkThemeMode(themeMode, isSystemInDarkTheme())
    val scheme = when {
        liquidGlass -> LiquidGlassColors
        dark -> DarkColors
        else -> LightColors
    }
    CompositionLocalProvider(LocalIsLiquidGlass provides liquidGlass) {
        MaterialTheme(
            colorScheme = scheme,
            shapes = if (liquidGlass) LiquidGlassShapes else DefaultShapes,
            content = content,
        )
    }
}

/**
 * Full-screen atmospheric backdrop for Liquid Glass mode.
 * On Android 12+ applies subtle RenderEffect blur strictly to ambient background orbs so
 * foreground text and controls stay crisp. On Android 8-11 falls back to soft radial gradients.
 */
@Composable
fun ImdAppBackground(content: @Composable BoxScope.() -> Unit) {
    val liquidGlass = LocalIsLiquidGlass.current
    // Single stable Box root prevents resetting navigation/scroll/input state on theme switches.
    Box(
        modifier = Modifier
            .fillMaxSize()
            .then(
                if (liquidGlass) {
                    Modifier.background(
                        Brush.linearGradient(
                            colors = listOf(
                                Color(0xFF080D1C),
                                Color(0xFF0F1933),
                                Color(0xFF091426),
                            ),
                        ),
                    )
                } else {
                    Modifier.background(MaterialTheme.colorScheme.background)
                },
            ),
    ) {
        if (liquidGlass) {
            Canvas(modifier = Modifier.fillMaxSize()) {
                val maxDim = size.maxDimension
                drawCircle(
                    brush = Brush.radialGradient(
                        listOf(Color(0x6B5D78FF), Color(0x2E5D78FF), Color.Transparent),
                        center = Offset(size.width * 0.12f, size.height * 0.10f),
                        radius = maxDim * 0.42f,
                    ),
                    radius = maxDim * 0.42f,
                    center = Offset(size.width * 0.12f, size.height * 0.10f),
                )
                drawCircle(
                    brush = Brush.radialGradient(
                        listOf(Color(0x5238BDF8), Color(0x2438BDF8), Color.Transparent),
                        center = Offset(size.width * 0.92f, size.height * 0.28f),
                        radius = maxDim * 0.36f,
                    ),
                    radius = maxDim * 0.36f,
                    center = Offset(size.width * 0.92f, size.height * 0.28f),
                )
                drawCircle(
                    brush = Brush.radialGradient(
                        listOf(Color(0x47818CF8), Color(0x1E818CF8), Color.Transparent),
                        center = Offset(size.width * 0.45f, size.height * 0.88f),
                        radius = maxDim * 0.44f,
                    ),
                    radius = maxDim * 0.44f,
                    center = Offset(size.width * 0.45f, size.height * 0.88f),
                )
            }
        }
        content()
    }
}

/**
 * Theme-aware card: standard ElevatedCard in Light/Dark/System, and frosted translucent
 * glass surface with a subtle top-edge specular border in Liquid Glass mode.
 */
@Composable
fun ImdCard(
    modifier: Modifier = Modifier,
    shape: Shape = MaterialTheme.shapes.medium,
    content: @Composable ColumnScope.() -> Unit,
) {
    val liquidGlass = LocalIsLiquidGlass.current
    if (!liquidGlass) {
        ElevatedCard(modifier = modifier, shape = shape, content = content)
    } else {
        Surface(
            modifier = modifier.border(
                BorderStroke(
                    width = 1.dp,
                    brush = Brush.verticalGradient(
                        listOf(
                            Color(0x38FFFFFF),
                            Color(0x12FFFFFF),
                        ),
                    ),
                ),
                shape = shape,
            ),
            shape = shape,
            color = if (SupportsNativeBlur) Color(0x6E1B2744) else Color(0xBD18233C),
            tonalElevation = 0.dp,
            // Zero elevation avoids dark inner shadow artifacts behind translucent glass surfaces.
            shadowElevation = 0.dp,
        ) {
            Column(content = content)
        }
    }
}

@Composable
fun imdNavBarContainerColor(): Color = if (LocalIsLiquidGlass.current) {
    if (SupportsNativeBlur) Color(0xB8111A2E) else Color(0xEB111A2E)
} else {
    MaterialTheme.colorScheme.surfaceContainer
}

@Composable
fun imdDialogContainerColor(): Color = if (LocalIsLiquidGlass.current) {
    if (SupportsNativeBlur) Color(0xE018233C) else Color(0xF518233C)
} else {
    MaterialTheme.colorScheme.surfaceContainerHigh
}

@Composable
fun imdGlassBorderStroke(width: Dp = 1.dp): BorderStroke? = if (LocalIsLiquidGlass.current) {
    BorderStroke(width, Color(0x2EFFFFFF))
} else {
    null
}

@Composable
fun imdCardElevation() = CardDefaults.elevatedCardElevation()

