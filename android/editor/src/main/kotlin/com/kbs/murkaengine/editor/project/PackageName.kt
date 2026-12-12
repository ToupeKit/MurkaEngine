package com.kbs.murkaengine.editor.project

/**
 * Package name (application id) rules of `murka export`: the same checks, in the same order,
 * as `check_package` in engine/crates/murka-cli/src/export.rs. The UI turns each problem
 * into the matching string resource (the CLI's message without its `--package` hints).
 */
object PackageName {
    const val EXAMPLE = "com.yourname.catgame"
    const val MAX_LENGTH = 150

    private val RESERVED = setOf("com.kbs.murkaengine", "com.kbs.murkaengine.player")

    private val JAVA_KEYWORDS = setOf(
        "abstract", "assert", "boolean", "break", "byte", "case", "catch", "char", "class",
        "const", "continue", "default", "do", "double", "else", "enum", "extends", "final",
        "finally", "float", "for", "goto", "if", "implements", "import", "instanceof", "int",
        "interface", "long", "native", "new", "package", "private", "protected", "public",
        "return", "short", "static", "strictfp", "super", "switch", "synchronized", "this",
        "throw", "throws", "transient", "try", "void", "volatile", "while", "true", "false",
        "null", "_",
    )

    sealed interface Problem {
        data object Empty : Problem
        data object HasSpace : Problem
        data object Reserved : Problem
        data object OnePart : Problem
        data object EmptyPart : Problem
        data class BadChar(val char: String) : Problem
        data class BadStart(val part: String) : Problem
        data class TooLong(val length: Int) : Problem
    }

    sealed interface Warning {
        data object ComExample : Warning
        data class JavaKeyword(val word: String) : Warning
        data object Uppercase : Warning
    }

    /** Either one blocking problem, or the warnings of a usable name. */
    data class Result(val problem: Problem?, val warnings: List<Warning>) {
        val isValid: Boolean get() = problem == null
    }

    private fun isAsciiLetter(c: Char) = c in 'a'..'z' || c in 'A'..'Z'
    private fun isAllowed(c: Char) = isAsciiLetter(c) || c in '0'..'9' || c == '_'

    fun check(id: String): Result {
        fun fail(p: Problem) = Result(p, emptyList())
        if (id.isBlank()) return fail(Problem.Empty)
        if (id.any { it.isWhitespace() }) return fail(Problem.HasSpace)
        if (id in RESERVED || id.startsWith("com.kbs.murkaengine.")) return fail(Problem.Reserved)
        val parts = id.split('.')
        if (parts.size < 2) return fail(Problem.OnePart)
        for (part in parts) {
            if (part.isEmpty()) return fail(Problem.EmptyPart)
            val bad = part.codePoints().toArray().firstOrNull { cp ->
                cp > 0xFFFF || !isAllowed(cp.toChar())
            }
            if (bad != null) return fail(Problem.BadChar(String(Character.toChars(bad))))
            if (!isAsciiLetter(part[0])) return fail(Problem.BadStart(part))
        }
        // UTF-8 length like Rust's `len()`; only ASCII can get this far, so it is the same.
        if (id.length > MAX_LENGTH) return fail(Problem.TooLong(id.length))
        val warnings = ArrayList<Warning>()
        if (parts[0] == "com" && parts[1] == "example") warnings.add(Warning.ComExample)
        parts.firstOrNull { it.lowercase() in JAVA_KEYWORDS }?.let { warnings.add(Warning.JavaKeyword(it)) }
        if (id.any { it in 'A'..'Z' }) warnings.add(Warning.Uppercase)
        return Result(null, warnings)
    }

    /**
     * A package proposed from a project name: `com.example.<letters and digits of the name>`
     * (the `com.example` warning reminds to change it before publishing).
     */
    fun proposeFrom(projectName: String): String {
        val slug = projectName.lowercase()
            .filter { it in 'a'..'z' || it in '0'..'9' }
            .let { if (it.isEmpty() || it[0] in '0'..'9') "game$it" else it }
            .take(60)
        return "com.example.$slug"
    }
}
