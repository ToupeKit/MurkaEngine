package com.kbs.murkaengine.editor.project

/**
 * The max-FPS slider (docs/editor-ui.md): positions 10..144 are that many frames per second,
 * one more position after 144 is "Unlimited" (`game.fpsLimit = 0`).
 */
object FpsSlider {
    const val MIN = 10
    const val MAX = 144
    const val UNLIMITED_POSITION = MAX + 1
    const val UNLIMITED = 0

    val range: ClosedFloatingPointRange<Float> = MIN.toFloat()..UNLIMITED_POSITION.toFloat()

    fun fpsAt(position: Float): Int {
        val p = Math.round(position).coerceIn(MIN, UNLIMITED_POSITION)
        return if (p == UNLIMITED_POSITION) UNLIMITED else p
    }

    /** Where a manifest value sits; values the slider cannot show go to the nearest end. */
    fun positionOf(fps: Int): Float = when {
        fps <= 0 -> UNLIMITED_POSITION.toFloat()
        else -> fps.coerceIn(MIN, MAX).toFloat()
    }
}
