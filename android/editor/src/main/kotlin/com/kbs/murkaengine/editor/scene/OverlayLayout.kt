package com.kbs.murkaengine.editor.scene

import kotlin.math.max
import kotlin.math.min

/** An axis-aligned rectangle in screen pixels (y down). */
data class ScreenRect(val left: Double, val top: Double, val right: Double, val bottom: Double) {
    val centerX: Double get() = (left + right) / 2
}

/**
 * Where the selection toolbar goes (like a text-selection toolbar): above the selection's
 * on-screen bounds, else below them, centered on the selection and kept inside the canvas.
 * It never covers the selection or its handles unless neither side has room; then it takes
 * the side with more room, at the canvas edge.
 */
object ToolbarPlacement {
    /**
     * The top-left of a [barW] x [barH] toolbar on a [canvasW] x [canvasH] canvas. [sel]: the
     * selection's box on screen (null: no selection, the toolbar goes top-center).
     * [gapAbove]/[gapBelow]: room the handles and the name label take beyond the box;
     * [margin]: distance kept from the canvas edges; [bottomLimit]: the lowest y the bar may
     * reach (above the "+ Add" row).
     */
    fun place(
        canvasW: Double,
        canvasH: Double,
        barW: Double,
        barH: Double,
        sel: ScreenRect?,
        gapAbove: Double,
        gapBelow: Double,
        margin: Double,
        bottomLimit: Double = canvasH - margin,
    ): Pair<Double, Double> {
        val minX = margin
        val maxX = max(minX, canvasW - margin - barW)
        if (sel == null) return ((canvasW - barW) / 2).coerceIn(minX, maxX) to margin
        val x = (sel.centerX - barW / 2).coerceIn(minX, maxX)
        val above = sel.top - gapAbove - barH
        // A selection scrolled out of the canvas still gets a toolbar inside it.
        val minY = margin
        val maxY = max(minY, min(bottomLimit - barH, canvasH - margin - barH))
        if (above >= margin) return x to above.coerceIn(minY, maxY)
        val below = sel.bottom + gapBelow
        if (below + barH <= bottomLimit) return x to below.coerceIn(minY, maxY)
        // No room on either side: the side with more room, at the canvas edge.
        val roomAbove = sel.top - margin
        val roomBelow = bottomLimit - sel.bottom
        return x to if (roomAbove >= roomBelow) margin else max(margin, min(bottomLimit - barH, canvasH - margin - barH))
    }
}

/** Trailing slots of list rows (Layers): they end at the row's end, whatever the title. */
object RowSlots {
    /** The width left for the leading part (icon, title, badge). */
    fun leadingWidth(rowWidth: Int, trailingWidth: Int): Int = (rowWidth - trailingWidth).coerceAtLeast(0)

    /** The x of the trailing slot (lock and eye). */
    fun trailingX(rowWidth: Int, trailingWidth: Int): Int = (rowWidth - trailingWidth).coerceAtLeast(0)
}
