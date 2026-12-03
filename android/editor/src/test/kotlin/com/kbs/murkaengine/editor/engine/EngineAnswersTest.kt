package com.kbs.murkaengine.editor.engine

import com.kbs.murkaengine.editor.util.MiniJson
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class EngineAnswersTest {
    @Test
    fun miniJson() {
        assertEquals(
            mapOf("a" to listOf(1L, 2.5, true, null), "s" to "x\"\n\u2028y", "o" to emptyMap<String, Any?>()),
            MiniJson.parse("""{"a":[1,2.5,true,null],"s":"x\"\n\u2028y","o":{}}"""),
        )
        assertEquals(-3L, MiniJson.parse(" -3 "))
        for (bad in listOf("", "{", "[1,]", "{\"a\" 1}", "\"open", "1 2")) {
            try {
                MiniJson.parse(bad)
                throw AssertionError("accepted $bad")
            } catch (_: MiniJson.ParseException) {
            }
        }
    }

    @Test
    fun checkResults() {
        val json = """{"errors":1,"warnings":1,"scripts":2,"scenes":0,"diagnostics":[
            {"file":"main.murka","line":3,"col":5,"len":4,"severity":"error","message":"len() takes 1 argument","hints":["usage: len(value)"],"notes":[]},
            {"file":"","line":0,"col":0,"len":0,"severity":"warning","message":"w","hints":[],"notes":["a.murka:1:1: note: n"]}]}"""
        val r = CheckResult.parse(json)
        assertEquals(1, r.errors)
        assertEquals(1, r.warnings)
        assertNull(r.failure)
        val d = r.diagnostics[0]
        assertEquals(Diagnostic("main.murka", 3, 5, 4, true, "len() takes 1 argument", listOf("usage: len(value)")), d)
        assertFalse(r.diagnostics[1].isError)
        assertEquals(listOf(d), r.forFile("main.murka"))
        assertNotNull(CheckResult.parse("not json").failure)
    }

    @Test
    fun runLogRecords() {
        val error = """{"file":"main.murka","line":3,"col":9,"message":"cannot add int and string","hints":["usage: str(value)"],"trace":[{"file":"main.murka","line":3,"function":"f"}],"errors":1,"text":"main.murka:3:9: runtime error: cannot add int and string\n"}"""
        val log = listOf(
            "start\t0.1.0",
            "log\tGL context: Adreno",
            "out\tScore: ",
            "out\t1\\nnext\\n",
            "out\thalf",
            "log\twarning: no sound: x",
            "log\tmain.murka:3:9: runtime error: cannot add int and string\\n    3 | x\\n  at main.murka:3 in f",
            "log\terror: the game stopped because of the error above",
            "error\t$error",
            "end\t",
        ).joinToString("\n") + "\n"
        val out = RunLogReader.parse(log)
        assertTrue(out.started)
        assertTrue(out.ended)
        assertEquals(
            listOf(
                ConsoleLine(ConsoleKind.Info, "GL context: Adreno"),
                ConsoleLine(ConsoleKind.Print, "Score: 1"),
                ConsoleLine(ConsoleKind.Print, "next"),
                ConsoleLine(ConsoleKind.Print, "half"),
                ConsoleLine(ConsoleKind.Warning, "warning: no sound: x"),
                ConsoleLine(ConsoleKind.Error, "main.murka:3:9: runtime error: cannot add int and string", "main.murka", 3),
                ConsoleLine(ConsoleKind.Error, "    3 | x"),
                ConsoleLine(ConsoleKind.Error, "  at main.murka:3 in f"),
                ConsoleLine(ConsoleKind.Error, "error: the game stopped because of the error above"),
            ),
            out.lines,
        )
        val e = out.error!!
        assertEquals("main.murka", e.file)
        assertEquals(3, e.line)
        assertEquals(listOf("usage: str(value)"), e.hints)
        assertEquals(ErrorReport.TraceEntry("main.murka", 3, "f"), e.trace.single())
        // A crash: no end record.
        val crashed = RunLogReader.parse("start\tv\nout\tbye\n")
        assertFalse(crashed.ended)
        assertEquals(listOf(ConsoleLine(ConsoleKind.Print, "bye")), crashed.lines)
        assertEquals("a\\b\n\tc", RunLogReader.unescape("a\\\\b\\n\\tc"))
    }
}
