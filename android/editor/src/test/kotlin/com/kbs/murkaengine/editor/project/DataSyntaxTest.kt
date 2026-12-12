package com.kbs.murkaengine.editor.project

import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class DataSyntaxTest {
    @Test
    fun readsEveryValueKind() {
        assertEquals(DataValue.Nil, parseValue("nil"))
        assertEquals(DataValue.Bool(true), parseValue("true"))
        assertEquals(DataValue.Int(42), parseValue("42"))
        assertEquals(DataValue.Int(-7), parseValue("-7"))
        assertEquals(DataValue.Int(255), parseValue("0xFF"))
        assertEquals(DataValue.Int(5), parseValue("0b101"))
        assertEquals(DataValue.Int(1000), parseValue("1_000"))
        assertEquals(DataValue.Float(0.001), parseValue("1e-3"))
        assertEquals(DataValue.Float(-0.25), parseValue("-0.25"))
        assertEquals(DataValue.Str("a\"b\nc"), parseValue("\"a\\\"b\\nc\""))
        assertEquals(DataValue.Str("кот"), parseValue("'кот'"))
        assertEquals(DataValue.Str("é"), parseValue("\"\\u{e9}\""))
        assertEquals(DataValue.Res("cat.png"), parseValue("res(\"cat.png\")"))
        assertEquals(
            DataValue.Typed("RGB", listOf(DataValue.Int(1), DataValue.Int(2), DataValue.Int(3)), emptyList()),
            parseValue("RGB(1, 2, 3)"),
        )
        assertEquals(
            DataValue.MapValue(listOf("a" to DataValue.Int(1), "two words" to DataValue.ListValue(listOf(DataValue.Int(2))))),
            parseValue("{a: 1, \"two words\": [2,],}"),
        )
    }

    @Test
    fun newlinesInsideBracketsAndCommentsAreIgnored() {
        val v = parseValue("[\n    1, # one\n    2,\n]")
        assertEquals(DataValue.ListValue(listOf(DataValue.Int(1), DataValue.Int(2))), v)
    }

    @Test
    fun rejectsBrokenText() {
        assertThrows(DataSyntaxException::class.java) { parseValue("\"open") }
        assertThrows(DataSyntaxException::class.java) { parseValue("\"\\q\"") }
        assertThrows(DataSyntaxException::class.java) { parseValue("[1, 2") }
        assertThrows(DataSyntaxException::class.java) { parseValue("{1: 2}") }
        assertThrows(DataSyntaxException::class.java) { parseValue("\$local") }
        assertThrows(DataSyntaxException::class.java) { parseValue("1 2") }
    }

    @Test
    fun writesLikeTheEngine() {
        assertEquals("\"a\\\"b\\\\c\\n\\t\"", quote("a\"b\\c\n\t"))
        assertEquals("\"\\u{1}\"", quote("\u0001"))
        assertEquals("2.0", formatFloat(2.0))
        assertEquals("0.001", formatFloat(0.001))
        assertEquals("100.0", formatFloat(100.0))
        assertEquals("-0.25", formatFloat(-0.25))
        assertEquals("1e-7", formatFloat(1e-7))
        // Keywords and non-identifiers are quoted as map keys.
        val m = DataValue.MapValue(listOf("end" to DataValue.Int(1), "ok" to DataValue.Int(2), "a b" to DataValue.Int(3)))
        assertEquals("{\"end\": 1, ok: 2, \"a b\": 3}", inline(m))
    }

    @Test
    fun longValuesAreSplitOneElementPerLine() {
        val scenes = DataValue.MapValue(
            listOf(
                "Menu" to DataValue.MapValue(listOf("file" to DataValue.Res("menu.mscn"), "script" to DataValue.Res("menu.murka"))),
                "Game" to DataValue.MapValue(listOf("file" to DataValue.Res("game.mscn"), "script" to DataValue.Res("game.murka"))),
            ),
        )
        val expected = """
            |scenes = {
            |    Menu: {file: res("menu.mscn"), script: res("menu.murka")},
            |    Game: {file: res("game.mscn"), script: res("game.murka")},
            |}
        """.trimMargin()
        assertEquals(expected, assignment("scenes", scenes))
    }

    @Test
    fun writtenValuesReadBack() {
        val values = listOf(
            DataValue.Str("line\nquote\" back\\ tab\t ünï"),
            DataValue.Float(1.5),
            DataValue.Int(Long.MIN_VALUE + 1),
            DataValue.ListValue(List(40) { DataValue.Int(it.toLong()) }),
        )
        for (v in values) assertEquals(v, parseValue(inline(v)))
        assertTrue(isPlainName("fpsLimit") && !isPlainName("yield") && !isPlainName("1a"))
    }
}
