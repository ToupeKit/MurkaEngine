package com.kbs.murkaengine.editor.code

import android.os.Bundle
import io.github.rosemoe.sora.lang.EmptyLanguage
import io.github.rosemoe.sora.lang.analysis.AnalyzeManager
import io.github.rosemoe.sora.lang.analysis.AsyncIncrementalAnalyzeManager
import io.github.rosemoe.sora.lang.analysis.IncrementalAnalyzeManager.LineTokenizeResult
import io.github.rosemoe.sora.lang.completion.CompletionPublisher
import io.github.rosemoe.sora.lang.styling.CodeBlock
import io.github.rosemoe.sora.lang.styling.Span
import io.github.rosemoe.sora.lang.styling.SpanFactory
import io.github.rosemoe.sora.lang.styling.TextStyle
import io.github.rosemoe.sora.text.CharPosition
import io.github.rosemoe.sora.text.Content
import io.github.rosemoe.sora.text.ContentReference

/** Sora color ids of the MurkaPL token kinds (custom ids above Sora's own). */
object MurkaColors {
    private const val BASE = 300

    fun id(kind: TokenKind): Int = BASE + kind.ordinal
}

/**
 * MurkaPL for the Sora code editor: incremental highlighting (only changed lines are
 * re-tokenized, on Sora's analysis thread) and auto-indent. No autocomplete (decided for
 * M13.2), no code blocks or folding.
 */
class MurkaLanguage : EmptyLanguage() {
    private val analyzer = MurkaAnalyzer()

    override fun getAnalyzeManager(): AnalyzeManager = analyzer

    override fun requireAutoComplete(
        content: ContentReference,
        position: CharPosition,
        publisher: CompletionPublisher,
        extraArguments: Bundle,
    ) = Unit

    override fun getIndentAdvance(content: ContentReference, line: Int, column: Int): Int =
        IndentRules.advanceAfter(content.getLine(line).substring(0, column.coerceAtMost(content.getColumnCount(line))))

    override fun useTab(): Boolean = false

    override fun destroy() {
        analyzer.destroy()
    }
}

private class MurkaAnalyzer : AsyncIncrementalAnalyzeManager<Int, Token>() {
    override fun getInitialState(): Int = MurkaTokenizer.STATE_NORMAL

    override fun stateEquals(state: Int, another: Int): Boolean = state == another

    override fun tokenizeLine(line: CharSequence, state: Int, lineIndex: Int): LineTokenizeResult<Int, Token> {
        val result = MurkaTokenizer.tokenizeLine(line, state)
        return LineTokenizeResult(result.endState, result.tokens)
    }

    override fun generateSpansForLine(tokens: LineTokenizeResult<Int, Token>): List<Span> {
        val spans = ArrayList<Span>(tokens.tokens.size + 1)
        // Sora wants a span at column 0.
        if (tokens.tokens.firstOrNull()?.start != 0) {
            spans += SpanFactory.obtain(0, TextStyle.makeStyle(MurkaColors.id(TokenKind.Plain)))
        }
        for (t in tokens.tokens) {
            spans += SpanFactory.obtain(t.start, TextStyle.makeStyle(MurkaColors.id(t.kind)))
        }
        return spans
    }

    override fun computeBlocks(text: Content, delegate: CodeBlockAnalyzeDelegate): List<CodeBlock> = emptyList()

    override fun onAbandonState(state: Int) = Unit

    override fun onAddState(state: Int) = Unit
}
