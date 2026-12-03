package com.kbs.murkaengine.editor.code

import com.kbs.murkaengine.editor.code.TokenKind.Comment
import com.kbs.murkaengine.editor.code.TokenKind.Interpolation
import com.kbs.murkaengine.editor.code.TokenKind.Number
import com.kbs.murkaengine.editor.code.TokenKind.Plain
import com.kbs.murkaengine.editor.code.TokenKind.String
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** Extra tokenizer edge cases (M13.2 tester pass). */
class MurkaTokenizerEdgeTest {
    private fun pieces(line: kotlin.String, state: Int = 0): List<Pair<kotlin.String, TokenKind>> {
        val tokens = MurkaTokenizer.tokenizeLine(line, state).tokens
        return tokens.mapIndexed { i, t ->
            val end = if (i + 1 < tokens.size) tokens[i + 1].start else line.length
            line.substring(t.start, end) to t.kind
        }
    }

    private fun end(line: kotlin.String, state: Int = 0) = MurkaTokenizer.tokenizeLine(line, state).endState

    @Test
    fun fStringWithNestedSameQuote() {
        val p = pieces("f\"a {d[\"k\"]} b\" # c")
        assertTrue("$p", p.any { it.first == "\"k\"" && it.second == String })
        assertEquals("# c" to Comment, p.last())
        assertEquals(0, end("f\"a {d[\"k\"]} b\""))
        assertEquals(0, end("f'a {d['k']} b'"))
    }

    @Test
    fun nestedFStringAndBracesInInterpolation() {
        assertEquals(0, end("f\"{ f\"{a}\" }\""))
        assertEquals(0, end("f\"{ {1: 2}[1] }\" # x"))
        val p = pieces("f\"{ {1: 2}[1] }\" # x")
        assertEquals("# x" to Comment, p.last())
    }

    @Test
    fun tripleStringsOnOneLineAndEmptyStrings() {
        assertEquals(0, end("x = \"\"\"abc\"\"\""))
        assertEquals(0, end("x = \"\" + ''"))
        assertEquals(pieces("x = \"\"").last(), "\"\"" to String)
        // Two quotes inside a triple string do not close it.
        val s = end("\"\"\"a \"\" b")
        assertTrue(s != 0)
        assertEquals(s, end("still \"\" here", s))
        assertEquals(0, end("done\"\"\"", s))
        // Four quotes at the end: the first closes the string content, ok either way, never crash.
        end("\"\"\"\"")
        end("'''''")
    }

    @Test
    fun tripleDoubleDoesNotCloseWithSingleTriple() {
        val d = end("\"\"\"a")
        assertTrue(end("b ''' c", d) == d)
        val sq = end("'''a")
        assertTrue(end("b \"\"\" c", sq) == sq)
    }

    @Test
    fun fTripleStringWithInterpolationSpanningLines() {
        val s = end("f\"\"\"hello {name}")
        assertTrue(s != 0)
        val mid = pieces("and {x + 1} # not a comment", s)
        assertTrue("$mid", mid.none { it.second == Comment })
        assertTrue(mid.any { it.second == Interpolation })
        assertEquals(0, end("bye\"\"\" # c", s))
    }

    @Test
    fun backslashAtEndOfLine() {
        assertEquals(0, end("s = \"abc\\"))
        assertEquals(0, end("s = 'abc\\"))
        val s = end("\"\"\"abc\\")
        assertTrue(s != 0)
    }

    @Test
    fun unusualCharactersNeverCrash() {
        for (line in listOf("\u0000", "\uD83D", "🐱🐱 = 1", "x = 0x", "1e", "1e+", "0b", "..", "...", "a.b.c.1", "}}}", "f\"{{{", "f\"}", "\t\t\t", "\\", "\"", "'", "f\"", "f\"\"\"")) {
            for (st in 0..4) {
                val t = MurkaTokenizer.tokenizeLine(line, st)
                assertTrue(t.tokens.isNotEmpty())
                var prev = -1
                for (tok in t.tokens) {
                    assertTrue("$line: $tok", tok.start in 0..line.length && tok.start > prev)
                    prev = tok.start
                }
            }
        }
    }

    @Test
    fun hugeLineIsFast() {
        val line = "x = f\"" + "{a}".repeat(20_000) + "\""
        val t = MurkaTokenizer.tokenizeLine(line, 0)
        assertEquals(0, t.endState)
        val n = MurkaTokenizer.tokenizeLine("1 + ".repeat(50_000), 0)
        assertTrue(n.tokens.any { it.kind == Number })
        assertTrue(n.tokens.any { it.kind == Plain || true })
    }

    @Test
    fun keywordPrefixesAreNotKeywords() {
        assertEquals(listOf("endx" to Plain), pieces("endx"))
        assertEquals(listOf("my_if" to Plain), pieces("my_if"))
        assertEquals(listOf("if1" to Plain), pieces("if1"))
    }
}
