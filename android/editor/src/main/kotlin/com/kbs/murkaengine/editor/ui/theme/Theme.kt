package com.kbs.murkaengine.editor.ui.theme

import android.os.Build
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialExpressiveTheme
import androidx.compose.material3.MotionScheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import com.kbs.murkaengine.editor.settings.AppSettings
import com.kbs.murkaengine.editor.settings.SeedColor
import com.kbs.murkaengine.editor.settings.ThemeMode

/** True when the app shows a dark scheme for these settings. */
@Composable
fun AppSettings.isDark(): Boolean = when (theme) {
    ThemeMode.System -> isSystemInDarkTheme()
    ThemeMode.Light -> false
    ThemeMode.Dark, ThemeMode.Black -> true
}

fun seedColorScheme(seedArgb: Int, dark: Boolean, neutral: Boolean): ColorScheme {
    val r = SeedRoles(seedArgb, dark, neutral)
    // Every role is set, so the base scheme only provides the type.
    val base = if (dark) darkColorScheme() else lightColorScheme()
    return base.copy(
        primary = Color(r.primary),
        onPrimary = Color(r.onPrimary),
        primaryContainer = Color(r.primaryContainer),
        onPrimaryContainer = Color(r.onPrimaryContainer),
        inversePrimary = Color(r.inversePrimary),
        secondary = Color(r.secondary),
        onSecondary = Color(r.onSecondary),
        secondaryContainer = Color(r.secondaryContainer),
        onSecondaryContainer = Color(r.onSecondaryContainer),
        tertiary = Color(r.tertiary),
        onTertiary = Color(r.onTertiary),
        tertiaryContainer = Color(r.tertiaryContainer),
        onTertiaryContainer = Color(r.onTertiaryContainer),
        background = Color(r.background),
        onBackground = Color(r.onBackground),
        surface = Color(r.surface),
        onSurface = Color(r.onSurface),
        surfaceVariant = Color(r.surfaceVariant),
        onSurfaceVariant = Color(r.onSurfaceVariant),
        surfaceTint = Color(r.surfaceTint),
        inverseSurface = Color(r.inverseSurface),
        inverseOnSurface = Color(r.inverseOnSurface),
        error = Color(r.error),
        onError = Color(r.onError),
        errorContainer = Color(r.errorContainer),
        onErrorContainer = Color(r.onErrorContainer),
        outline = Color(r.outline),
        outlineVariant = Color(r.outlineVariant),
        scrim = Color(r.scrim),
        surfaceBright = Color(r.surfaceBright),
        surfaceDim = Color(r.surfaceDim),
        surfaceContainer = Color(r.surfaceContainer),
        surfaceContainerHigh = Color(r.surfaceContainerHigh),
        surfaceContainerHighest = Color(r.surfaceContainerHighest),
        surfaceContainerLow = Color(r.surfaceContainerLow),
        surfaceContainerLowest = Color(r.surfaceContainerLowest),
        primaryFixed = Color(r.primaryFixed),
        primaryFixedDim = Color(r.primaryFixedDim),
        onPrimaryFixed = Color(r.onPrimaryFixed),
        onPrimaryFixedVariant = Color(r.onPrimaryFixedVariant),
        secondaryFixed = Color(r.secondaryFixed),
        secondaryFixedDim = Color(r.secondaryFixedDim),
        onSecondaryFixed = Color(r.onSecondaryFixed),
        onSecondaryFixedVariant = Color(r.onSecondaryFixedVariant),
        tertiaryFixed = Color(r.tertiaryFixed),
        tertiaryFixedDim = Color(r.tertiaryFixedDim),
        onTertiaryFixed = Color(r.onTertiaryFixed),
        onTertiaryFixedVariant = Color(r.onTertiaryFixedVariant),
    )
}

/**
 * The Black (AMOLED) variant of a dark scheme: the background is pure black and every
 * container moves one step darker, so cards and sheets still stand out from it.
 */
fun ColorScheme.blackened(): ColorScheme = copy(
    background = Color.Black,
    surface = Color.Black,
    surfaceDim = Color.Black,
    surfaceContainerLowest = Color.Black,
    surfaceContainerLow = surfaceContainerLowest,
    surfaceContainer = surfaceContainerLow,
    surfaceContainerHigh = surfaceContainer,
    surfaceContainerHighest = surfaceContainerHigh,
)

@Composable
fun MurkaTheme(settings: AppSettings, content: @Composable () -> Unit) {
    val dark = settings.isDark()
    val context = LocalContext.current
    val scheme = remember(settings.seed, settings.theme, dark) {
        val base = if (settings.seed == SeedColor.Wallpaper && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            if (dark) dynamicDarkColorScheme(context) else dynamicLightColorScheme(context)
        } else {
            val seed = (settings.seed.argb ?: SeedColor.Purple.argb!!).toInt()
            seedColorScheme(seed, dark, neutral = settings.seed == SeedColor.Gray)
        }
        if (settings.theme == ThemeMode.Black) base.blackened() else base
    }
    MaterialExpressiveTheme(
        colorScheme = scheme,
        motionScheme = MotionScheme.expressive(),
        content = content,
    )
}
