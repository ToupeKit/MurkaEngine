package com.kbs.murkaengine.editor.code

import com.kbs.murkaengine.editor.project.isNameContinue
import com.kbs.murkaengine.editor.project.isNameStart

/** What a piece of a MurkaPL line is, for syntax colors. */
enum class TokenKind {
    Plain,
    Keyword,

    /** `true`, `false`, `nil`, `self`, `super`, physics body types. */
    Constant,
    Number,
    String,

    /** The braces of an f-string's `{expression}`. */
    Interpolation,
    Comment,

    /** Engine modules and the core `math` module (`create`, `touch`, `audio`, ...). */
    Module,

    /** Core functions and engine classes (`print`, `len`, `RGB`, `GameObject`, ...). */
    Builtin,

    /** The name after `func`, `class` and `extends`; an event header without `func`. */
    Definition,
    Operator,
}

/** A token starts at [start] (UTF-16 index in the line) and runs to the next token. */
data class Token(val start: Int, val kind: TokenKind)

/** The tokens of one line and the state the next line starts in. */
class LineTokens(val tokens: List<Token>, val endState: Int)

/**
 * A highlighting lexer for MurkaPL (docs/murkapl.md §2, §11), one line at a time so the
 * editor can re-color only the lines that changed. It never fails: anything it does not know
 * is [TokenKind.Plain]. Errors are the engine's job (diagnostics from `murka check`).
 *
 * Names use letters of any script (`Кот.x = 100`), the engine's rule (docs/m16.md §3.2). The
 * contextual words of M16 are colored only where the engine reads them as such: `every` at a
 * statement start with `do` later on the line, the time units after an `every` time or after
 * a `wait` argument without parentheses, shape words after `body.shape =`, and event headers
 * without `func` (`pressed("Jump")`). Elsewhere they are ordinary names (`var every = 1.2`).
 *
 * The state between lines is an Int: [STATE_NORMAL] or inside a `"""` / `'''` string (plain
 * or f-string), the only tokens that span lines.
 */
object MurkaTokenizer {
    const val STATE_NORMAL = 0
    private const val STATE_TRIPLE_DOUBLE = 1
    private const val STATE_TRIPLE_SINGLE = 2
    private const val STATE_F_TRIPLE_DOUBLE = 3
    private const val STATE_F_TRIPLE_SINGLE = 4

    val keywords = setOf(
        "and", "as", "break", "catch", "class", "const", "continue", "do", "elif", "else", "end",
        "extends", "finally", "for", "from", "func", "function", "global", "if", "import", "in", "is", "not",
        "or", "return", "then", "throw", "try", "var", "while",
        // Reserved words (errors as names, docs/murkapl.md §2.3): colored like keywords.
        "await", "enum", "export", "match", "signal", "yield",
    )

    val constants = setOf("true", "false", "nil", "self", "super", "dynamic", "static", "kinematic",
        "fixed", "following", "vertical", "horizontal", "both")

    /** Always-available modules (engine-api.md; murka-core `register_native_module`). */
    val modules = setOf(
        "audio", "camera", "create", "destroy", "device", "draw", "find", "game", "group", "hardware",
        "load", "save", "scene", "screen", "touch", "math",
    )

    /** Host events that may start a handler without `func` (murka-core `handler_events`). */
    val events = setOf("pressed", "hold", "released", "collision", "back")

    /** Time units after an `every` time or a `wait` argument (`murka-lang` `TimeUnit`). */
    val timeUnits = setOf("ms", "s", "m", "h")

    /** Shape words written bare after `body.shape =` (murka-core `BODY_SHAPES`). */
    val shapeWords = setOf("auto", "box", "circle", "texture", "collision")

    /** Words that may start the statement after a one-line event header (`murka-lang` `event_header`). */
    private val statementKeywords = setOf("global", "var", "const", "if", "while", "for", "try", "return", "break", "continue", "throw")

    /** Keywords after which a new statement starts on the same line. */
    private val bodyStarters = setOf("then", "do", "else")

