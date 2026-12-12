package com.kbs.murkaengine.editor.engine

import android.util.Log
import com.kbs.murkaengine.editor.util.AppStrings
import com.kbs.murkaengine.editor.R
import com.kbs.murkaengine.player.core.NativeBridge
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/**
 * The editor's calls into libmurka.so (docs/ARCHITECTURE.md §13.2), always off the main
 * thread. The library is loaded on first use; if it cannot be (a broken install), checks
 * report that instead of crashing the editor.
 */
object EngineBridge {
    // One check at a time: a newer request waits for the running one instead of competing
    // with it for the CPU (the caller only wants the latest answer anyway).
    private val lock = Mutex()

    // Scene edits run one at a time, and never wait behind a check.
    private val sceneLock = Mutex()

    // Collision editor calls run one at a time (a trace handle must never be used by two
    // threads at once), and never wait behind a check or a scene edit.
    private val collisionLock = Mutex()

    /**
     * Checks the project in [projectDir] (a real folder: the project, or its run mirror) with
     * [overlays] (project path -> unsaved text) in place of the files on disk.
     */
    suspend fun check(projectDir: File, overlays: Map<String, String>): CheckResult = lock.withLock {
        withContext(Dispatchers.Default) {
            try {
                val paths = overlays.keys.toTypedArray()
                val texts = paths.map { overlays.getValue(it) }.toTypedArray()
                CheckResult.parse(NativeBridge.checkProject(projectDir.absolutePath, paths, texts))
            } catch (e: UnsatisfiedLinkError) {
                CheckResult.failed(AppStrings.get(R.string.engine_library_missing, e.message.orEmpty()))
            } catch (e: ExceptionInInitializerError) {
                CheckResult.failed(AppStrings.get(R.string.engine_library_failed, (e.cause?.message ?: e.message).orEmpty()))
            } catch (e: NoClassDefFoundError) {
                CheckResult.failed(AppStrings.get(R.string.engine_library_failed, e.message.orEmpty()))
            } catch (e: RuntimeException) {
                CheckResult.failed(e.message ?: e.toString())
            }
        }
    }

    /**
     * Hands the editor's language [code] (`en`, `ru`, `uk`: `AppLocale.code`) to the engine's
     * messages (docs/m15.1.md §10.2): at start, before the first check, and after a language
     * change. The only call allowed on the main thread (it loads libmurka.so on first use and
     * only stores the language). A library that cannot load is reported by the first check.
     */
    fun setLanguage(code: String) {
        try {
            NativeBridge.setLanguage(code)
        } catch (e: LinkageError) {
            Log.w(TAG, "engine language not set: ${e.message}")
        } catch (e: RuntimeException) {
            Log.w(TAG, "engine language not set: ${e.message}")
        }
    }

    private const val TAG = "MurkaEditor"

    /** The `{"ok":false}` answer for a call that could not run. */
    private fun failure(message: String): String =
        "{\"ok\":false,\"message\":" + jsonString(message) + ",\"hints\":[]}"

    private fun jsonString(s: String): String = buildString {
        append('"')
        for (c in s) {
            when {
                c == '"' -> append("\\\"")
                c == '\\' -> append("\\\\")
                c < ' ' -> append("\\u%04x".format(c.code))
                else -> append(c)
            }
        }
        append('"')
    }

    private inline fun native(call: () -> String): String = try {
        call()
    } catch (e: UnsatisfiedLinkError) {
        failure(AppStrings.get(R.string.engine_library_missing, e.message.orEmpty()))
    } catch (e: ExceptionInInitializerError) {
        failure(AppStrings.get(R.string.engine_library_failed, (e.cause?.message ?: e.message).orEmpty()))
    } catch (e: NoClassDefFoundError) {
        failure(AppStrings.get(R.string.engine_library_failed, e.message.orEmpty()))
    } catch (e: RuntimeException) {
        failure(e.message ?: e.toString())
    }

    /**
     * The scene editor's edit [op] (docs/scene-editor.md §4.4) on [scene] of the project in
     * [projectDir], with [texts] (path -> text of every open document) over the files.
     * Returns the raw JSON answer (`EditAnswer.parse`).
     */
    suspend fun sceneEdit(projectDir: File, texts: Map<String, String>, scene: String, op: String): String = sceneLock.withLock {
        withContext(Dispatchers.Default) {
            val paths = texts.keys.toTypedArray()
            native { NativeBridge.sceneEdit(projectDir.absolutePath, paths, paths.map { texts.getValue(it) }.toTypedArray(), scene, op) }
        }
    }

    // ---- collision editor (docs/collision-editor.md §7) --------------------------------------

    /**
     * The collision document JSON (§7.1) of the `.mcol` [text]; its picture is looked up in
     * [projectDir] (pass `WorkspaceSession.rustProjectDir()`, which syncs the run mirror of a
     * folder project first). Raw JSON (`status` "ok" / "parseError", or `ok` false).
     */
    suspend fun collisionRead(projectDir: File, text: String): String = collisionLock.withLock {
        withContext(Dispatchers.Default) {
            native { NativeBridge.collisionRead(projectDir.absolutePath, text) }
        }
    }

    /** The editor's [model] (`.mcol` text) as canonical text with its analysis, as raw JSON. */
    suspend fun collisionWrite(projectDir: File, model: String): String = collisionLock.withLock {
        withContext(Dispatchers.Default) {
            native { NativeBridge.collisionWrite(projectDir.absolutePath, model) }
        }
    }

    /** The pieces and problems of [model] (during drags), as raw JSON. */
    suspend fun collisionAnalyze(model: String): String = collisionLock.withLock {
        withContext(Dispatchers.Default) {
            native { NativeBridge.collisionAnalyze(model) }
        }
    }

