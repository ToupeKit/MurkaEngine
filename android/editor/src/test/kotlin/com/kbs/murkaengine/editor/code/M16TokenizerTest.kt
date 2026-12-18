package com.kbs.murkaengine.editor.code

import com.kbs.murkaengine.editor.code.TokenKind.Builtin
import com.kbs.murkaengine.editor.code.TokenKind.Constant
import com.kbs.murkaengine.editor.code.TokenKind.Definition
import com.kbs.murkaengine.editor.code.TokenKind.Keyword
import com.kbs.murkaengine.editor.code.TokenKind.Module
import com.kbs.murkaengine.editor.code.TokenKind.Number
import com.kbs.murkaengine.editor.code.TokenKind.Operator
import com.kbs.murkaengine.editor.code.TokenKind.Plain
import com.kbs.murkaengine.editor.code.TokenKind.String
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** M16 parts 3E and 6E: Unicode names and the new syntax in the code editor's highlighter. */
class M16TokenizerTest {
    /** The line as (text, kind) pieces, blanks dropped; neighbours of one kind share a piece. */
    private fun kinds(line: kotlin.String): List<Pair<kotlin.String, TokenKind>> {
        val tokens = MurkaTokenizer.tokenizeLine(line, MurkaTokenizer.STATE_NORMAL).tokens
        return tokens.mapIndexed { i, t ->
            val end = if (i + 1 < tokens.size) tokens[i + 1].start else line.length
            line.substring(t.start, end).trim() to t.kind
        }.filter { it.first.isNotEmpty() }
    }

    /** The kind of the token that covers the [n]-th (0-based) whole-word occurrence of [word]. */
    private fun kindOf(line: kotlin.String, word: kotlin.String, n: Int = 0): TokenKind {
        val at = Regex("(?<![\\p{L}\\d_])" + Regex.escape(word) + "(?![\\p{L}\\d_])").findAll(line).elementAt(n).range.first
        val tokens = MurkaTokenizer.tokenizeLine(line, MurkaTokenizer.STATE_NORMAL).tokens
        return tokens.last { it.start <= at }.kind
    }

    @Test
    fun cyrillicAndUkrainianNamesAreWholeNames() {
        assertEquals(listOf("Кот" to Plain, "." to Operator, "x" to Plain, "=" to Operator, "100" to Number), kinds("Кот.x = 100"))
        assertEquals(listOf("var" to Keyword, "скорость" to Plain, "=" to Operator, "200" to Number), kinds("var скорость = 200"))
        assertEquals(listOf("func" to Keyword, "прыжок" to Definition, "(" to Operator, "сила" to Plain, ")" to Operator), kinds("func прыжок(сила)"))
        assertEquals(listOf("class" to Keyword, "Їжак" to Definition), kinds("class Їжак"))
        // ї, є, ґ, і, ё, й and ASCII digits continue a name.
        assertEquals(listOf("їжак_ґєіёй2" to Plain), kinds("їжак_ґєіёй2"))
        // A name glued to an f-string quote is a name, not an f-string prefix.
        assertEquals(Plain, kindOf("кf\"x\"", "кf"))
    }

    @Test
    fun lettersOutsideTheBmpAndNonLettersAreHandledByCodePoint() {
        // U+20000 (a CJK letter outside the BMP, two UTF-16 units) is one name with its neighbours.
        val cjk = "a\uD840\uDC00b = 1"
        assertEquals(listOf("a\uD840\uDC00b" to Plain, "=" to Operator, "1" to Number), kinds(cjk))
        // An emoji is not a letter: the name stops before it, and no token starts inside it.
        val emoji = "кот😺 = 1"
        assertEquals("кот" to Plain, kinds(emoji).first())
        val starts = MurkaTokenizer.tokenizeLine(emoji, 0).tokens.map { it.start }
        assertTrue(starts.none { it > 0 && Character.isLowSurrogate(emoji[it]) })
        // Other-script digits are not numbers and not names.
        assertEquals(Operator, kindOf("x = ٣", "٣"))
        // A separate accent mark (й typed as и + U+0306) ends the name: the engine reports it.
        assertEquals("и" to Plain, kinds("и\u0306 = 1").first())
    }