    /** Words that may follow a shape word in a comparison or a one-line block. */
    private val shapeValueEnders = setOf("then", "do", "end", "else", "elif", "and", "or")

    /** Words that end a command call's value (`murka-lang` `unit_ends_value`, `is_block_end`). */
    private val valueEnders = setOf("then", "do", "end", "else", "elif", "catch", "finally")

    val builtins = setOf(
        "print", "str", "int", "float", "type", "len", "assert", "range", "input", "wait",
        "RGB", "RGBA", "GameObject", "Text", "Camera",
    )

    fun tokenizeLine(line: CharSequence, state: Int): LineTokens = Lexer(line).run(state)

    private class Lexer(val s: CharSequence) {
        val out = ArrayList<Token>()
        var i = 0

        /** The previous significant word (for `func name`, `class Name`). */
        var lastWord: String? = null
        var afterDot = false

        /** At the start of a statement: line start, after `;`, `then`, `do`, `else`, a one-line header. */
        var stmtStart = true

        /** The last token ends a value (a number, a string, a name, a closing bracket). */
        var prevValue = false

        /** Bracket depth of the code outside f-string braces. */
        var depth = 0

        /** Inside an f-string's `{...}`. */
        var inInterpolation = 0

        /** Index of the `do` of an `every` header on this line, or -1. */
        var everyDoAt = -1

        /** Index of the first token after `every` / after a command `wait` (never a unit), or -1. */
        var unitBlockedAt = -1

        /** In a `wait` call without parentheses (`wait 500 ms`). */
        var waitCommand = false

        /** Index of the `)` that closes an event header (a statement may follow it), or -1. */
        var headerCloseAt = -1

        fun emit(start: Int, kind: TokenKind) {
            val last = out.lastOrNull()
            if (last != null && last.kind == kind) return
            if (last != null && last.start == start) {
                out[out.lastIndex] = Token(start, kind)
                if (out.size >= 2 && out[out.size - 2].kind == kind) out.removeAt(out.lastIndex)
                return
            }
            out += Token(start, kind)
        }

        fun run(state: Int): LineTokens {
            var end = STATE_NORMAL
            when (state) {
                STATE_TRIPLE_DOUBLE, STATE_TRIPLE_SINGLE, STATE_F_TRIPLE_DOUBLE, STATE_F_TRIPLE_SINGLE -> {
                    val quote = if (state == STATE_TRIPLE_DOUBLE || state == STATE_F_TRIPLE_DOUBLE) '"' else '\''
                    val f = state >= STATE_F_TRIPLE_DOUBLE
                    if (!string(0, quote, triple = true, f = f, continuing = true)) end = state
                    stmtStart = false
                }
            }
            if (end == STATE_NORMAL) end = code(stopAtBrace = false)
            if (out.isEmpty()) out += Token(0, TokenKind.Plain)
            return LineTokens(out, end)
        }

