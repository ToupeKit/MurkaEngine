package com.kbs.murkaengine.editor.project

/**
 * The MurkaEngine data value syntax (docs/mscn.md §4), as used by `project.mproj`: a Kotlin
 * mirror of `murka-core`'s parser and writer, small enough for the editor to read and edit
 * manifests without the native library. The Rust side stays the authority (`murka check`);
 * this only has to agree on the values the editor reads and writes.
 */
sealed interface DataValue {
    data object Nil : DataValue
    data class Bool(val value: Boolean) : DataValue
    data class Int(val value: Long) : DataValue
    data class Float(val value: Double) : DataValue
    data class Str(val value: String) : DataValue
    data class ListValue(val items: List<DataValue>) : DataValue
    /** Insertion order matters (it is kept when the file is written back). */
    data class MapValue(val entries: List<Pair<String, DataValue>>) : DataValue {
        operator fun get(key: String): DataValue? = entries.firstOrNull { it.first == key }?.second

        /** A copy with [key] set: replaced in place, or appended when it is new. */
        fun with(key: String, value: DataValue): MapValue =
            if (entries.any { it.first == key }) {
                MapValue(entries.map { if (it.first == key) key to value else it })
            } else {
                MapValue(entries + (key to value))
            }
    }
    data class Res(val path: String) : DataValue
    /** `RGB(1, 2, 3)`, `Vec2(x = 1, y = 2)`: kept as data, never evaluated. */
    data class Typed(
        val name: String,
        val args: List<DataValue>,
        val named: List<Pair<String, DataValue>>,
    ) : DataValue
}

/** A syntax error with a 1-based line, like the engine reports them. */
class DataSyntaxException(message: String, val line: kotlin.Int) : Exception("line $line: $message")

private val KEYWORDS = setOf(
    "and", "as", "break", "catch", "class", "const", "continue", "do", "elif", "else", "end",
    "extends", "false", "finally", "for", "from", "func", "function", "global", "if", "import", "in", "is",
    "nil", "not", "or", "return", "self", "super", "then", "throw", "true", "try", "var", "while",
)
private val RESERVED_WORDS = setOf("await", "enum", "export", "match", "signal", "yield")

/**
 * A combining mark: an accent typed as its own character after a letter. A mirror of
 * `murka-lang`'s `is_combining_mark`: such marks are never part of a name, so two names that
 * look the same can never differ silently (docs/m16.md §3.3).
 */
fun isCombiningMark(cp: Int): Boolean =
    cp in 0x0300..0x036F || cp in 0x0483..0x0489 || cp in 0x1AB0..0x1AFF ||
        cp in 0x1DC0..0x1DFF || cp in 0x20D0..0x20FF || cp in 0xFE20..0xFE2F

/**
 * Can the code point [cp] start a name? Letters of any script and `_`: the same rule as
 * `murka-lang`'s `is_ident_start` (docs/m16.md §3.2). Code points, not UTF-16 units, so
 * letters outside the BMP work and an emoji's surrogate halves never count.
 */
fun isNameStart(cp: Int): Boolean = cp == '_'.code || (Character.isAlphabetic(cp) && !isCombiningMark(cp))

/** Can [cp] continue a name? Digits only as ASCII `0-9` (`уровень2`, never `x²`). */
fun isNameContinue(cp: Int): Boolean = cp in '0'.code..'9'.code || isNameStart(cp)

/** Is [name] made like a name (keywords pass): `Кот`, `їжак_2`, `Player`. */
fun hasNameShape(name: String): Boolean {
    if (name.isEmpty() || !isNameStart(name.codePointAt(0))) return false
    var i = 0
    while (i < name.length) {
        val cp = name.codePointAt(i)
        if (!isNameContinue(cp)) return false
        i += Character.charCount(cp)
    }
    return true
}

/** A keyword or reserved word, which can never be a bare name. */
fun isKeyword(name: String): Boolean = name in KEYWORDS || name in RESERVED_WORDS

/**
 * A name the MurkaPL lexer reads bare: letters of any script (`murka-lang` `is_identifier`).
 * The reader accepts such keys; writers use the ASCII [isPlainName].
 */
fun isScriptName(name: String): Boolean = hasNameShape(name) && !isKeyword(name)

/**
 * A map key written bare (`murka-core`'s `is_ascii_plain_name`). Writers keep ASCII, so files
 * the editor writes stay readable by 1.0 players; other keys are written in quotes.
 */
fun isPlainName(name: String): Boolean = name.all { it.code < 0x80 } && isScriptName(name)

