package com.kbs.murkaengine.editor.ui.components

import androidx.compose.ui.unit.dp
import org.junit.Assert.assertEquals
import org.junit.Test

/** The single-line rule of ChoiceGroup (the Export dialog's ABI buttons). */
class ChoiceLayoutTest {
    // Export dialog on a 1080 px portrait phone (~384 dp): 94 % of the window minus the
    // dialog's 24 dp side paddings.
    private val portrait = 384.dp * 0.94f - 48.dp

    @Test
    fun wideWindowsKeepTheIcons() {
        assertEquals(ChoiceLayout.RowWithIcons, ChoiceLayout.of(available = 600.dp, count = 3, widestLabel = 80.dp, hasIcons = true))
    }

    @Test
    fun portraitDropsTheIconsBeforeALabelBreaks() {
        // "armeabi-v7a" at 100 % font size is about 75 dp wide: no room for the icon too.
        assertEquals(ChoiceLayout.RowWithoutIcons, ChoiceLayout.of(portrait, 3, 75.dp, hasIcons = true))
    }

    @Test
    fun largeFontsStackTheButtons() {
        // The same label at 130 % does not fit a third of the dialog even without the icon.
        assertEquals(ChoiceLayout.Stacked, ChoiceLayout.of(portrait, 3, 75.dp * 1.3f, hasIcons = true))
    }

    @Test
    fun withoutIconsOnlyTheTextCounts() {
        assertEquals(ChoiceLayout.RowWithIcons, ChoiceLayout.of(portrait, 3, 75.dp, hasIcons = false))
        assertEquals(ChoiceLayout.RowWithIcons, ChoiceLayout.of(portrait, 0, 500.dp, hasIcons = true))
    }
}