        /**
         * Lexes code until the end of the line (or an unmatched `}` when [stopAtBrace]).
         * Returns the state for the next line.
         */
        fun code(stopAtBrace: Boolean): Int {
            var braces = 0
            while (i < s.length) {
                val c = s[i]
                when {
                    c == ' ' || c == '\t' -> {
                        // Whitespace keeps the color of what came before (no extra spans).
                        if (out.isEmpty()) emit(i, TokenKind.Plain)
                        i++
                    }
                    c == '#' && !stopAtBrace -> {
                        emit(i, TokenKind.Comment)
                        i = s.length
                    }
                    c == '"' || c == '\'' -> {
                        val start = i
                        val triple = !stopAtBrace && isTriple(i, c)
                        emit(start, TokenKind.String)
                        if (!string(i, c, triple, f = false)) {
                            return if (c == '"') STATE_TRIPLE_DOUBLE else STATE_TRIPLE_SINGLE
                        }
                        afterDot = false
                        lastWord = null
                        value()
                    }
                    c == '\\' && stopAtBrace && i + 1 < s.length && (s[i + 1] == '"' || s[i + 1] == '\'') -> {
                        // An escaped string inside an f-string's braces: \"best\".
                        emit(i, TokenKind.String)
                        val q = s[i + 1]
                        i += 2
                        while (i < s.length && !(s[i] == '\\' && i + 1 < s.length && s[i + 1] == q)) i++
                        i = minOf(s.length, i + 2)
                    }
                    (c == 'f' || c == 'F') && i + 1 < s.length && (s[i + 1] == '"' || s[i + 1] == '\'') &&
                        (i == 0 || !isNameContinue(Character.codePointBefore(s, i))) -> {
                        val q = s[i + 1]
                        emit(i, TokenKind.String)
                        i++
                        val triple = !stopAtBrace && isTriple(i, q)
                        if (!string(i, q, triple, f = true)) {
                            return if (q == '"') STATE_F_TRIPLE_DOUBLE else STATE_F_TRIPLE_SINGLE
                        }
                        afterDot = false
                        lastWord = null
                        value()
                    }
                    // Numbers are ASCII digits only, as in the engine's lexer.
                    c in '0'..'9' -> {
                        val start = i
                        number()
                        if (afterDot && start > 0 && s[start - 1] == '.') emit(start, TokenKind.Plain) else emit(start, TokenKind.Number)
                        afterDot = false
                        lastWord = null
                        value()
                    }
                    isNameStart(Character.codePointAt(s, i)) -> word()
                    else -> {
                        if (stopAtBrace) {
                            if (c == '{') braces++
                            if (c == '}') {
                                if (braces == 0) return STATE_NORMAL
                                braces--
                            }
                        } else {
                            if (c == '(' || c == '[' || c == '{') depth++
                            if ((c == ')' || c == ']' || c == '}') && depth > 0) depth--
                        }
                        emit(i, TokenKind.Operator)
                        afterDot = c == '.'
                        if (c != '.') lastWord = null
                        prevValue = c == ')' || c == ']' || c == '}'
                        // `released("A") Player.alpha = 50 end`: a statement follows the header.
                        stmtStart = c == ';' || i == headerCloseAt
                        if (c == ';') waitCommand = false
                        // A whole code point, so an emoji is never split into two tokens.
                        i += Character.charCount(Character.codePointAt(s, i))
                    }
                }
            }
            return STATE_NORMAL
        }

        fun isTriple(at: Int, q: Char) = at + 2 < s.length && s[at + 1] == q && s[at + 2] == q

        /**
         * A string starting at [start] (the opening quote, or the line start when
         * [continuing] a triple string). Returns false when a triple string goes on in the
         * next line.
         */
        fun string(start: Int, q: Char, triple: Boolean, f: Boolean, continuing: Boolean = false): Boolean {
            i = start
            emit(i, TokenKind.String)
            // A line that continues a triple string starts inside it (no opening quote).
            if (!continuing) i += if (triple) 3 else 1
            while (i < s.length) {
                val c = s[i]
                when {
                    c == '\\' -> i += 2
                    c == q && (!triple || isTriple(i, q)) -> {
                        i += if (triple) 3 else 1
                        return true
                    }
                    f && c == '{' && i + 1 < s.length && s[i + 1] == '{' -> i += 2
                    f && c == '{' -> {
                        emit(i, TokenKind.Interpolation)
                        i++
                        lastWord = null
                        afterDot = false
                        val wasStart = stmtStart
                        stmtStart = false
                        inInterpolation++
                        code(stopAtBrace = true)
                        inInterpolation--
                        stmtStart = wasStart
                        if (i < s.length && s[i] == '}') {
                            emit(i, TokenKind.Interpolation)
                            i++
                        }
                        emit(i, TokenKind.String)
                    }
                    else -> i++
                }
            }
            i = s.length
            // A one-line string without its closing quote just ends with the line.
            return !triple
        }