/** A string literal the MurkaPL lexer reads back as [text] (`murka-core` `quote`). */
fun quote(text: String): String = buildString {
    append('"')
    var i = 0
    while (i < text.length) {
        val cp = text.codePointAt(i)
        when (cp) {
            '"'.code -> append("\\\"")
            '\\'.code -> append("\\\\")
            '\n'.code -> append("\\n")
            '\t'.code -> append("\\t")
            '\r'.code -> append("\\r")
            0 -> append("\\0")
            else -> if (Character.isISOControl(cp)) {
                append("\\u{").append(Integer.toHexString(cp)).append('}')
            } else {
                appendCodePoint(cp)
            }
        }
        i += Character.charCount(cp)
    }
    append('"')
}

/** Shortest round-trip float text that always reads back as a float (`2.0`, `0.001`). */
fun formatFloat(value: Double): String {
    if (!value.isFinite()) return "0.0"
    if (value == 0.0) return if (1.0 / value < 0) "-0.0" else "0.0"
    val abs = kotlin.math.abs(value)
    // Rust's `{:?}` switches to exponent form outside 1e-5..1e16; match it so both writers
    // produce the same text for the same value.
    if (abs >= 1e16 || abs < 1e-5) {
        val text = value.toString() // "1.0E-7"
        val mantissa = text.substringBefore('E').removeSuffix(".0")
        return mantissa + "e" + text.substringAfter('E')
    }
    val plain = java.math.BigDecimal(value.toString()).toPlainString()
    return if ('.' in plain) plain else "$plain.0"
}

/** The value on one line (`murka-core` `inline`). */
fun inline(value: DataValue): String = buildString { writeInline(value, this) }

private fun writeInline(value: DataValue, out: StringBuilder) {
    when (value) {
        DataValue.Nil -> out.append("nil")
        is DataValue.Bool -> out.append(if (value.value) "true" else "false")
        is DataValue.Int -> out.append(value.value)
        is DataValue.Float -> out.append(formatFloat(value.value))
        is DataValue.Str -> out.append(quote(value.value))
        is DataValue.Res -> out.append("res(").append(quote(value.path)).append(')')
        is DataValue.ListValue -> {
            out.append('[')
            value.items.forEachIndexed { i, item ->
                if (i > 0) out.append(", ")
                writeInline(item, out)
            }
            out.append(']')
        }
        is DataValue.MapValue -> {
            out.append('{')
            value.entries.forEachIndexed { i, (key, item) ->
                if (i > 0) out.append(", ")
                out.append(if (isPlainName(key)) key else quote(key)).append(": ")
                writeInline(item, out)
            }
            out.append('}')
        }
        is DataValue.Typed -> {
            out.append(value.name).append('(')
            var first = true
            for (arg in value.args) {
                if (!first) out.append(", ")
                first = false
                writeInline(arg, out)
            }
            for ((name, arg) in value.named) {
                if (!first) out.append(", ")
                first = false
                out.append(name).append(" = ")
                writeInline(arg, out)
            }
            out.append(')')
        }
    }
}

private const val MAX_LINE = 100

/**
 * `name = value` as the engine's canonical writer produces it: one line when it fits into
 * 100 columns, otherwise one element per line with a trailing comma. No final newline.
 */
fun assignment(name: String, value: DataValue): String = buildString {
    val prefix = "$name = "
    append(prefix)
    writeValue(value, 0, prefix.length, this)
}

private fun writeValue(value: DataValue, level: kotlin.Int, prefixLen: kotlin.Int, out: StringBuilder) {
    val oneLine = inline(value)
    val width = level * 4 + prefixLen + oneLine.codePointCount(0, oneLine.length)
    val splittable = when (value) {
        is DataValue.ListValue -> value.items.isNotEmpty()
        is DataValue.MapValue -> value.entries.isNotEmpty()
        is DataValue.Typed -> value.args.isNotEmpty() || value.named.isNotEmpty()
        else -> false
    }
    if (width <= MAX_LINE || !splittable) {
        out.append(oneLine)
        return
    }
    fun indent(n: kotlin.Int) = repeat(n) { out.append("    ") }
    val close = when (value) {
        is DataValue.ListValue -> {
            out.append("[\n")
            for (item in value.items) {
                indent(level + 1)
                writeValue(item, level + 1, 0, out)
                out.append(",\n")
            }
            ']'
        }
        is DataValue.MapValue -> {
            out.append("{\n")
            for ((key, item) in value.entries) {
                indent(level + 1)
                val k = (if (isPlainName(key)) key else quote(key)) + ": "
                out.append(k)
                writeValue(item, level + 1, k.length, out)
                out.append(",\n")
            }
            '}'
        }
        is DataValue.Typed -> {
            out.append(value.name).append("(\n")
            for (arg in value.args) {
                indent(level + 1)
                writeValue(arg, level + 1, 0, out)
                out.append(",\n")
            }
            for ((name, arg) in value.named) {
                indent(level + 1)
                val p = "$name = "
                out.append(p)
                writeValue(arg, level + 1, p.length, out)
                out.append(",\n")
            }
            ')'
        }
        else -> return
    }
    indent(level)
    out.append(close)
}

