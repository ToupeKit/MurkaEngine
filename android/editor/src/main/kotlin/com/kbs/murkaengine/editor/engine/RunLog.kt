package com.kbs.murkaengine.editor.engine

import com.kbs.murkaengine.editor.util.MiniJson
import com.kbs.murkaengine.editor.util.int
import com.kbs.murkaengine.editor.util.objects
import com.kbs.murkaengine.editor.util.str
import com.kbs.murkaengine.editor.util.strings

/** The error that stopped a run (murka-android `error_report.rs`). */
data class ErrorReport(
    val file: String,
    val line: Int,
    val col: Int,
    val message: String,
    val hints: List<String>,
    val trace: List<TraceEntry>,
    val errors: Int,
    val text: String,
) {
    data class TraceEntry(val file: String, val line: Int, val function: String)

    companion object {
        fun parse(json: String): ErrorReport? = try {
            @Suppress("UNCHECKED_CAST")
            val o = MiniJson.parse(json) as? Map<String, Any?>
            o?.let {
                ErrorReport(
                    file = it.str("file"),
                    line = it.int("line"),
                    col = it.int("col"),
                    message = it.str("message"),
                    hints = it.strings("hints"),
                    trace = it.objects("trace").map { t -> TraceEntry(t.str("file"), t.int("line"), t.str("function")) },
                    errors = it.int("errors"),
                    text = it.str("text"),
                )
            }
        } catch (_: MiniJson.ParseException) {
            null
        }
    }
}

enum class ConsoleKind { Print, Info, Warning, Error }

/** One console line; [file]/[line] are set when it names a place in the project. */
data class ConsoleLine(val kind: ConsoleKind, val text: String, val file: String? = null, val line: Int = 0)

/** What the console shows of one run. */
data class RunOutput(
    val lines: List<ConsoleLine>,
    val error: ErrorReport?,
    /** The game closed normally (an `end` record); false after a crash or while it runs. */
    val ended: Boolean,
    val started: Boolean,
)

/**
 * Reads the run log of an editor run (written by the `:game` process, murka-android
 * `run_log.rs`): `<kind>\t<escaped text>` records.
 */
object RunLogReader {
    fun unescape(text: String): String {
        if ('\\' !in text) return text
        val sb = StringBuilder(text.length)
        var i = 0
        while (i < text.length) {
            val c = text[i]
            if (c == '\\' && i + 1 < text.length) {
                when (text[i + 1]) {
                    'n' -> sb.append('\n')
                    'r' -> sb.append('\r')
                    't' -> sb.append('\t')
                    '\\' -> sb.append('\\')
                    else -> sb.append(text[i + 1])
                }
                i += 2
            } else {
                sb.append(c)
                i++
            }
        }
        return sb.toString()
    }

    private val place = Regex("""^(.+?):(\d+):(\d+): (?:runtime error|error|warning|note): """)

    /**
     * The kind of an engine message by the English severity label the engine always keeps in
     * front of a (possibly translated) text: `error:`, `runtime error:`, `warning:`, also after
     * a position (`main.murka:3:9: runtime error: ...`). The words of the text itself are not
     * looked at (Russian and Ukrainian messages have no English "error" in them). The same rule
     * as murka-android `logcat.rs` `priority_of`; a warning wins over an error in one message.
     */
    fun kindOf(message: String): ConsoleKind {
        val lines = message.lines()
        return when {
            lines.any { it.startsWith("warning:") || it.contains(": warning:") } -> ConsoleKind.Warning
            lines.any {
                it.startsWith("error:") || it.startsWith("runtime error:") ||
                    it.contains(": error:") || it.contains(": runtime error:")
            } -> ConsoleKind.Error
            else -> ConsoleKind.Info
        }
    }

    fun parse(log: String): RunOutput {
        val lines = ArrayList<ConsoleLine>()
        val printed = StringBuilder()
        var error: ErrorReport? = null
        var ended = false
        var started = false

        fun flushPrinted(all: Boolean) {
            if (printed.isEmpty()) return
            val text = printed.toString()
            val cut = if (all) text.length else text.lastIndexOf('\n') + 1
            if (cut <= 0) return
            text.substring(0, cut).removeSuffix("\n").split('\n').forEach { lines += ConsoleLine(ConsoleKind.Print, it) }
            printed.setLength(0)
            printed.append(text.substring(cut))
        }

        for (record in log.split('\n')) {
            if (record.isEmpty()) continue
            val tab = record.indexOf('\t')
            val kind = if (tab < 0) record else record.substring(0, tab)
            val text = if (tab < 0) "" else unescape(record.substring(tab + 1))
            when (kind) {
                "start" -> started = true
                "out" -> {
                    printed.append(text)
                    flushPrinted(all = false)
                }
                "log" -> {
                    flushPrinted(all = true)
                    val k = kindOf(text)
                    for (l in text.trimEnd('\n').split('\n')) {
                        val m = place.find(l)
                        val at = m?.groupValues?.get(2)?.toIntOrNull()
                        lines += if (m != null && at != null) {
                            ConsoleLine(k, l, m.groupValues[1], at)
                        } else {
                            ConsoleLine(k, l)
                        }
                    }
                }
                "error" -> error = ErrorReport.parse(text) ?: error
                "end" -> ended = true
            }
        }
        flushPrinted(all = true)
        return RunOutput(lines, error, ended, started)
    }
}
