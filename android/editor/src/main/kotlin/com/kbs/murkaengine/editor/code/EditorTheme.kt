package com.kbs.murkaengine.editor.code

import androidx.compose.material3.ColorScheme
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import com.materialkolor.blend.Blend
import com.materialkolor.hct.Hct
import io.github.rosemoe.sora.widget.schemes.EditorColorScheme

/**
 * The code editor's colors from the app's Material 3 scheme: surfaces, line numbers,
 * selection and diagnostics take theme roles; syntax colors are fixed hues (green strings,
 * orange numbers, ...) at a tone that reads well on the theme, harmonized toward the theme's
 * primary color so every seed color gives a calm, matching palette.
 */
object EditorTheme {
    /** Hue (HCT degrees) of each token kind; null = a theme role. */
    private val hues = mapOf(
        TokenKind.String to 140.0,
        TokenKind.Number to 55.0,
        TokenKind.Constant to 20.0,
        TokenKind.Module to 200.0,
        TokenKind.Builtin to 250.0,
        TokenKind.Definition to 85.0,
    )

    private fun syntax(hue: Double, dark: Boolean, primary: Int): Int {
        val design = Hct.from(hue, 56.0, if (dark) 78.0 else 42.0).toInt()
        return Blend.harmonize(design, primary)
    }

    fun scheme(cs: ColorScheme, dark: Boolean, black: Boolean): EditorColorScheme {
        val s = object : EditorColorScheme() {
            override fun isDark(): Boolean = dark
        }
        val background = if (black) Color.Black else cs.surface
        fun set(id: Int, c: Color) = s.setColor(id, c.toArgb())
        fun set(id: Int, argb: Int) = s.setColor(id, argb)
        val primary = cs.primary.toArgb()

        set(EditorColorScheme.WHOLE_BACKGROUND, background)
        set(EditorColorScheme.TEXT_NORMAL, cs.onSurface)
        set(EditorColorScheme.LINE_NUMBER_BACKGROUND, if (black) Color.Black else cs.surfaceContainerLow)
        set(EditorColorScheme.LINE_NUMBER, cs.onSurfaceVariant.copy(alpha = 0.7f))
        set(EditorColorScheme.LINE_NUMBER_CURRENT, cs.primary)
        set(EditorColorScheme.LINE_DIVIDER, cs.outlineVariant)
        set(EditorColorScheme.CURRENT_LINE, cs.onSurface.copy(alpha = 0.05f))
        set(EditorColorScheme.SELECTION_INSERT, cs.primary)
        set(EditorColorScheme.SELECTION_HANDLE, cs.primary)
        set(EditorColorScheme.SELECTED_TEXT_BACKGROUND, cs.primary.copy(alpha = 0.28f))
        set(EditorColorScheme.LINE_NUMBER_PANEL, cs.inverseSurface)
        set(EditorColorScheme.LINE_NUMBER_PANEL_TEXT, cs.inverseOnSurface)
        set(EditorColorScheme.SCROLL_BAR_THUMB, cs.onSurfaceVariant.copy(alpha = 0.35f))
        set(EditorColorScheme.SCROLL_BAR_THUMB_PRESSED, cs.primary)
        set(EditorColorScheme.SCROLL_BAR_TRACK, Color.Transparent)
        set(EditorColorScheme.PROBLEM_ERROR, cs.error)
        set(EditorColorScheme.PROBLEM_WARNING, Color(syntax(70.0, dark, primary)))
        set(EditorColorScheme.PROBLEM_TYPO, cs.tertiary)
        set(EditorColorScheme.TEXT_ACTION_WINDOW_BACKGROUND, cs.surfaceContainerHigh)
        set(EditorColorScheme.TEXT_ACTION_WINDOW_ICON_COLOR, cs.onSurface)
        set(EditorColorScheme.HIGHLIGHTED_DELIMITERS_FOREGROUND, cs.primary)
        set(EditorColorScheme.HIGHLIGHTED_DELIMITERS_BACKGROUND, cs.primary.copy(alpha = 0.15f))
        set(EditorColorScheme.HIGHLIGHTED_DELIMITERS_UNDERLINE, Color.Transparent)
        set(EditorColorScheme.HIGHLIGHTED_DELIMITERS_BORDER, Color.Transparent)
        set(EditorColorScheme.MATCHED_TEXT_BACKGROUND, cs.tertiary.copy(alpha = 0.3f))
        set(EditorColorScheme.BLOCK_LINE, cs.outlineVariant)
        set(EditorColorScheme.BLOCK_LINE_CURRENT, cs.outline)
        set(EditorColorScheme.NON_PRINTABLE_CHAR, cs.outlineVariant)
        set(EditorColorScheme.UNDERLINE, cs.primary)

        for (kind in TokenKind.entries) {
            val hue = hues[kind]
            val argb = when {
                hue != null -> syntax(hue, dark, primary)
                kind == TokenKind.Keyword -> primary
                kind == TokenKind.Interpolation -> cs.tertiary.toArgb()
                kind == TokenKind.Comment -> cs.onSurfaceVariant.copy(alpha = 0.75f).toArgb()
                kind == TokenKind.Operator -> cs.onSurfaceVariant.toArgb()
                else -> cs.onSurface.toArgb()
            }
            set(MurkaColors.id(kind), argb)
        }
        return s
    }
}