    @Test
    fun lookAlikeLettersAreNeverKeywordsOrEngineNames() {
        // `еnd`, `іf` with a Cyrillic е / і: plain names here (the engine reports them).
        assertEquals(listOf("\u0435nd" to Plain), kinds("\u0435nd"))
        assertEquals(Plain, kindOf("\u0456f x then", "\u0456f"))
        // `Кот.х` with a Cyrillic х: a member like any other.
        assertEquals(listOf("Кот" to Plain, "." to Operator, "х" to Plain), kinds("Кот.х"))
        // `сreate` with a Cyrillic с is not the module.
        assertEquals(Plain, kindOf("\u0441reate.Square(\"A\", 0, 0, 1, 1)", "\u0441reate"))
        // Without look-alikes the Latin words keep their colors.
        assertEquals(Keyword, kindOf("end", "end"))
        assertEquals(Module, kindOf("create.Square(\"Кот\", 0, 0, 1, 1)", "create"))
        assertEquals(String, kindOf("create.Square(\"Кот\", 0, 0, 1, 1)", "Кот"))
    }

    @Test
    fun everyIsAKeywordOnlyWithDoOnTheLine() {
        assertEquals(listOf("every" to Keyword, "1" to Number, "s do" to Keyword), kinds("every 1 s do"))
        assertEquals(listOf("every" to Keyword, "30" to Number, "ms do" to Keyword), kinds("    every 30 ms do"))
        assertEquals(listOf("every" to Keyword, "2" to Number, "do" to Keyword), kinds("every 2 do"))
        assertEquals(Keyword, kindOf("every 5 m do x() end", "m"))
        assertEquals(Keyword, kindOf("every 1 h do", "h"))
        // Any expression for the time; the unit is the word right before `do`.
        assertEquals(Plain, kindOf("every spawnTime s do", "spawnTime"))
        assertEquals(Keyword, kindOf("every spawnTime s do", "s"))
        assertEquals(Keyword, kindOf("every delay * 2 m do", "m"))
        // `m` as the time (a variable), then `m` the unit.
        assertEquals(Plain, kindOf("every m m do", "m", 0))
        assertEquals(Keyword, kindOf("every m m do", "m", 1))
        assertEquals(Plain, kindOf("every m do", "m"))
        // A bracket or a string with "do" inside does not count.
        assertEquals(Keyword, kindOf("every f(a, b) s do", "s"))
        assertEquals(Plain, kindOf("every(\"do\")", "every"))
        // No `do`: an ordinary name (examples/catgame: `var every = 1.2`, `wait(every)`).
        assertEquals(Plain, kindOf("var every = 1.2", "every"))
        assertEquals(Plain, kindOf("wait(every)", "every"))
        assertEquals(Plain, kindOf("every = every * 0.9", "every"))
        assertEquals(Plain, kindOf("every 1 s # do", "every"))
        // Not at a statement start: a name (`x.every`, `print(every)`).
        assertEquals(Plain, kindOf("x = every + 1 do", "every"))
        assertEquals(Plain, kindOf("obj.every 1 do", "every"))
        // Statement starts: after `;` and after `then`.
        assertEquals(Keyword, kindOf("x = 1; every 1 s do", "every"))
        assertEquals(Keyword, kindOf("if a then every 1 s do b() end end", "every"))
        // Units elsewhere are names.
        assertEquals(Plain, kindOf("s = ms + h", "s"))
        assertEquals(Plain, kindOf("s = ms + h", "ms"))
    }

