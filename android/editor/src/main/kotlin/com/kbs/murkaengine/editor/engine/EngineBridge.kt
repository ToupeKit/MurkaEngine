package com.kbs.murkaengine.editor.engine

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
                CheckResult.failed("the engine library is missing: ${e.message}")
            } catch (e: ExceptionInInitializerError) {
                CheckResult.failed("the engine library cannot be loaded: ${e.cause?.message ?: e.message}")
            } catch (e: NoClassDefFoundError) {
                CheckResult.failed("the engine library cannot be loaded: ${e.message}")
            } catch (e: RuntimeException) {
                CheckResult.failed(e.message ?: e.toString())
            }
        }
    }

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
        failure("the engine library is missing: ${e.message}")
    } catch (e: ExceptionInInitializerError) {
        failure("the engine library cannot be loaded: ${e.cause?.message ?: e.message}")
    } catch (e: NoClassDefFoundError) {
        failure("the engine library cannot be loaded: ${e.message}")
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

    /** A picture traced once by [collisionTraceOpen]: a handle, or why there is none. */
    class TraceOpen(val handle: Long, val error: String?)

    /**
     * Decodes and traces [picture] of [projectDir] (pass `WorkspaceSession.rustProjectDir()`).
     * The handle must be closed with [collisionTraceClose] (when the Auto sheet closes and in
     * `onCleared`).
     */
    suspend fun collisionTraceOpen(projectDir: File, picture: String): TraceOpen = collisionLock.withLock {
        withContext(Dispatchers.Default) {
            try {
                TraceOpen(NativeBridge.collisionTraceOpen(projectDir.absolutePath, picture), null)
            } catch (e: UnsatisfiedLinkError) {
                TraceOpen(0L, "the engine library is missing: ${e.message}")
            } catch (e: ExceptionInInitializerError) {
                TraceOpen(0L, "the engine library cannot be loaded: ${e.cause?.message ?: e.message}")
            } catch (e: NoClassDefFoundError) {
                TraceOpen(0L, "the engine library cannot be loaded: ${e.message}")
            } catch (e: RuntimeException) {
                TraceOpen(0L, e.message ?: e.toString())
            }
        }
    }

    /** The outlines and pieces of an open trace at [detail] (0..100), as raw JSON. */
    suspend fun collisionTrace(handle: Long, detail: Int): String = collisionLock.withLock {
        withContext(Dispatchers.Default) {
            native { NativeBridge.collisionTrace(handle, detail.coerceIn(0, 100)) }
        }
    }

    /** Frees a trace handle (0 is ignored); the caller forgets its copy. */
    suspend fun collisionTraceClose(handle: Long) {
        if (handle == 0L) return
        collisionLock.withLock {
            withContext(Dispatchers.Default) {
                native {
                    NativeBridge.collisionTraceClose(handle)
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
}
