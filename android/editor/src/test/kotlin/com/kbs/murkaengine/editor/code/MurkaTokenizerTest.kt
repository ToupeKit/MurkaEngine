package com.kbs.murkaengine.editor.code

import com.kbs.murkaengine.editor.code.TokenKind.Builtin
import com.kbs.murkaengine.editor.code.TokenKind.Comment
import com.kbs.murkaengine.editor.code.TokenKind.Constant
import com.kbs.murkaengine.editor.code.TokenKind.Definition
import com.kbs.murkaengine.editor.code.TokenKind.Interpolation
import com.kbs.murkaengine.editor.code.TokenKind.Keyword
import com.kbs.murkaengine.editor.code.TokenKind.Module
import com.kbs.murkaengine.editor.code.TokenKind.Number
import com.kbs.murkaengine.editor.code.TokenKind.Operator
import com.kbs.murkaengine.editor.code.TokenKind.Plain
import com.kbs.murkaengine.editor.code.TokenKind.String
import org.junit.Assert.assertEquals
import org.junit.Test

class MurkaTokenizerTest {
    /** The line as (text, kind) pieces. */
    private fun pieces(line: kotlin.String, state: Int = MurkaTokenizer.STATE_NORMAL): List<Pair<kotlin.String, TokenKind>> {
        val tokens = MurkaTokenizer.tokenizeLine(line, state).tokens
        return tokens.mapIndexed { i, t ->
            val end = if (i + 1 < tokens.size) tokens[i + 1].start else line.length
            line.substring(t.start, end) to t.kind
        }
    }

    private fun kinds(line: kotlin.String) = pieces(line).map { it.first.trim() to it.second }.filter { it.first.isNotEmpty() }

    @Test
    fun keywordsModulesAndNames() {
        assertEquals(
            listOf("if" to Keyword, "touch" to Module, "." to Operator, "pressed" to Plain, "then" to Keyword),
            kinds("if touch.pressed then"),
        )
        // Keywords as members after '.' are plain names (create.class, obj.end).
        assertEquals(
            listOf("create" to Module, "." to Operator, "class" to Plain, "." to Operator, "Player" to Plain, "(" to Operator),
            kinds("create.class.Player("),
        )
        assertEquals(listOf("func" to Keyword, "update" to Definition, "(" to Operator, "dt" to Plain, ")" to Operator), kinds("func update(dt)"))
        assertEquals(listOf("class" to Keyword, "Enemy" to Definition, "extends" to Keyword, "GameObject" to Definition), kinds("class Enemy extends GameObject"))
        assertEquals(listOf("print" to Builtin, "(" to Operator, "nil" to Constant, ")" to Operator), kinds("print(nil)"))
        assertEquals(listOf("type" to Builtin, "=" to Operator, "dynamic" to Constant), kinds("type = dynamic"))
    }

    @Test
    fun numbersStringsAndComments() {
        assertEquals(listOf("x" to Plain, "=" to Operator, "1_000.5e-3" to Number), kinds("x = 1_000.5e-3"))
        assertEquals(listOf("0xFF" to Number, "+" to Operator, "0b10" to Number), kinds("0xFF + 0b10"))
        assertEquals(listOf("s" to Plain, "=" to Operator, "\"a # b\\\" c\"" to String, "# note" to Comment), kinds("s = \"a # b\\\" c\" # note"))
        assertEquals(listOf("'it''s'" to String), kinds("'it''s'"))
        // A string without its end stops at the end of the line, no state is carried.
        val open = MurkaTokenizer.tokenizeLine("print(\"oops", 0)
        assertEquals(MurkaTokenizer.STATE_NORMAL, open.endState)
        assertEquals(listOf("# only a comment" to Comment), kinds("# only a comment"))
    }

    @Test
    fun fStringInterpolation() {
        assertEquals(
            listOf(
                "f\"HP: " to String, "{" to Interpolation, "self" to Constant, "." to Operator, "hp" to Plain,
                "}" to Interpolation, "/" to String, "{" to Interpolation, "MAX" to Plain, "}" to Interpolation, "\"" to String,
            ),
            pieces("f\"HP: {self.hp}/{MAX}\"").filter { it.first.isNotEmpty() },
        )
        // {{ is a literal brace; strings with the f-string's own quote inside the braces.
        assertEquals(
            listOf("f\"{{x}} " to String, "{" to Interpolation, "load" to Module, "." to Operator, "data" to Plain, "(" to Operator,
                "\"best\"" to String, ", " to Operator, "0" to Number, ")" to Operator, "}" to Interpolation, "\"" to String),
            pieces("f\"{{x}} {load.data(\"best\", 0)}\""),
        )
        // Escaped quotes inside the braces.
        val escaped = pieces("f\"{load.data(\\\"best\\\")}\"")
        assertEquals("\\\"best\\\"" to String, escaped.first { it.first.startsWith("\\\"") })
        // An interpolation without its } ends with the line.
        val open = pieces("f\"a{")
        assertEquals("f\"a" to String, open.first())
        assertEquals("{" to Interpolation, open[1])
    }

    @Test
    fun tripleStringsSpanLines() {
        val first = MurkaTokenizer.tokenizeLine("text = \"\"\"first line", 0)
        val state = first.endState
        assert(state != MurkaTokenizer.STATE_NORMAL)
        val middle = MurkaTokenizer.tokenizeLine("still # not a comment", state)
        assertEquals(listOf(Token(0, String)), middle.tokens)
        assertEquals(state, middle.endState)
        val last = MurkaTokenizer.tokenizeLine("end\"\"\" + x # done", state)
        assertEquals(MurkaTokenizer.STATE_NORMAL, last.endState)
        assertEquals(listOf("end\"\"\"" to String, "+" to Operator, "x" to Plain, "# done" to Comment),
            pieces("end\"\"\" + x # done", state).map { it.first.trim() to it.second })
        // ''' and f""" too.
        assert(MurkaTokenizer.tokenizeLine("'''a", 0).endState != MurkaTokenizer.STATE_NORMAL)
        val f = MurkaTokenizer.tokenizeLine("f\"\"\"a {x}", 0)
        assert(f.endState != MurkaTokenizer.STATE_NORMAL)
        assertEquals(MurkaTokenizer.STATE_NORMAL, MurkaTokenizer.tokenizeLine("b\"\"\"", f.endState).endState)
    }

    @Test
    fun emptyAndUnicodeLines() {
        assertEquals(listOf(Token(0, Plain)), MurkaTokenizer.tokenizeLine("", 0).tokens)
        assertEquals(listOf("print" to Builtin, "(" to Operator, "\"кот 🐱\"" to String, ")" to Operator), kinds("print(\"кот 🐱\")"))
        assertEquals(listOf("скорость" to Plain, "=" to Operator, "5" to Number), kinds("скорость = 5"))
    }

    @Test
    fun tokensAreOrderedAndMerged() {
        val line = "    if a and not b then return end  # x"
        val tokens = MurkaTokenizer.tokenizeLine(line, 0).tokens
        for (i in 1 until tokens.size) {
            assert(tokens[i].start > tokens[i - 1].start) { "$tokens" }
            assert(tokens[i].kind != tokens[i - 1].kind) { "$tokens" }
        }
        assertEquals(0, tokens.first().start)
    }
}