    /**
     * A picture traced once by [collisionTraceOpen]: a handle, or why there is none. The handle
     * is guarded: a [collisionTrace] that runs after [collisionTraceClose] (the Auto panel
     * closed meanwhile) answers "closed" instead of using freed memory.
     */
    class TraceOpen(val handle: GuardedHandle?, val error: String?)

    /**
     * Decodes and traces [picture] of [projectDir] (pass `WorkspaceSession.rustProjectDir()`).
     * The handle must be closed with [collisionTraceClose] (when the Auto sheet closes and in
     * `onCleared`).
     */
    suspend fun collisionTraceOpen(projectDir: File, picture: String): TraceOpen = collisionLock.withLock {
        withContext(Dispatchers.Default) {
            try {
                val raw = NativeBridge.collisionTraceOpen(projectDir.absolutePath, picture)
                TraceOpen(GuardedHandle(raw, NativeBridge::collisionTraceClose), null)
            } catch (e: UnsatisfiedLinkError) {
                TraceOpen(null, AppStrings.get(R.string.engine_library_missing, e.message.orEmpty()))
            } catch (e: ExceptionInInitializerError) {
                TraceOpen(null, AppStrings.get(R.string.engine_library_failed, (e.cause?.message ?: e.message).orEmpty()))
            } catch (e: NoClassDefFoundError) {
                TraceOpen(null, AppStrings.get(R.string.engine_library_failed, e.message.orEmpty()))
            } catch (e: RuntimeException) {
                TraceOpen(null, e.message ?: e.toString())
            }
        }
    }

    /** The outlines and pieces of an open trace at [detail] (0..100), as raw JSON. */
    suspend fun collisionTrace(handle: GuardedHandle, detail: Int): String = collisionLock.withLock {
        withContext(Dispatchers.Default) {
            native {
                handle.use { NativeBridge.collisionTrace(it, detail.coerceIn(0, 100)) }
                    ?: failure("the trace is closed")
            }
        }
    }

    /** Frees a trace handle (once; a closed one is ignored). */
    suspend fun collisionTraceClose(handle: GuardedHandle) {
        if (handle.isClosed) return
        collisionLock.withLock {
            withContext(Dispatchers.Default) {
                native {
                    handle.close()
                    ""
                }
            }
        }
    }

    /** Where the project uses the object name [name] (`sceneUses`), as raw JSON. */
    suspend fun sceneUses(projectDir: File, texts: Map<String, String>, scene: String, name: String): String = sceneLock.withLock {
        withContext(Dispatchers.Default) {
            val paths = texts.keys.toTypedArray()
            native { NativeBridge.sceneUses(projectDir.absolutePath, paths, paths.map { texts.getValue(it) }.toTypedArray(), scene, name) }
        }
    }

    // ---- game export (docs/export.md §13.1) ---------------------------------------------------

    // One export at a time; key calls (seconds for a new key) never wait behind it.
    private val exportLock = Mutex()
    private val keyLock = Mutex()

    /**
     * A running export's handle, for [exportProgress] and [exportCancel] from other coroutines.
     * Those may run after the export freed the native handle (the poll and Cancel live on the
     * main thread, the export ends on an IO thread): the guard turns them into no-ops then.
     */
    class ExportHandle internal constructor(internal val guard: GuardedHandle)

    /**
     * Runs one export: [onStart] gets the handle (poll [exportProgress], call [exportCancel]),
     * then [request] is built and signed (blocking, on [Dispatchers.IO]). The password arrays
     * are wiped here, whatever happens. Raw JSON answer (`ExportAnswer.parse`).
     */
    suspend fun export(
        request: String,
        storePassword: CharArray?,
        keyPassword: CharArray?,
        onStart: (ExportHandle) -> Unit,
    ): String = exportLock.withLock {
        withContext(Dispatchers.IO) {
            try {
                native {
                    val handle = GuardedHandle(NativeBridge.exportCreate(), NativeBridge::exportClose)
                    try {
                        onStart(ExportHandle(handle))
                        NativeBridge.exportRun(handle.raw, request, storePassword, keyPassword)
                    } finally {
                        handle.close()
                    }
                }
            } finally {
                storePassword?.fill('\u0000')
                keyPassword?.fill('\u0000')
            }
        }
    }

    /** `stage * 10000 + permille` of a running export (0 when it cannot be read). */
    fun exportProgress(handle: ExportHandle): Int = try {
        handle.guard.use { NativeBridge.exportProgress(it) } ?: 0
    } catch (_: RuntimeException) {
        0
    }

    /** Asks the export to stop; nothing happens when it already finished (handle freed). */
    fun exportCancel(handle: ExportHandle) {
        try {
            handle.guard.use { NativeBridge.exportCancel(it) }
        } catch (_: RuntimeException) {
            // Already finished.
        }
    }

    /** The keys of a key file (raw JSON); [password] is wiped here. */
    suspend fun keystoreInspect(file: File, password: CharArray): String = keyLock.withLock {
        withContext(Dispatchers.IO) {
            try {
                native { NativeBridge.keystoreInspect(file.absolutePath, password) }
            } finally {
                password.fill('\u0000')
            }
        }
    }

    /** Makes a new key file (raw JSON with its keys, or the error); [password] is wiped here. */
    suspend fun keystoreCreate(file: File, password: CharArray, alias: String, name: String, days: Int): String = keyLock.withLock {
        withContext(Dispatchers.Default) {
            try {
                native { NativeBridge.keystoreCreate(file.absolutePath, password, alias, name, days) }
            } finally {
                password.fill('\u0000')
            }
        }
    }
}
