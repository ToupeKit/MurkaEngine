package com.kbs.murkaengine.editor.code

import org.junit.Assert.assertEquals
import org.junit.Test

class EditorHelpersTest {
    @Test
    fun indentAfterBlockOpeners() {
        assertEquals(4, IndentRules.advanceAfter("func update(dt)"))
        assertEquals(4, IndentRules.advanceAfter("    if touch.pressed then"))
        assertEquals(4, IndentRules.advanceAfter("for i in range(3) do"))
        assertEquals(4, IndentRules.advanceAfter("else"))
        assertEquals(4, IndentRules.advanceAfter("class Player"))
        assertEquals(0, IndentRules.advanceAfter("if dead then return end"))
        assertEquals(0, IndentRules.advanceAfter("x = 5"))
        assertEquals(0, IndentRules.advanceAfter("print(\"if then\") # else"))
        assertEquals(0, IndentRules.advanceAfter(""))
    }

    @Test
    fun codePointColumnsToUtf16() {
        assertEquals(0, TextPositions.utf16Index("abc", 1))
        assertEquals(2, TextPositions.utf16Index("abc", 3))
        assertEquals(3, TextPositions.utf16Index("abc", 10))
        // 🐱 is two UTF-16 units but one engine column.
        val line = "🐱 = 1"
        assertEquals(2, TextPositions.utf16Index(line, 2))
        assertEquals(2 until 3, TextPositions.range(line, 2, 1))
        assertEquals(0 until 2, TextPositions.range(line, 1, 1))
        assertEquals(4 until 6, TextPositions.range(line, 4, -1))
        // Empty ranges grow to one character; an empty line has none.
        assertEquals(2 until 3, TextPositions.range("abc", 3, 0))
        assertEquals(2 until 3, TextPositions.range("abc", 9, 1))
        assertEquals(0 until 0, TextPositions.range("", 1, 1))
    }
}
