package com.kbs.murkaengine.editor.ui.theme

import com.materialkolor.dynamiccolor.DynamicScheme
import com.materialkolor.dynamiccolor.MaterialDynamicColors
import com.materialkolor.hct.Hct
import com.materialkolor.scheme.SchemeNeutral
import com.materialkolor.scheme.SchemeTonalSpot

/**
 * A full Material 3 color scheme generated from one seed color (HCT tonal palettes), as ARGB
 * ints. Tonal spot is the scheme Android itself uses for wallpaper colors: calm tones even
 * for a saturated seed. [neutral] gives the near-gray scheme for the Gray seed.
 */
class SeedRoles(seed: Int, val isDark: Boolean, neutral: Boolean = false) {
    private val scheme: DynamicScheme =
        if (neutral) SchemeNeutral(Hct.fromInt(seed), isDark, 0.0) else SchemeTonalSpot(Hct.fromInt(seed), isDark, 0.0)
    private val c = MaterialDynamicColors()

    val primary = scheme.getArgb(c.primary)
    val onPrimary = scheme.getArgb(c.onPrimary)
    val primaryContainer = scheme.getArgb(c.primaryContainer)
    val onPrimaryContainer = scheme.getArgb(c.onPrimaryContainer)
    val inversePrimary = scheme.getArgb(c.inversePrimary)
    val secondary = scheme.getArgb(c.secondary)
    val onSecondary = scheme.getArgb(c.onSecondary)
    val secondaryContainer = scheme.getArgb(c.secondaryContainer)
    val onSecondaryContainer = scheme.getArgb(c.onSecondaryContainer)
    val tertiary = scheme.getArgb(c.tertiary)
    val onTertiary = scheme.getArgb(c.onTertiary)
    val tertiaryContainer = scheme.getArgb(c.tertiaryContainer)
    val onTertiaryContainer = scheme.getArgb(c.onTertiaryContainer)
    val background = scheme.getArgb(c.background)
    val onBackground = scheme.getArgb(c.onBackground)
    val surface = scheme.getArgb(c.surface)
    val onSurface = scheme.getArgb(c.onSurface)
    val surfaceVariant = scheme.getArgb(c.surfaceVariant)
    val onSurfaceVariant = scheme.getArgb(c.onSurfaceVariant)
    val surfaceTint = scheme.getArgb(c.surfaceTint)
    val inverseSurface = scheme.getArgb(c.inverseSurface)
    val inverseOnSurface = scheme.getArgb(c.inverseOnSurface)
    val error = scheme.getArgb(c.error)
    val onError = scheme.getArgb(c.onError)
    val errorContainer = scheme.getArgb(c.errorContainer)
    val onErrorContainer = scheme.getArgb(c.onErrorContainer)
    val outline = scheme.getArgb(c.outline)
    val outlineVariant = scheme.getArgb(c.outlineVariant)
    val scrim = scheme.getArgb(c.scrim)
    val surfaceBright = scheme.getArgb(c.surfaceBright)
    val surfaceDim = scheme.getArgb(c.surfaceDim)
    val surfaceContainer = scheme.getArgb(c.surfaceContainer)
    val surfaceContainerHigh = scheme.getArgb(c.surfaceContainerHigh)
    val surfaceContainerHighest = scheme.getArgb(c.surfaceContainerHighest)
    val surfaceContainerLow = scheme.getArgb(c.surfaceContainerLow)
    val surfaceContainerLowest = scheme.getArgb(c.surfaceContainerLowest)
    val primaryFixed = scheme.getArgb(c.primaryFixed)
    val primaryFixedDim = scheme.getArgb(c.primaryFixedDim)
    val onPrimaryFixed = scheme.getArgb(c.onPrimaryFixed)
    val onPrimaryFixedVariant = scheme.getArgb(c.onPrimaryFixedVariant)
    val secondaryFixed = scheme.getArgb(c.secondaryFixed)
    val secondaryFixedDim = scheme.getArgb(c.secondaryFixedDim)
    val onSecondaryFixed = scheme.getArgb(c.onSecondaryFixed)
    val onSecondaryFixedVariant = scheme.getArgb(c.onSecondaryFixedVariant)
    val tertiaryFixed = scheme.getArgb(c.tertiaryFixed)
    val tertiaryFixedDim = scheme.getArgb(c.tertiaryFixedDim)
    val onTertiaryFixed = scheme.getArgb(c.onTertiaryFixed)
    val onTertiaryFixedVariant = scheme.getArgb(c.onTertiaryFixedVariant)
}
