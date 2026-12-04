package com.kbs.murkaengine.editor.engine

import kotlinx.coroutines.delay

/**
 * Reads the run log after a run. Android resumes the editor before the game activity's
 * `onDestroy` writes the "end" record, so a log that started but did not end is not a crash
 * yet: wait until the `:game` process is gone (or [timeoutMs] passed) and read again. Only a
 * log still without "end" after that is a crash.
 *
 * [read] returns the log text or null; [processAlive] tells whether the game process still runs.
 */
suspend fun readRunLogSettled(
    read: () -> String?,
    processAlive: () -> Boolean,
    pollMs: Long = 100,
    timeoutMs: Long = 5000,
    sleep: suspend (Long) -> Unit = { delay(it) },
): String? {
    var waited = 0L
    while (true) {
        val text = read() ?: return null
        val out = RunLogReader.parse(text)
        val open = out.started && !out.ended && out.error == null
        if (!open) return text
        if (!processAlive()) return read() ?: text // the process died: this is the final log
        if (waited >= timeoutMs) return text
        sleep(pollMs)
        waited += pollMs
    }
}
