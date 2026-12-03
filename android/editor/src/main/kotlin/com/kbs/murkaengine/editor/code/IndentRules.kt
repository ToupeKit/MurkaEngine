package com.kbs.murkaengine.editor.code

/** Auto-indent for MurkaPL: the line after a block opener gets one more level (4 spaces). */
object IndentRules {
    const val INDENT = 4

    private val openers = setOf("func", "class", "if", "elif", "else", "while", "for", "try", "catch", "finally")

    /** Extra indent for the line after [line] (the text before the cursor). */
    fun advanceAfter(line: CharSequence): Int {
        val tokens = MurkaTokenizer.tokenizeLine(line, MurkaTokenizer.STATE_NORMAL).tokens
        // Keywords as the tokenizer sees them (not inside strings or comments).
        val words = ArrayList<String>()
        for ((n, t) in tokens.withIndex()) {
            if (t.kind != TokenKind.Keyword) continue
            val end = if (n + 1 < tokens.size) tokens[n + 1].start else line.length
            // Neighbouring keywords share one token ("then return end").
            words += line.subSequence(t.start, end).toString().split(' ', '\t').filter { it.isNotEmpty() }
        }
        val first = words.firstOrNull() ?: return 0
        // `if x then return end`, `func f() end`: closed on the same line.
        if (words.last() == "end") return 0
        val opens = first in openers || words.last() == "then" || words.last() == "do"
        return if (opens) INDENT else 0
    }
}
