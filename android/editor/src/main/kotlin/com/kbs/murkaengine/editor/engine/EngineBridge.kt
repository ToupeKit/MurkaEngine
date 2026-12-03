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
}