    @Test
    fun unitsAfterWaitWithoutParentheses() {
        assertEquals(listOf("wait" to Builtin, "500" to Number, "ms" to Keyword), kinds("wait 500 ms"))
        assertEquals(Keyword, kindOf("    wait 2 s", "s"))
        assertEquals(Keyword, kindOf("wait 1 m # a minute", "m"))
        assertEquals(Keyword, kindOf("wait delay * 2 s", "s"))
        assertEquals(Keyword, kindOf("if hit then wait 1 s end", "s"))
        assertEquals(Keyword, kindOf("wait 1 s; print(1)", "s"))
        // With parentheses units do not work (the engine reports it): no unit color.
        assertEquals(Plain, kindOf("wait(500 ms)", "ms"))
        // The first value after wait is the time, not a unit (`wait s` waits `s` seconds).
        assertEquals(Plain, kindOf("wait s", "s"))
        // Not the end of the value: `wait a s + 1` is not a unit.
        assertEquals(Plain, kindOf("wait a s + 1", "s"))
        // Other callees take no unit.
        assertEquals(Plain, kindOf("jump 5 s", "s"))
        assertEquals(Plain, kindOf("x.wait 5 s", "s"))
        // A unit word after the statement ended is a name.
        assertEquals(Plain, kindOf("wait 1; s = 2", "s"))
    }

    @Test
    fun shapeWordsAfterBodyShape() {
        for (word in listOf("auto", "box", "circle", "texture", "collision")) {
            assertEquals(word, Constant, kindOf("Cat.body.shape = $word", word))
            assertEquals(word, Constant, kindOf("    body.shape = $word", word))
            assertEquals(word, Constant, kindOf("self.body.shape=$word", word))
        }
        assertEquals(Constant, kindOf("if Cat.body.shape == circle then", "circle"))
        assertEquals(Constant, kindOf("if Cat.body.shape != box and x then", "box"))
        assertEquals(Constant, kindOf("Cat.body.shape = box # rectangle", "box"))
        // Elsewhere the words are names (texture is a property, box may be an object).
        assertEquals(Plain, kindOf("x = box", "box"))
        assertEquals(Plain, kindOf("texture = load.texture(\"cat.png\")", "texture"))
        assertEquals(Plain, kindOf("Cat.shape = box", "box"))
        assertEquals(Plain, kindOf("Cat.nobody.shape = box", "box"))
        assertEquals(Plain, kindOf("Cat.body.shape = box + 1", "box"))
        assertEquals(Plain, kindOf("Cat.body.shape += box", "box"))
        assertEquals(Plain, kindOf("Cat.body.shape <= box", "box"))
        // Quotes keep working.
        assertEquals(String, kindOf("Cat.body.shape = \"box\"", "box"))
    }

    @Test
    fun eventHeadersWithoutFunc() {
        assertEquals(listOf("pressed" to Definition, "(" to Operator, "\"Jump\"" to String, ")" to Operator), kinds("pressed(\"Jump\")"))
        assertEquals(Definition, kindOf("hold(\"InRight\")", "hold"))
        assertEquals(Definition, kindOf("    released('Skin1')", "released"))
        assertEquals(Definition, kindOf("collision(\"Player\", \"Enemy\")", "collision"))
        assertEquals(Definition, kindOf("collision.class(\"Player\", \"Coin\")", "collision"))
        assertEquals(Definition, kindOf("back()", "back"))
        assertEquals(Definition, kindOf("    pressed()", "pressed"))
        assertEquals(Definition, kindOf("pressed(\"Кот\") # tapped", "pressed"))
        // The one-line form: the statement after the header is colored as code.
        val line = "released(\"Skin1\") Player.texture = load.texture(\"skin1.png\") end"
        assertEquals(Definition, kindOf(line, "released"))
        assertEquals(Module, kindOf(line, "load"))
        assertEquals(Keyword, kindOf(line, "end"))
        assertEquals(Definition, kindOf("pressed(\"A\") if x then y() end end", "pressed"))
        // After the header, `every` starts a statement too.
        assertEquals(Keyword, kindOf("pressed(\"A\") every 1 s do x() end end", "every"))
        // Expressions and calls are not headers.
        assertEquals(Plain, kindOf("pressed(\"A\").x = 1", "pressed"))
        assertEquals(Plain, kindOf("pressed(\"A\") + 1", "pressed"))
        assertEquals(Plain, kindOf("pressed(\"A\") end", "pressed"))
        assertEquals(Plain, kindOf("pressed(name)", "pressed"))
        assertEquals(Plain, kindOf("pressed(f\"{n}\")", "pressed"))
        assertEquals(Plain, kindOf("pressed(\"A\" + b)", "pressed"))
        assertEquals(Plain, kindOf("x = pressed(\"A\")", "pressed"))
        assertEquals(Plain, kindOf("touch.pressed(\"A\")", "pressed"))
        assertEquals(Plain, kindOf("pressed \"A\"", "pressed"))
        // The `func` form keeps working.
        assertEquals(listOf("func" to Keyword, "pressed" to Definition, "(" to Operator, "\"Jump\"" to String, ")" to Operator), kinds("func pressed(\"Jump\")"))
    }