        fun number() {
            if (s[i] == '0' && i + 1 < s.length && (s[i + 1] == 'x' || s[i + 1] == 'X' || s[i + 1] == 'b' || s[i + 1] == 'B')) {
                i += 2
                while (i < s.length && (s[i].isLetterOrDigit() || s[i] == '_')) i++
                return
            }
            while (i < s.length && (s[i].isDigit() || s[i] == '_')) i++
            if (i + 1 < s.length && s[i] == '.' && s[i + 1].isDigit()) {
                i++
                while (i < s.length && (s[i].isDigit() || s[i] == '_')) i++
            }
            if (i < s.length && (s[i] == 'e' || s[i] == 'E')) {
                var j = i + 1
                if (j < s.length && (s[j] == '+' || s[j] == '-')) j++
                if (j < s.length && s[j].isDigit()) {
                    i = j
                    while (i < s.length && s[i].isDigit()) i++
                }
            }
        }

        /** The token just lexed ends a value. */
        fun value() {
            prevValue = true
            stmtStart = false
        }

        fun word() {
            val start = i
            i = wordEnd(start)
            val w = s.subSequence(start, i).toString()
            val atStart = stmtStart && !afterDot && inInterpolation == 0
            val kind = when {
                // A member after `.` is never a keyword or module (`create.class`, `obj.end`).
                afterDot -> TokenKind.Plain
                lastWord == "func" || lastWord == "function" || lastWord == "class" || lastWord == "extends" -> TokenKind.Definition
                isUnit(w, start) -> TokenKind.Keyword
                atStart && w == "every" && everyDo(i).also { everyDoAt = it } >= 0 -> {
                    unitBlockedAt = skipSpaces(i)
                    TokenKind.Keyword
                }
                atStart && w in events && eventHeaderClose(i).also { headerCloseAt = it } >= 0 -> TokenKind.Definition
                w in keywords -> TokenKind.Keyword
                w in shapeWords && afterBodyShape(start) -> TokenKind.Constant
                w in constants -> TokenKind.Constant
                w in modules -> TokenKind.Module
                w in builtins -> TokenKind.Builtin
                else -> TokenKind.Plain
            }
            if (atStart && w == "wait" && kind == TokenKind.Builtin) startWaitCommand()
            emit(start, kind)
            afterDot = false
            lastWord = if (kind == TokenKind.Keyword) w else null
            prevValue = kind != TokenKind.Keyword
            stmtStart = kind == TokenKind.Keyword && w in bodyStarters
        }

        /** The end of the name that starts at [from] (code points: letters of any script). */
        fun wordEnd(from: Int): Int {
            var j = from
            while (j < s.length) {
                val cp = Character.codePointAt(s, j)
                if (!isNameContinue(cp)) break
                j += Character.charCount(cp)
            }
            return j
        }

        fun skipSpaces(from: Int): Int {
            var j = from
            while (j < s.length && (s[j] == ' ' || s[j] == '\t')) j++
            return j
        }

        /** A name starts at [at]. */
        fun nameAt(at: Int) = at < s.length && isNameStart(Character.codePointAt(s, at))

        /**
         * The `do` of an `every` header that starts before [from]: a whole word later on the
         * line, outside brackets and strings (`murka-lang` `at_every`). -1 when there is none,
         * so `var every = 1.2` and `wait(every)` stay names.
         */
        fun everyDo(from: Int): Int {
            var j = from
            var d = 0
            var prevDot = false
            while (j < s.length) {
                val c = s[j]
                when {
                    c == '#' || (c == ';' && d == 0) -> return -1
                    c == '"' || c == '\'' -> {
                        j = skipString(j)
                        prevDot = false
                        continue
                    }
                    c == '(' || c == '[' || c == '{' -> d++
                    c == ')' || c == ']' || c == '}' -> if (d > 0) d--
                    nameAt(j) -> {
                        val end = wordEnd(j)
                        if (d == 0 && !prevDot && end - j == 2 && s[j] == 'd' && s[j + 1] == 'o') return j
                        j = end
                        prevDot = false
                        continue
                    }
                }
                if (c != ' ' && c != '\t') prevDot = c == '.'
                j++
            }
            return -1
        }

        /** The index after a one-line string that starts at [at]; the line end when it is not closed. */
        fun skipString(at: Int): Int {
            val q = s[at]
            var j = at + 1
            while (j < s.length) {
                when (s[j]) {
                    '\\' -> j += 2
                    q -> return j + 1
                    else -> j++
                }
            }
            return s.length
        }

