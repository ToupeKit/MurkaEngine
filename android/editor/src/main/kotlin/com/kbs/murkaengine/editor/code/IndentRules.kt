package com.kbs.murkaengine.editor.code

/** Auto-indent for MurkaPL: the line after a block opener gets one more level (4 spaces). */
object IndentRules {
    const val INDENT = 4

    private val openers = setOf("func", "function", "class", "if", "elif", "else", "while", "for", "try", "catch", "finally")

    /** Extra indent for the line after [line] (the text before the cursor). */
    fun advanceAfter(line: CharSequence): Int {
        val tokens = MurkaTokenizer.tokenizeLine(line, MurkaTokenizer.STATE_NORMAL).tokens
        // Keywords as the tokenizer sees them (not inside strings or comments).
        val words = ArrayList<String>()
        var anonymousFunc = false
        for ((n, t) in tokens.withIndex()) {
            if (t.kind != TokenKind.Keyword) continue
            val end = if (n + 1 < tokens.size) tokens[n + 1].start else line.length
            // Neighbouring keywords share one token ("then return end").
            val chunk = line.subSequence(t.start, end).toString()
            words += chunk.split(' ', '\t').filter { it.isNotEmpty() }
            // `var f = function(x)`, `callback(func(x)`: an anonymous function opens a block too.
            // The '(' is its own token, so look at the line text right after the keyword.
            if (t.start > 0 && anonymousFuncAt(line, t.start)) anonymousFunc = true
        }
        // An event header without `func` (`pressed("Jump")`): the tokenizer colors only such a
        // name as a definition when no keyword comes before it on the line.
        val header = tokens.firstOrNull { t -> !lineText(line, tokens, t).isBlank() }?.kind == TokenKind.Definition
        val first = words.firstOrNull()
        if (first == null && !header) return 0
        // `if x then return end`, `func f() end`, `pressed("A") x() end`: closed on the same line.
        if (words.lastOrNull() == "end") return 0
        val opens = header || first in openers || anonymousFunc || words.last() == "then" || words.last() == "do"
        return if (opens) INDENT else 0
    }

    private fun lineText(line: CharSequence, tokens: List<Token>, t: Token): CharSequence {
        val n = tokens.indexOf(t)
        val end = if (n + 1 < tokens.size) tokens[n + 1].start else line.length
        return line.subSequence(t.start, end)
    }

    /** True if `func`/`function` starts at [start] and is followed (after spaces) by '('. */
    private fun anonymousFuncAt(line: CharSequence, start: Int): Boolean {
        val m = Regex("""(?:func|function)\s*\(""").matchAt(line, start) ?: return false
        // Not part of a longer word such as `funcs(`.
        return m.value.trimEnd('(', ' ', '\t').let { it == "func" || it == "function" }
    }
}
