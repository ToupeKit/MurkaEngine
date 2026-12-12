package com.kbs.murkaengine.editor.ui.theme

import com.kbs.murkaengine.editor.settings.SeedColor
import org.junit.Assert.assertTrue
import org.junit.Test

class SeedSchemeTest {
    private fun luminance(argb: Int): Double {
        fun ch(v: Int): Double {
            val c = v / 255.0
            return if (c <= 0.04045) c / 12.92 else Math.pow((c + 0.055) / 1.055, 2.4)
        }
        return 0.2126 * ch(argb shr 16 and 0xFF) + 0.7152 * ch(argb shr 8 and 0xFF) + 0.0722 * ch(argb and 0xFF)
    }

    private fun contrast(a: Int, b: Int): Double {
        val (l1, l2) = listOf(luminance(a), luminance(b)).sortedDescending()
        return (l1 + 0.05) / (l2 + 0.05)
    }

    @Test
    fun everySeedGivesReadableSchemes() {
        for (seed in SeedColor.entries.mapNotNull { s -> s.argb?.let { s to it.toInt() } }) {
            for (dark in listOf(false, true)) {
                val r = SeedRoles(seed.second, dark, neutral = seed.first == SeedColor.Gray)
                val name = "${seed.first} dark=$dark"
                assertTrue(name, contrast(r.primary, r.onPrimary) >= 4.5)
                assertTrue(name, contrast(r.surface, r.onSurface) >= 7.0)
                assertTrue(name, contrast(r.primaryContainer, r.onPrimaryContainer) >= 4.5)
                assertTrue(name, (luminance(r.surface) < 0.05) == dark)
            }
        }
    }
}
