package com.kbs.murkaengine.editor.project

import com.kbs.murkaengine.editor.scene.SceneNames
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

/** M16 part 3E: names of any script in the data reader and the scene editor's dialogs. */
class M16NamesTest {
    @Test
    fun theReaderTakesBareAndQuotedKeysOfAnyScript() {
        assertEquals(
            DataValue.MapValue(listOf("Кот" to DataValue.Int(1), "їжак_2" to DataValue.Int(2), "КотПёс" to DataValue.Bool(true))),
            parseValue("{Кот: 1, їжак_2: 2, КотПёс: true}"),
        )
        assertEquals(
            DataValue.MapValue(listOf("Кот" to DataValue.Int(1), "Кот Пёс" to DataValue.Str("ґ"))),
            parseValue("{\"Кот\": 1, \"Кот Пёс\": \"ґ\"}"),
        )
        // A letter outside the BMP (two UTF-16 units) is a letter too.
        assertEquals(DataValue.MapValue(listOf("a\uD840\uDC00" to DataValue.Int(3))), parseValue("{a\uD840\uDC00: 3}"))
        // A typed value with a Cyrillic named argument.
        assertEquals(
            DataValue.Typed("Vec2", emptyList(), listOf("ширина" to DataValue.Int(4))),
            parseValue("Vec2(ширина = 4)"),
        )
    }

    @Test
    fun theReaderRefusesWhatIsNotAName() {
        // An emoji, a separate accent mark, other-script digits: not part of a bare key.
        val emoji = assertThrows(DataSyntaxException::class.java) { parseValue("{Кот😺: 1}") }
        assertTrue(emoji.message, emoji.message!!.contains("😺"))
        assertThrows(DataSyntaxException::class.java) { parseValue("{и\u0306: 1}") }
        assertThrows(DataSyntaxException::class.java) { parseValue("{x٣: 1}") }
        assertThrows(DataSyntaxException::class.java) { parseValue("{Кот Пёс: 1}") }
    }

    @Test
    fun writersKeepAsciiBareKeysAndQuoteTheRest() {
        val map = DataValue.MapValue(listOf("Кот" to DataValue.Int(1), "cat" to DataValue.Int(2), "Кот Пёс" to DataValue.Int(3)))
        val text = inline(map)
        assertEquals("{\"Кот\": 1, cat: 2, \"Кот Пёс\": 3}", text)
        assertEquals(map, parseValue(text))
        // The long form too.
        val long = DataValue.MapValue((1..12).map { "Ключ$it" to DataValue.Str("значение номер $it") })
        val written = assignment("data", long)
        assertTrue(written, written.contains("\n    \"Ключ1\": "))
        assertEquals(long, parseValue(written.removePrefix("data = ")))
        assertFalse(isPlainName("Кот"))
        assertTrue(isPlainName("cat") && isScriptName("Кот"))
    }

    @Test
    fun nameRulesMirrorTheEngine() {
        for (good in listOf("Кот", "КотПёс", "їжак", "Ґанок", "ёжик", "йод", "уровень2", "_кот", "Player", "позицияX", "a\uD840\uDC00")) {
            assertTrue(good, isScriptName(good) && SceneNames.isValid(good))
        }
        for (bad in listOf("Кот Пёс", "Кот😺", "😺", "2кот", "", "кот-пёс", "м'ята", "x²", "x٣", "и\u0306", "end", "class", "yield", "nil")) {
            assertFalse(bad, isScriptName(bad) || SceneNames.isValid(bad))
        }
        // Look-alike keywords (`еnd` with a Cyrillic е) have the shape of a name; the engine
        // explains the refusal when the name is written.
        assertTrue(hasNameShape("\u0435nd"))
        // Scene names take any letters since part 3S (M16FileNamesTest).
        assertTrue(SceneNames.isSceneName("Уровень1"))
        assertTrue(SceneNames.isSceneName("Level1"))
    }
}
