package com.kbs.murkaengine.editor.code

import com.kbs.murkaengine.editor.code.TokenKind.Comment
import com.kbs.murkaengine.editor.code.TokenKind.Definition
import com.kbs.murkaengine.editor.code.TokenKind.Keyword
import com.kbs.murkaengine.editor.code.TokenKind.Module
import com.kbs.murkaengine.editor.code.TokenKind.Operator
import com.kbs.murkaengine.editor.code.TokenKind.Plain
import com.kbs.murkaengine.editor.code.TokenKind.String
import org.junit.Assert.assertEquals
import org.junit.Test

/** M15.1 part T: `function` in the code editor's highlighter and the auto-indent rules. */
class M151TesterCodeTest {
    private fun kinds(line: kotlin.String): List<Pair<kotlin.String, TokenKind>> {
        val tokens = MurkaTokenizer.tokenizeLine(line, MurkaTokenizer.STATE_NORMAL).tokens
        return tokens.mapIndexed { i, t ->
            val end = if (i + 1 < tokens.size) tokens[i + 1].start else line.length
            line.substring(t.start, end).trim() to t.kind
        }.filter { it.first.isNotEmpty() }
    }

    @Test
    fun functionIsAKeywordAndNamesTheDefinitionLikeFunc() {
        assertEquals(
            listOf("function" to Keyword, "update" to Definition, "(" to Operator, "dt" to Plain, ")" to Operator),
            kinds("function update(dt)"),
        )
        assertEquals(
            listOf("function" to Keyword, "pressed" to Definition, "(" to Operator, "\"Play\"" to String, ")" to Operator),
            kinds("function pressed(\"Play\")"),
        )
        // The type of a locked variable.
        assertEquals(Keyword, kinds("var f: function = nil").first { it.first == "function" }.second)
    }

    @Test
    fun functionAfterADotAndInsideWordsIsNotAKeyword() {
        assertEquals(listOf("x" to Plain, "." to Operator, "function" to Plain), kinds("x.function"))
        assertEquals(listOf("functions" to Plain), kinds("functions"))
        assertEquals(listOf("function_2" to Plain), kinds("function_2"))
        assertEquals(listOf("myfunction" to Plain), kinds("myfunction"))
        assertEquals(Comment, kinds("# function f()").single().second)
        assertEquals(String, kinds("\"function f()\"").single().second)
    }

    @Test
    fun cameraAliasAndCreateKindsAreColored() {
        assertEquals(Module, kinds("camera.shake(50, 5, 1)").first().second)
        assertEquals(TokenKind.Builtin, kinds("Camera.shake(50, 5, 1)").first().second)
        // The kind after `create.` is a member: plain, lower or upper case.
        assertEquals(Plain, kinds("create.Scroll(\"S\", 0, 0, 1, 1)")[2].second)
        assertEquals(Plain, kinds("create.joystick(\"S\", 0, 0, 1, 1, 1)")[2].second)
    }

    @Test
    fun indentAfterFunctionLikeFunc() {
        assertEquals(4, IndentRules.advanceAfter("function update(dt)"))
        assertEquals(4, IndentRules.advanceAfter("    function pressed(\"Play\")"))
        assertEquals(0, IndentRules.advanceAfter("function f() return 1 end"))
        assertEquals(0, IndentRules.advanceAfter("x.function"))
        assertEquals(0, IndentRules.advanceAfter("print(\"function f()\")"))
        assertEquals(0, IndentRules.advanceAfter("# function f()"))
        assertEquals(4, IndentRules.advanceAfter("class Player"))
    }

    @Test
    fun indentAfterAnAnonymousFunctionStartingABlock() {
        assertEquals(4, IndentRules.advanceAfter("var f = function(x)"))
        assertEquals(4, IndentRules.advanceAfter("var f = func(x)"))
        assertEquals(4, IndentRules.advanceAfter("callback(function(x)"))
    }

    @Test
    fun theNewChoiceWordsAreColoredLikeConstants() {
        for (word in listOf("fixed", "following", "vertical", "horizontal", "both")) {
            assertEquals(word, TokenKind.Constant, kinds("Move.type = $word").last().second)
        }
    }
}