        /**
         * An event header without `func` after the event name that ends at [from]
         * (`pressed("Jump")`, `collision.class("A", "B")`, `back()`): only texts in quotes
         * inside, then the end of the line, `;` or a statement (`murka-lang` `event_header`).
         * Returns the index of its `)`, or -1 when it is an expression (`pressed("A").x`).
         */
        fun eventHeaderClose(from: Int): Int {
            var j = skipSpaces(from)
            if (j < s.length && s[j] == '.') {
                j = skipSpaces(j + 1)
                if (!nameAt(j)) return -1
                j = skipSpaces(wordEnd(j))
            }
            if (j >= s.length || s[j] != '(') return -1
            j++
            while (true) {
                j = skipSpaces(j)
                if (j >= s.length) return -1
                if (s[j] == ')') break
                if (s[j] != '"' && s[j] != '\'') return -1
                val end = skipString(j)
                if (end > s.length || s[end - 1] != s[j] || end - j < 2) return -1
                j = skipSpaces(end)
                if (j < s.length && s[j] == ',') {
                    j++
                    continue
                }
                if (j < s.length && s[j] == ')') break
                return -1
            }
            val close = j
            val after = skipSpaces(close + 1)
            if (after >= s.length || s[after] == ';' || s[after] == '#') return close
            if (!nameAt(after)) return -1
            val next = s.subSequence(after, wordEnd(after)).toString()
            val startsStatement = next in statementKeywords ||
                (next !in keywords && next != "true" && next != "false" && next != "nil")
            return if (startsStatement) close else -1
        }

        /** `wait 500 ms`: the bare `wait` at a statement start with a value after it. */
        fun startWaitCommand() {
            val j = skipSpaces(i)
            if (j == i || j >= s.length) return
            if (s[j] in "(.=[,;#)") return
            waitCommand = true
            unitBlockedAt = j
        }

        /**
         * A time unit word starting at [start]: right after a value (never the first token of
         * the time), at bracket depth 0, and before the `do` of `every` or, after a command
         * `wait`, at the end of the value (`murka-lang` `time_unit_here`, `unit_ends_value`).
         */
        fun isUnit(w: String, start: Int): Boolean {
            if (w !in timeUnits || !prevValue || depth != 0 || inInterpolation > 0 || start == unitBlockedAt) return false
            val next = skipSpaces(i)
            if (everyDoAt >= 0 && next == everyDoAt) return true
            if (!waitCommand) return false
            if (next >= s.length || s[next] in ";,)#") return true
            if (!nameAt(next)) return false
            return s.subSequence(next, wordEnd(next)).toString() in valueEnders
        }

        /**
         * The word at [start] (ending at [i]) is the whole value of `body.shape =` / `==` /
         * `!=` (docs/m16.md §2.1); `body.shape = box + ""` is not a shape word.
         */
        fun afterBodyShape(start: Int): Boolean {
            val next = skipSpaces(i)
            val endsValue = next >= s.length || s[next] in ";#)" ||
                (nameAt(next) && s.subSequence(next, wordEnd(next)).toString() in shapeValueEnders)
            if (!endsValue) return false
            var j = start - 1
            fun back() {
                while (j >= 0 && (s[j] == ' ' || s[j] == '\t')) j--
            }
            fun expect(text: String): Boolean {
                val from = j - text.length + 1
                if (from < 0 || s.subSequence(from, j + 1).toString() != text) return false
                j = from - 1
                return true
            }
            back()
            if (j < 0 || s[j] != '=') return false
            j--
            if (j >= 0 && (s[j] == '=' || s[j] == '!')) j--
            // `body.shape <= box`, `+=`: not an assignment or a comparison of equality.
            if (j >= 0 && s[j] in "<>+-*/%=!") return false
            back()
            if (!expect("shape")) return false
            back()
            if (j < 0 || s[j] != '.') return false
            j--
            back()
            if (!expect("body")) return false
            return j < 0 || !isNameContinue(Character.codePointBefore(s, j + 1))
        }
    }
}
