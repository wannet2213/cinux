package com.terapp.linux.ui.theme

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily

object TerAppColors {
    val Background = Color(0xFF0B0E14)
    val Surface = Color(0xFF111622)
    val SurfaceElevated = Color(0xFF161D2C)
    val Border = Color(0xFF1A2233)
    val TextPrimary = Color(0xFFE2E8F0)
    val TextMuted = Color(0xFF94A3B8)
    val Emerald = Color(0xFF34D399)
    val Cyan = Color(0xFF38BDF8)
    val Amber = Color(0xFFF59E0B)
    val Error = Color(0xFFF87171)
}

private val TerAppDarkScheme = darkColorScheme(
    primary = TerAppColors.Cyan,
    onPrimary = TerAppColors.Background,
    secondary = TerAppColors.Emerald,
    onSecondary = TerAppColors.Background,
    tertiary = TerAppColors.Amber,
    background = TerAppColors.Background,
    onBackground = TerAppColors.TextPrimary,
    surface = TerAppColors.Surface,
    onSurface = TerAppColors.TextPrimary,
    surfaceVariant = TerAppColors.SurfaceElevated,
    onSurfaceVariant = TerAppColors.TextMuted,
    outline = TerAppColors.Border,
    error = TerAppColors.Error
)

@Composable
fun TerAppTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = TerAppDarkScheme,
        typography = Typography().copy(),
        content = content
    )
}

val MonoFont = FontFamily.Monospace
