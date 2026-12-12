package com.kbs.murkaengine.editor.code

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

    /** The name after `func`, `class` and `extends`. */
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
        "audio", "camera", "create", "destroy", "device", "draw", "find", "game", "hardware",
        "load", "save", "scene", "screen", "touch", "math",
    )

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
            var depth = 0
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
                        (i == 0 || !isIdentPart(s[i - 1])) -> {
                        val q = s[i + 1]
                        emit(i, TokenKind.String)
                        i++
                        val triple = !stopAtBrace && isTriple(i, q)
                        if (!string(i, q, triple, f = true)) {
                            return if (q == '"') STATE_F_TRIPLE_DOUBLE else STATE_F_TRIPLE_SINGLE
                        }
                        afterDot = false
                        lastWord = null
                    }
                    c.isDigit() -> {
                        val start = i
                        number()
                        if (afterDot && start > 0 && s[start - 1] == '.') emit(start, TokenKind.Plain) else emit(start, TokenKind.Number)
                        afterDot = false
                        lastWord = null
                    }
                    isIdentStart(c) -> word()
                    else -> {
                        if (stopAtBrace) {
                            if (c == '{') depth++
                            if (c == '}') {
                                if (depth == 0) return STATE_NORMAL
                                depth--
                            }
                        }
                        emit(i, TokenKind.Operator)
                        afterDot = c == '.'
                        if (c != '.') lastWord = null
                        i++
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
                        code(stopAtBrace = true)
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

        fun word() {
            val start = i
            while (i < s.length && isIdentPart(s[i])) i++
            val w = s.subSequence(start, i).toString()
            val kind = when {
                // A member after `.` is never a keyword or module (`create.class`, `obj.end`).
                afterDot -> TokenKind.Plain
                lastWord == "func" || lastWord == "function" || lastWord == "class" || lastWord == "extends" -> TokenKind.Definition
                w in keywords -> TokenKind.Keyword
                w in constants -> TokenKind.Constant
                w in modules -> TokenKind.Module
                w in builtins -> TokenKind.Builtin
                else -> TokenKind.Plain
            }
            emit(start, kind)
            afterDot = false
            lastWord = if (kind == TokenKind.Keyword) w else null
        }

        fun isIdentStart(c: Char) = c == '_' || c.isLetter()

        fun isIdentPart(c: Char) = c == '_' || c.isLetterOrDigit()
    }
}
