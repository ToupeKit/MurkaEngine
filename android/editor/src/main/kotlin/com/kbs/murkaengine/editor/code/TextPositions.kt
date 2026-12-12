package com.kbs.murkaengine.editor.code

/**
 * Engine positions count characters (Unicode code points, murka-lang `source.rs`); the
 * editor's text is UTF-16. These convert between them inside one line.
 */
object TextPositions {
    /** The UTF-16 index in [line] of the 1-based code point column [col] (clamped). */
    fun utf16Index(line: CharSequence, col: Int): Int {
        var index = 0
        var remaining = col - 1
        while (remaining > 0 && index < line.length) {
            index += if (Character.isHighSurrogate(line[index]) && index + 1 < line.length &&
                Character.isLowSurrogate(line[index + 1])
            ) {
                2
            } else {
                1
            }
            remaining--
        }
        return index
    }

    /**
     * The UTF-16 range `[start, end)` in [line] for a diagnostic at [col] that underlines
     * [len] code points (`len < 0`: to the end of the line). An empty range is widened to
     * one character when the line has one, so the underline stays visible.
     */
    fun range(line: CharSequence, col: Int, len: Int): IntRange {
        val start = utf16Index(line, col.coerceAtLeast(1))
        var end = if (len < 0) line.length else {
            val sub = line.subSequence(start, line.length)
            start + utf16Index(sub, len + 1)
        }
        end = end.coerceIn(start, line.length)
        if (end == start) {
            return when {
                start < line.length -> start until start + 1
                start > 0 -> (start - 1) until start
                else -> start until start
            }
        }
        return start until end
    }
}
