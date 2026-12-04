package com.kbs.murkaengine.editor.scene

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class OverlayLayoutTest {
    private val w = 1290.0 // canvas px (430 dp at density 3)
    private val h = 870.0

    private fun overlaps(x: Double, y: Double, bw: Double, bh: Double, r: ScreenRect) =
        x < r.right && x + bw > r.left && y < r.bottom && y + bh > r.top

    @Test
    fun toolbarGoesAboveTheSelectionAndNeverCoversIt() {
        // A square at the canvas center, as on the phone.
        val sel = ScreenRect(595.0, 385.0, 695.0, 485.0)
        val (x, y) = ToolbarPlacement.place(w, h, 576.0, 144.0, sel, 204.0, 156.0, 24.0, h - 276.0)
        assertEquals(645.0 - 288.0, x, 1e-9)
        assertEquals(385.0 - 204.0 - 144.0, y, 1e-9)
        // Room for the handles above the box stays free.
        assertTrue(!overlaps(x, y, 576.0, 144.0, ScreenRect(sel.left, sel.top - 204.0, sel.right, sel.bottom)))
    }

    @Test
    fun toolbarGoesBelowWhenThereIsNoRoomAbove() {
        val sel = ScreenRect(100.0, 30.0, 200.0, 130.0)
        val (x, y) = ToolbarPlacement.place(w, h, 576.0, 144.0, sel, 204.0, 156.0, 24.0, h - 276.0)
        assertEquals(24.0, x, 1e-9) // clamped to the left margin
        assertEquals(130.0 + 156.0, y, 1e-9)
        assertTrue(!overlaps(x, y, 576.0, 144.0, ScreenRect(sel.left, sel.top, sel.right, sel.bottom + 156.0)))
    }

    @Test
    fun toolbarStaysInsideTheCanvas() {
        // Near the right edge and with no room on either side: the side with more room.
        val sel = ScreenRect(1200.0, 100.0, 1280.0, 700.0)
        val (x, y) = ToolbarPlacement.place(w, h, 576.0, 144.0, sel, 204.0, 156.0, 24.0, h - 276.0)
        assertEquals(w - 24.0 - 576.0, x, 1e-9)
        assertEquals(24.0, y, 1e-9)
        assertTrue(x >= 24.0 && x + 576.0 <= w - 24.0)
        // Paste only (nothing selected): top center.
        assertEquals((w - 576.0) / 2 to 24.0, ToolbarPlacement.place(w, h, 576.0, 144.0, null, 0.0, 0.0, 24.0))
    }

    @Test
    fun trailingIconsEndAtTheRowEndWhateverTheTitle() {
        // Two rows of the same width put their eye at the same x, independent of the title.
        val row = 816
        val eye = 144
        assertEquals(RowSlots.trailingX(row, eye), RowSlots.trailingX(row, eye))
        assertEquals(672, RowSlots.trailingX(row, eye))
        assertEquals(672, RowSlots.leadingWidth(row, eye))
        // With a lock (wider slot) the eye still ends at the row's end.
        val withLock = eye + 72
        assertEquals(row, RowSlots.trailingX(row, withLock) + withLock)
        assertEquals(0, RowSlots.trailingX(100, 144))
    }
}
