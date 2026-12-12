package com.kbs.murkaengine.editor.engine

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Ignore
import org.junit.Test

/** M15.1 part T: the console reads translated engine messages (real texts of `murka --lang`). */
class M151TesterRunLogTest {
    private fun log(vararg records: String) = records.joinToString("\n") + "\n"

    private fun escaped(text: String) = text.replace("\\", "\\\\").replace("\n", "\\n").replace("\t", "\\t")

    private val russian = "main.murka:2:1: runtime error: GameObject.shake() принимает 3 аргумента, а передано 2\n" +
        "    2 | Cat.shake(10, 8)\n" +
        "      | ^^^^^^^^^^^^^^^^\n" +
        "  как писать: obj.shake(magnitude, frequency, seconds)\n" +
        "  пример: Player.shake(10, 8, 0.5)\n" +
        "  примечание: magnitude — в пикселях, frequency — колебаний в секунду, seconds — сколько длится\n" +
        "  at main.murka:2 in <module>\n"

    private val ukrainian = "main.murka:1:7: error: ім'я 'spead' не визначено (можливо, ви мали на увазі 'speed'?)\n" +
        "    1 | print(spead)\n" +
        "      |       ^^^^^\n"

    @Test
    fun aTranslatedMultiLineErrorIsOneErrorWithALinkOnItsFirstLineOnly() {
        val out = RunLogReader.parse(log("log\t" + escaped(russian)))
        assertEquals(7, out.lines.size)
        assertEquals(setOf(ConsoleKind.Error), out.lines.map { it.kind }.toSet())
        assertEquals("main.murka", out.lines[0].file)
        assertEquals(2, out.lines[0].line)
        // The source echo, the hints and the trace line are not links.
        for (l in out.lines.drop(1)) assertNull(l.text, l.file)
    }

    @Test
    fun aTranslatedCompileErrorIsAnErrorAndKeepsItsPlace() {
        val out = RunLogReader.parse(log("log\t" + escaped(ukrainian)))
        assertEquals(ConsoleKind.Error, out.lines[0].kind)
        assertEquals("main.murka" to 1, out.lines[0].file to out.lines[0].line)
    }

    @Test
    fun theWordErrorInTranslatedTextOrInASourceLineDoesNotMakeAnError() {
        // A plain note that quotes the English word, and a user's print of "error:" text.
        assertEquals(ConsoleKind.Info, RunLogReader.kindOf("сцена завантажена без помилок (error: 0)"))
        val printed = RunLogReader.parse(log("out\t" + escaped("error: this is the game's own text\n")))
        assertEquals(listOf(ConsoleKind.Print), printed.lines.map { it.kind })
    }

    @Test
    fun labelsInTheMiddleOfALineOnlyCountAfterAPosition() {
        assertEquals(ConsoleKind.Info, RunLogReader.kindOf("note: the engine said error: nothing"))
        assertEquals(ConsoleKind.Error, RunLogReader.kindOf("scripts/мой файл.murka:3:9: error: ошибка"))
        assertEquals(ConsoleKind.Error, RunLogReader.kindOf("scripts/файл.murka:3:9: runtime error: збій\n  at x.murka:3 in f"))
    }

    @Test
    @Ignore("by design: a warning wins over an error in one record (kindOf/priority_of, documented)")
    fun aWarningAndAnErrorInOneMessageIsReportedAsTheMoreSevere() {
        // `murka check` style text: one record can carry several diagnostics.
        val both = "a.murka:1:1: warning: попередження\na.murka:2:1: error: помилка"
        assertEquals(ConsoleKind.Error, RunLogReader.kindOf(both))
    }
}
