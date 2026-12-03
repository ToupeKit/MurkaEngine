package com.kbs.murkaengine.editor.project

import org.junit.Assert.assertEquals
import org.junit.Test

class FpsSliderTest {
    @Test
    fun positionsAreFramesPerSecondThenUnlimited() {
        assertEquals(10, FpsSlider.fpsAt(10f))
        assertEquals(60, FpsSlider.fpsAt(60.4f))
        assertEquals(144, FpsSlider.fpsAt(144f))
        assertEquals(FpsSlider.UNLIMITED, FpsSlider.fpsAt(145f))
        assertEquals(10, FpsSlider.fpsAt(-3f))
        assertEquals(FpsSlider.UNLIMITED, FpsSlider.fpsAt(999f))
    }

    @Test
    fun manifestValuesFindTheirPosition() {
        assertEquals(60f, FpsSlider.positionOf(60))
        assertEquals(145f, FpsSlider.positionOf(0))
        assertEquals(144f, FpsSlider.positionOf(240))
        assertEquals(10f, FpsSlider.positionOf(5))
        for (fps in listOf(0, 10, 30, 60, 90, 120, 144)) {
            assertEquals(fps, FpsSlider.fpsAt(FpsSlider.positionOf(fps)))
        }
        assertEquals(10f..145f, FpsSlider.range)
    }
}
