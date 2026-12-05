package com.kbs.murkaengine.editor.util

/**
 * A small JSON reader for the engine's answers over JNI (diagnostics, error reports). The
 * platform's org.json is not available in JVM unit tests, and the editor only needs to read
 * well-formed JSON that libmurka.so wrote. Numbers become Long (or Double with a fraction),
 * objects LinkedHashMap, arrays List.
 */
object MiniJson {
    class ParseException(message: String) : Exception(message)

    /** Deeper arrays and objects are a [ParseException], not a StackOverflowError. */
    const val MAX_DEPTH = 256

    fun parse(text: String): Any? {
        val p = Parser(text)
        p.ws()
        val v = p.value()
        p.ws()
        if (p.i != text.length) throw ParseException("trailing text at ${p.i}")
        return v
    }

    private class Parser(val s: String) {
        var i = 0
        var depth = 0

        /** Parses a nested array or object with [read], counting the depth. */
        inline fun <T> nested(read: () -> T): T {
            if (++depth > MAX_DEPTH) fail("nested deeper than $MAX_DEPTH levels")
            try {
                return read()
            } finally {
                depth--
            }
        }

        fun ws() {
            while (i < s.length && s[i].isWhitespace()) i++
        }

        fun fail(what: String): Nothing = throw ParseException("$what at $i")

        fun value(): Any? {
            if (i >= s.length) fail("unexpected end")
            return when (val c = s[i]) {
                '{' -> nested { obj() }
                '[' -> nested { arr() }
                '"' -> str()
                't' -> word("true", true)
                'f' -> word("false", false)
                'n' -> word("null", null)
                else -> if (c == '-' || c.isDigit()) num() else fail("unexpected '$c'")
            }
        }

        fun word(w: String, v: Any?): Any? {
            if (!s.startsWith(w, i)) fail("expected $w")
            i += w.length
            return v
        }

        fun num(): Any {
            val start = i
            if (s[i] == '-') i++
            while (i < s.length && (s[i].isDigit() || s[i] in ".eE+-")) i++
            val t = s.substring(start, i)
            return t.toLongOrNull() ?: t.toDoubleOrNull() ?: fail("bad number")
        }

        fun str(): String {
            i++ // opening quote
            val sb = StringBuilder()
            while (true) {
                if (i >= s.length) fail("unterminated string")
                val c = s[i++]
                when (c) {
                    '"' -> return sb.toString()
                    '\\' -> {
                        if (i >= s.length) fail("bad escape")
                        when (val e = s[i++]) {
                            '"', '\\', '/' -> sb.append(e)
                            'n' -> sb.append('\n')
                            'r' -> sb.append('\r')
                            't' -> sb.append('\t')
                            'b' -> sb.append('\b')
                            'f' -> sb.append('\u000c')
                            'u' -> {
                                if (i + 4 > s.length) fail("bad \\u escape")
                                sb.append((s.substring(i, i + 4).toIntOrNull(16)?.takeIf { s[i] != '+' && s[i] != '-' } ?: fail("bad \\u escape")).toChar())
                                i += 4
                            }
                            else -> fail("bad escape \\$e")
                        }
                    }
                    else -> sb.append(c)
                }
            }
        }

        fun arr(): List<Any?> {
            i++
            val out = ArrayList<Any?>()
            ws()
            if (i < s.length && s[i] == ']') {
                i++
                return out
            }
            while (true) {
                ws()
                out += value()
                ws()
                if (i >= s.length) fail("unterminated array")
                when (s[i++]) {
                    ',' -> continue
                    ']' -> return out
                    else -> fail("expected , or ]")
                }
            }
        }

        fun obj(): Map<String, Any?> {
            i++
            val out = LinkedHashMap<String, Any?>()
            ws()
            if (i < s.length && s[i] == '}') {
                i++
                return out
            }
            while (true) {
                ws()
                if (i >= s.length || s[i] != '"') fail("expected a key")
                val k = str()
                ws()
                if (i >= s.length || s[i++] != ':') fail("expected :")
                ws()
                out[k] = value()
                ws()
                if (i >= s.length) fail("unterminated object")
                when (s[i++]) {
                    ',' -> continue
                    '}' -> return out
                    else -> fail("expected , or }")
                }
            }
        }
    }
}

/** Typed access to parsed JSON objects. */
fun Map<String, Any?>.str(key: String): String = this[key] as? String ?: ""

fun Map<String, Any?>.int(key: String): Int = (this[key] as? Number)?.toInt() ?: 0

fun Map<String, Any?>.strings(key: String): List<String> = (this[key] as? List<*>)?.filterIsInstance<String>().orEmpty()

@Suppress("UNCHECKED_CAST")
fun Map<String, Any?>.objects(key: String): List<Map<String, Any?>> =
    (this[key] as? List<*>)?.mapNotNull { it as? Map<String, Any?> }.orEmpty()