    @Test
    fun groupsAreColoredLikeOtherModulesAndCreateKinds() {
        assertEquals(listOf("group" to Module, "." to Operator, "Shop" to Plain, "." to Operator, "visible" to Plain, "=" to Operator, "true" to Constant), kinds("group.Shop.visible = true"))
        assertEquals(listOf("create" to Module, "." to Operator, "Group" to Plain, "(" to Operator), kinds("create.Group(\"Menu\", PlayButton, Title)").take(4))
        assertEquals(kindOf("create.Square(\"A\", 0, 0, 1, 1)", "Square"), kindOf("create.Group(\"A\", B)", "Group"))
        assertEquals(Plain, kindOf("create.group(\"Menu\")", "group"))
        assertEquals(Plain, kindOf("find.group(\"Menu\")", "group"))
        assertEquals(Plain, kindOf("destroy.group(\"Menu\")", "group"))
        assertEquals(Plain, kindOf("Меню.x += 300", "Меню"))
    }

    @Test
    fun indentAfterTheNewBlocks() {
        assertEquals(4, IndentRules.advanceAfter("pressed(\"Jump\")"))
        assertEquals(4, IndentRules.advanceAfter("    hold(\"InRight\")  # move"))
        assertEquals(4, IndentRules.advanceAfter("collision.class(\"Player\", \"Coin\")"))
        assertEquals(4, IndentRules.advanceAfter("back()"))
        assertEquals(4, IndentRules.advanceAfter("every 1 s do"))
        assertEquals(4, IndentRules.advanceAfter("every 30 ms do"))
        assertEquals(0, IndentRules.advanceAfter("released(\"Skin1\") Player.alpha = 50 end"))
        assertEquals(0, IndentRules.advanceAfter("every 1 s do x += 1 end"))
        assertEquals(0, IndentRules.advanceAfter("pressed(\"A\").x = 1"))
        assertEquals(0, IndentRules.advanceAfter("wait 500 ms"))
        assertEquals(0, IndentRules.advanceAfter("var every = 1.2"))
        assertEquals(0, IndentRules.advanceAfter("Кот.x = 100"))
    }

    @Test
    fun tokensStayOrderedOnTheNewSyntax() {
        val lines = listOf(
            "every 1 s do", "wait 500 ms", "pressed(\"Кот\") Кот.x = 5 end", "Cat.body.shape = box",
            "every", "every do", "wait", "wait ", "pressed(", "pressed(\"", "pressed(\"a\\\"", "collision.", "collision.(",
            "body.shape =", "= box", "every 1 s do f\"{every 1 s do}\"", "кот😺", "\u0301x",
        )
        for (line in lines) {
            val t = MurkaTokenizer.tokenizeLine(line, 0)
            var prev = -1
            for (tok in t.tokens) {
                assertTrue("$line: ${t.tokens}", tok.start in 0..line.length && tok.start > prev)
                prev = tok.start
            }
        }
    }
}
