package com.kbs.murkaengine.editor.engine

import com.kbs.murkaengine.editor.util.AppStrings
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.editor.util.MiniJson
import com.kbs.murkaengine.editor.util.int
import com.kbs.murkaengine.editor.util.objects
import com.kbs.murkaengine.editor.util.str
import com.kbs.murkaengine.editor.util.strings

/**
 * One message of `murka check` (murka-core `CheckDiagnostic`). [file] is project-relative
 * ("" for problems without a file); [line] and [col] are 1-based, [col] counts code points;
 * [len] is the underline length in code points, -1 = to the end of the line.
 */
data class Diagnostic(
    val file: String,
    val line: Int,
    val col: Int,
    val len: Int,
    val isError: Boolean,
    val message: String,
    val hints: List<String> = emptyList(),
    val notes: List<String> = emptyList(),
)

/** The answer of `NativeBridge.checkProject`. [failure] is set when no check could run. */
data class CheckResult(
    val errors: Int,
    val warnings: Int,
    val diagnostics: List<Diagnostic>,
    val failure: String? = null,
) {
    fun forFile(path: String): List<Diagnostic> = diagnostics.filter { it.file == path }

    companion object {
        val Empty = CheckResult(0, 0, emptyList())

        fun failed(message: String) = CheckResult(0, 0, emptyList(), message)

        /** Parses `CheckReport::to_json`; malformed JSON becomes a [failure]. */
        fun parse(json: String): CheckResult = try {
            @Suppress("UNCHECKED_CAST")
            val root = MiniJson.parse(json) as? Map<String, Any?> ?: throw MiniJson.ParseException("not an object")
            CheckResult(
                errors = root.int("errors"),
                warnings = root.int("warnings"),
                diagnostics = root.objects("diagnostics").map { d ->
                    Diagnostic(
                        file = d.str("file"),
                        line = d.int("line"),
                        col = d.int("col"),
                        len = d.int("len"),
                        isError = d.str("severity") != "warning",
                        message = d.str("message"),
                        hints = d.strings("hints"),
                        notes = d.strings("notes"),
                    )
                },
            )
        } catch (e: MiniJson.ParseException) {
            failed(AppStrings.get(R.string.engine_answer_unreadable_detail, e.message.orEmpty()))
        }
    }
}
