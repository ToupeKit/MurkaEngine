package com.kbs.murkaengine.editor.ui.format

import org.junit.Assert.assertEquals
import org.junit.Test

class RelativeTimeTest {
    private val now = 1_800_000_000_000L
    private fun ago(ms: Long) = RelativeTime.of(now - ms, now)

    @Test
    fun buckets() {
        assertEquals(RelativeTime.JustNow, ago(0))
        assertEquals(RelativeTime.JustNow, ago(59_999))
        assertEquals(RelativeTime.JustNow, ago(-30_000)) // a slightly fast clock
        assertEquals(RelativeTime.Minutes(1), ago(60_000))
        assertEquals(RelativeTime.Minutes(59), ago(3_599_999))
        assertEquals(RelativeTime.Hours(1), ago(3_600_000))
        assertEquals(RelativeTime.Hours(23), ago(86_399_999))
        assertEquals(RelativeTime.Yesterday, ago(86_400_000))
        assertEquals(RelativeTime.Days(2), ago(2 * 86_400_000L))
        assertEquals(RelativeTime.Days(6), ago(7 * 86_400_000L - 1))
        assertEquals(RelativeTime.OnDate(now - 7 * 86_400_000L), ago(7 * 86_400_000L))
        assertEquals(RelativeTime.OnDate(now + 3_600_000), ago(-3_600_000))
    }
}