// ---- reading ---------------------------------------------------------------------------

internal enum class Tok { NAME, INT, FLOAT, STRING, PUNCT, NEWLINE, EOF }

internal data class Token(
    val kind: Tok,
    val text: String,
    val start: kotlin.Int,
    val end: kotlin.Int,
    val line: kotlin.Int,
    val intValue: Long = 0,
    val floatValue: Double = 0.0,
)

/** Tokens of a data file. Newlines inside brackets are dropped, as in MurkaPL. */
internal fun tokenize(src: String): List<Token> {
    val out = ArrayList<Token>()
    var i = 0
    var line = 1
    var depth = 0
    fun fail(msg: String): Nothing = throw DataSyntaxException(msg, line)
    while (i < src.length) {
        val c = src[i]
        when {
            c == '\n' -> {
                if (depth == 0) out.add(Token(Tok.NEWLINE, "\n", i, i + 1, line))
                line++
                i++
            }
            c == ' ' || c == '\t' || c == '\r' -> i++
            c == '#' -> while (i < src.length && src[i] != '\n') i++
            c == '"' || c == '\'' -> {
                val start = i
                val startLine = line
                val triple = src.startsWith("$c$c$c", i)
                i += if (triple) 3 else 1
                val sb = StringBuilder()
                while (true) {
                    if (i >= src.length) fail("unterminated string")
                    val ch = src[i]
                    if (triple && src.startsWith("$c$c$c", i)) {
                        i += 3
                        break
                    }
                    if (!triple && ch == c) {
                        i++
                        break
                    }
                    if (!triple && ch == '\n') fail("unterminated string")
                    if (ch == '\\') {
                        if (i + 1 >= src.length) fail("unterminated string")
                        val e = src[i + 1]
                        i += 2
                        when (e) {
                            'n' -> sb.append('\n')
                            't' -> sb.append('\t')
                            'r' -> sb.append('\r')
                            '\\' -> sb.append('\\')
                            '"' -> sb.append('"')
                            '\'' -> sb.append('\'')
                            '0' -> sb.append('\u0000')
                            'x' -> {
                                val hex = src.substring(i, minOf(i + 2, src.length))
                                val v = hex.takeIf { it.length == 2 }?.toIntOrNull(16)
                                    ?: fail("'\\x' must be followed by two hex digits")
                                sb.append(v.toChar())
                                i += 2
                            }
                            'u' -> {
                                if (i >= src.length || src[i] != '{') fail("invalid unicode escape")
                                val close = src.indexOf('}', i)
                                if (close < 0) fail("invalid unicode escape")
                                val cp = src.substring(i + 1, close).toIntOrNull(16)
                                    ?.takeIf { Character.isValidCodePoint(it) && close - i - 1 in 1..6 }
                                    ?: fail("invalid unicode escape")
                                sb.appendCodePoint(cp)
                                i = close + 1
                            }
                            else -> fail("unknown escape sequence '\\$e'")
                        }
                    } else {
                        if (ch == '\n') line++
                        sb.append(ch)
                        i++
                    }
                }
                out.add(Token(Tok.STRING, sb.toString(), start, i, startLine))
            }
            c in '0'..'9' -> {
                val start = i
                while (i < src.length && (isNameContinue(src.codePointAt(i)) || src[i] == '.' ||
                        ((src[i] == '-' || src[i] == '+') && (src[i - 1] == 'e' || src[i - 1] == 'E') &&
                            !src.startsWith("0x", start) && !src.startsWith("0X", start)))
                ) i++
                val text = src.substring(start, i)
                val clean = text.replace("_", "")
                val lower = clean.lowercase()
                when {
                    lower.startsWith("0x") -> out.add(Token(Tok.INT, text, start, i, line,
                        intValue = lower.drop(2).toLongOrNull(16) ?: fail("invalid number '$text'")))
                    lower.startsWith("0b") -> out.add(Token(Tok.INT, text, start, i, line,
                        intValue = lower.drop(2).toLongOrNull(2) ?: fail("invalid number '$text'")))
                    '.' in lower || 'e' in lower -> out.add(Token(Tok.FLOAT, text, start, i, line,
                        floatValue = lower.toDoubleOrNull()?.takeIf { it.isFinite() }
                            ?: fail("invalid number '$text'")))
                    else -> out.add(Token(Tok.INT, text, start, i, line,
                        intValue = lower.toLongOrNull() ?: fail("invalid number '$text'")))
                }
            }
            isNameStart(src.codePointAt(i)) -> {
                // Bare keys of any script (`{Кот: 1}`), as the engine's lexer reads them.
                val start = i
                while (i < src.length) {
                    val cp = src.codePointAt(i)
                    if (!isNameContinue(cp)) break
                    i += Character.charCount(cp)
                }
                out.add(Token(Tok.NAME, src.substring(start, i), start, i, line))
            }
            c in "[{(" -> {
                depth++
                out.add(Token(Tok.PUNCT, c.toString(), i, i + 1, line))
                i++
            }
            c in "]})" -> {
                if (depth > 0) depth--
                out.add(Token(Tok.PUNCT, c.toString(), i, i + 1, line))
                i++
            }
            c in ",:=-$" -> {
                out.add(Token(Tok.PUNCT, c.toString(), i, i + 1, line))
                i++
            }
            else -> fail("unexpected character '${String(Character.toChars(src.codePointAt(i)))}'")
        }
    }
    out.add(Token(Tok.EOF, "", src.length, src.length, line))
    return out
}

