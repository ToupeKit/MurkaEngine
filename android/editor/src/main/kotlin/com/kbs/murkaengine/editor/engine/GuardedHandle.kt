package com.kbs.murkaengine.editor.engine

/**
 * A native handle that other threads may still use while its owner frees it: [use] and
 * [close] exclude each other, and [use] after [close] does nothing (answers null) instead of
 * passing a freed pointer to libmurka.so. [free] runs at most once.
 *
 * The export handle needs it: the progress poll and Cancel run on the main thread while the
 * export finishes and frees the handle on an IO thread.
 */
class GuardedHandle(private val value: Long, private val free: (Long) -> Unit) {
    private var closed = false

    /** The raw value for the owner's own calls, which never overlap [close]. */
    val raw: Long get() = value

    @get:Synchronized
    val isClosed: Boolean get() = closed

    /** Runs [block] with the handle unless it was closed; its result, or null. */
    @Synchronized
    fun <T> use(block: (Long) -> T): T? = if (closed) null else block(value)

    /** Frees the handle (once); later [use] calls do nothing. */
    @Synchronized
    fun close() {
        if (closed) return
        closed = true
        free(value)
    }
}
