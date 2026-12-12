package com.kbs.murkaengine.editor.engine

import com.kbs.murkaengine.editor.util.MiniJson
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Extra edge cases for the run log reader, console links and JSON (M13.2 tester pass). */
class RunLogEdgeTest {
    private fun log(vararg records: String) = records.joinToString("\n") + "\n"

    @Test
    fun emptyAndGarbageLogs() {
        val empty = RunLogReader.parse("")
        assertEquals(RunOutput(emptyList(), null, ended = false, started = false), empty)
        val junk = RunLogReader.parse("\n\nnonsense\nout\n")
        assertTrue(junk.lines.isEmpty())
        assertNull(junk.error)
    }

    @Test
    fun crlfAndTrailingBackslash() {
        // A lone trailing backslash stays; unknown escapes drop the backslash.
        assertEquals("a\\", RunLogReader.unescape("a\\"))
        assertEquals("q", RunLogReader.unescape("\\q"))
        // Windows line ends in the text of an out record.
        val o = RunLogReader.parse(log("out\ta\\r\\nb\\r\\n"))
        assertEquals(listOf("a\r", "b\r"), o.lines.map { it.text })
    }

    @Test
    fun printWithoutNewlineIsFlushedAtTheEnd() {
        val o = RunLogReader.parse(log("out\tabc"))
        assertEquals(listOf(ConsoleLine(ConsoleKind.Print, "abc")), o.lines)
        // Empty lines of print("") are kept.
        val e = RunLogReader.parse(log("out\t\\n\\nx\\n"))
        assertEquals(listOf("", "", "x"), e.lines.map { it.text })
    }

    @Test
    fun consoleLinks() {
        fun link(text: String) = RunLogReader.parse(log("log\t$text")).lines.single()
        assertEquals(ConsoleLine(ConsoleKind.Error, "scripts/a b/x.murka:12:3: error: m", "scripts/a b/x.murka", 12), link("scripts/a b/x.murka:12:3: error: m"))
        assertEquals("a.mpl", link("a.mpl:1:1: warning: w").file)
        assertEquals(ConsoleKind.Warning, link("a.mpl:1:1: warning: w").kind)
        assertEquals("a.mpl", link("a.mpl:1:1: note: n").file)
        // Not a link: no column, no kind, or plain text.
        assertNull(link("main.murka:3: error: x").file)
        assertNull(link("see main.murka for 3:4: fun").file)
        assertNull(link("hello").file)
        // A path with colons keeps everything up to the line number.
        assertEquals("dir:x/a.murka", link("dir:x/a.murka:5:6: error: m").file)
        assertEquals(5, link("dir:x/a.murka:5:6: error: m").line)
        // A huge line number must not crash the reader.
        val big = link("a.murka:99999999999:1: error: m")
        assertNotNull(big)
    }

    @Test
    fun errorReportJson() {
        assertNull(ErrorReport.parse("not json"))
        assertNull(ErrorReport.parse("[1]"))
        val r = ErrorReport.parse("""{"file":"","line":0,"col":0,"message":"m \"q\"\n","hints":[],"trace":[],"errors":2,"text":"t\u0001"}""")!!
        assertEquals("m \"q\"\n", r.message)
        assertEquals("t\u0001", r.text)
        assertEquals(2, r.errors)
        // Missing fields default; wrong types are ignored.
        val d = ErrorReport.parse("""{"line":"x","hints":[1,"a"]}""")!!
        assertEquals(0, d.line)
        assertEquals(listOf("a"), d.hints)
    }

    @Test
    fun kindClassification() {
        assertEquals(ConsoleKind.Warning, RunLogReader.kindOf("warning: x"))
        assertEquals(ConsoleKind.Warning, RunLogReader.kindOf("a.murka:1:1: warning: x"))
        assertEquals(ConsoleKind.Error, RunLogReader.kindOf("a.murka:1:1: error: x"))
        assertEquals(ConsoleKind.Info, RunLogReader.kindOf("loaded 3 sprites"))
    }

    @Test
    fun translatedMessagesAreClassifiedByTheEnglishLabel() {
        // The text is translated, the severity label is not.
        assertEquals(ConsoleKind.Error, RunLogReader.kindOf("main.murka:3:9: runtime error: нельзя сложить число и строку\n  at main.murka:3 in f"))
        assertEquals(ConsoleKind.Error, RunLogReader.kindOf("error: гру зупинено через помилку вище"))
        assertEquals(ConsoleKind.Error, RunLogReader.kindOf("runtime error: збій"))
        assertEquals(ConsoleKind.Warning, RunLogReader.kindOf("warning: плавна зміна 'x' зупинена"))
        // The word inside a plain note is not a severity.
        assertEquals(ConsoleKind.Info, RunLogReader.kindOf("GL context: error-free Adreno"))
        assertEquals(ConsoleKind.Info, RunLogReader.kindOf("збій читання: error"))
    }

    @Test
    fun checkResultJsonEdges() {
        val json = """{"errors":1,"warnings":0,"scripts":1,"scenes":0,"diagnostics":[{"file":"a\\b\"c.murka","line":1,"col":1,"len":-1,"severity":"error","message":"кот 🐱 \u2028 \u0001 tab\tnl\n","hints":[],"notes":[]}]}"""
        val r = CheckResult.parse(json)
        val d = r.diagnostics.single()
        assertEquals("a\\b\"c.murka", d.file)
        assertEquals(-1, d.len)
        assertEquals("кот 🐱 \u2028 \u0001 tab\tnl\n", d.message)
        assertFalse(r.failure != null)
        // A surrogate pair written as two \u escapes.
        assertEquals("\uD83D\uDC31", MiniJson.parse("\"\\ud83d\\udc31\""))
        for (bad in listOf("{\"a\":1,}", "{\"a\":\"\\u12\"}", "{'a':1}", "[1 2]", "{\"a\":tru}", "nul")) {
            try {
                MiniJson.parse(bad)
                throw AssertionError("accepted $bad")
            } catch (_: MiniJson.ParseException) {
            }
        }
    }
}