/** Recursive-descent reader over [tokens]. */
internal class ValueReader(private val tokens: List<Token>) {
    var pos = 0
    val peek: Token get() = tokens[pos]

    fun next(): Token = tokens[pos].also { if (it.kind != Tok.EOF) pos++ }

    fun fail(msg: String, t: Token = peek): Nothing = throw DataSyntaxException(msg, t.line)

    fun isPunct(text: String) = peek.kind == Tok.PUNCT && peek.text == text

    fun expectPunct(text: String) {
        if (!isPunct(text)) fail("expected '$text'")
        next()
    }

    fun value(): DataValue {
        val t = next()
        return when (t.kind) {
            Tok.INT -> DataValue.Int(t.intValue)
            Tok.FLOAT -> DataValue.Float(t.floatValue)
            Tok.STRING -> DataValue.Str(t.text)
            Tok.PUNCT -> when (t.text) {
                "-" -> when (val n = next().kind) {
                    Tok.INT -> DataValue.Int(-tokens[pos - 1].intValue)
                    Tok.FLOAT -> DataValue.Float(-tokens[pos - 1].floatValue)
                    else -> fail("expected a number after '-' (got $n)", t)
                }
                "[" -> {
                    val items = ArrayList<DataValue>()
                    while (!isPunct("]")) {
                        items.add(value())
                        if (!isPunct(",")) break
                        next()
                    }
                    expectPunct("]")
                    DataValue.ListValue(items)
                }
                "{" -> {
                    val entries = ArrayList<Pair<String, DataValue>>()
                    while (!isPunct("}")) {
                        val key = next()
                        if (key.kind != Tok.NAME && key.kind != Tok.STRING) fail("expected a map key", key)
                        expectPunct(":")
                        entries.add(key.text to value())
                        if (!isPunct(",")) break
                        next()
                    }
                    expectPunct("}")
                    DataValue.MapValue(entries)
                }
                // `$name` (local resources) exists only in scenes, never in a manifest.
                else -> fail("unexpected '${t.text}'", t)
            }
            Tok.NAME -> when (t.text) {
                "nil" -> DataValue.Nil
                "true" -> DataValue.Bool(true)
                "false" -> DataValue.Bool(false)
                else -> {
                    if (!isPunct("(")) fail("unexpected name '${t.text}'", t)
                    next()
                    val args = ArrayList<DataValue>()
                    val named = ArrayList<Pair<String, DataValue>>()
                    while (!isPunct(")")) {
                        val save = pos
                        val n = next()
                        if (n.kind == Tok.NAME && isPunct("=")) {
                            next()
                            named.add(n.text to value())
                        } else {
                            pos = save
                            if (named.isNotEmpty()) fail("positional argument after a named one")
                            args.add(value())
                        }
                        if (!isPunct(",")) break
                        next()
                    }
                    expectPunct(")")
                    if (t.text == "res" && named.isEmpty() && args.size == 1 && args[0] is DataValue.Str) {
                        DataValue.Res((args[0] as DataValue.Str).value)
                    } else {
                        DataValue.Typed(t.text, args, named)
                    }
                }
            }
            Tok.NEWLINE, Tok.EOF -> fail("expected a value", t)
        }
    }
}

/** Parses one value (tests, small strings). */
fun parseValue(text: String): DataValue {
    val reader = ValueReader(tokenize(text).filter { it.kind != Tok.NEWLINE })
    val v = reader.value()
    if (reader.peek.kind != Tok.EOF) reader.fail("unexpected text after the value")
    return v
}
