package com.kbs.murkaengine.editor.ui.scene

import android.annotation.SuppressLint
import android.content.Context
import android.opengl.GLES30
import android.opengl.GLSurfaceView
import android.util.Log
import com.kbs.murkaengine.editor.scene.Box
import com.kbs.murkaengine.editor.scene.PreviewAccess
import com.kbs.murkaengine.editor.scene.SceneView
import com.kbs.murkaengine.player.core.NativeBridge
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import javax.microedition.khronos.egl.EGLConfig
import javax.microedition.khronos.opengles.GL10
import kotlinx.coroutines.CompletableDeferred

/**
 * The scene editor's preview (docs/scene-editor.md §5): the game's own Rust renderer drawing
 * the scene code in a GLSurfaceView of the editor process. Every native call runs on the GL
 * thread ([queueEvent]); results come back through a [CompletableDeferred]. It only draws
 * when asked ([RENDERMODE_WHEN_DIRTY]): after a load, a view change or a drag override.
 *
 * Lifecycle: the native preview is made lazily on the GL thread and freed there before the
 * view leaves the window (the GL thread ends with it). A second `onSurfaceCreated` means the
 * EGL context was lost; the preview then makes its renderer again and re-uploads pictures.
 * The owner forwards the activity's pause/resume ([onPause]/[onResume]).
 */
/** The grid GL draws under the scene: [step] game pixels between lines (0 = none). */
data class PreviewGrid(val step: Double, val base: Double, val weak: Int, val strong: Int, val axis: Int, val linePx: Double, val axisPx: Double)

@SuppressLint("ViewConstructor")
class ScenePreviewView(context: Context, private val projectDir: String) : GLSurfaceView(context), PreviewAccess {
    /** The view to draw with (written on the main thread, read on the GL thread). */
    @Volatile
    var sceneView: SceneView = SceneView(0.0, 0.0, 1.0)

    /** The grid under the scene, or null (written on the main thread). */
    @Volatile
    var grid: PreviewGrid? = null

    /** Called on the main thread after the first frame of a surface is drawn. */
    var onFrameShown: (() -> Unit)? = null

    // GL thread only.
    private var handle = 0L
    private var frameShown = false

    // Set when the view leaves the window: no new native calls start.
    @Volatile
    private var closed = false

    private val pending = java.util.Collections.synchronizedSet(HashSet<CompletableDeferred<Any?>>())

    private val renderer = object : Renderer {
        override fun onSurfaceCreated(gl: GL10?, config: EGLConfig?) {
            frameShown = false
            val h = ensure()
            if (h != 0L) guarded("surfaceCreated") { NativeBridge.previewSurfaceCreated(h) }
        }

        override fun onSurfaceChanged(gl: GL10?, width: Int, height: Int) {
            val h = ensure()
            if (h != 0L) guarded("surfaceChanged") { NativeBridge.previewSurfaceChanged(h, width, height) }
        }

        override fun onDrawFrame(gl: GL10?) {
            val h = handle
            if (h == 0L || closed) {
                GLES30.glClearColor(0f, 0f, 0f, 1f)
                GLES30.glClear(GLES30.GL_COLOR_BUFFER_BIT)
                return
            }
            val v = sceneView
            val g = grid
            guarded("draw") {
                if (g == null) {
                    NativeBridge.previewSetGrid(h, 0.0, 0.0, 0, 0, 0, 0.0, 0.0)
                } else {
                    NativeBridge.previewSetGrid(h, g.step, g.base, g.weak, g.strong, g.axis, g.linePx, g.axisPx)
                }
                NativeBridge.previewDraw(h, v.cx, v.cy, v.s)
            }
            if (!frameShown) {
                frameShown = true
                post { onFrameShown?.invoke() }
            }
        }
    }

    init {
        setEGLContextClientVersion(3)
        // Keeps pictures on the GPU across pause/resume where the device allows it.
        preserveEGLContextOnPause = true
        setRenderer(renderer)
        renderMode = RENDERMODE_WHEN_DIRTY
    }

    /** The native preview, made on first use (GL thread). 0 when it cannot be made. */
    private fun ensure(): Long {
        if (handle == 0L && !closed) {
            handle = try {
                NativeBridge.previewCreate(context.assets, projectDir)
            } catch (e: RuntimeException) {
                Log.e(TAG, "previewCreate failed", e)
                0L
            } catch (e: LinkageError) {
                Log.e(TAG, "the engine library cannot be loaded", e)
                0L
            }
        }
        return handle
    }

    private inline fun guarded(what: String, block: () -> Unit) {
        try {
            block()
        } catch (e: RuntimeException) {
            Log.e(TAG, "preview $what failed", e)
        }
    }

    /** Runs [block] with the native handle on the GL thread; null when the preview is gone. */
    private suspend fun <T> onGl(block: (Long) -> T): T? {
        if (closed) return null
        val result = CompletableDeferred<Any?>()
        pending += result
        try {
            queueEvent {
                val h = ensure()
                try {
                    result.complete(if (h != 0L && !closed) block(h) else null)
                } catch (e: RuntimeException) {
                    Log.e(TAG, "preview call failed", e)
                    result.complete(null)
                }
            }
            @Suppress("UNCHECKED_CAST")
            return result.await() as T?
        } finally {
            pending -= result
        }
    }

    override suspend fun load(texts: Map<String, String>, scene: String): String? {
        val paths = texts.keys.toTypedArray()
        val values = paths.map { texts.getValue(it) }.toTypedArray()
        return onGl { h -> NativeBridge.previewLoad(h, paths, values, scene) }
    }

    override fun setOverride(index: Int, box: Box) {
        if (closed) return
        queueEvent {
            if (handle != 0L) guarded("override") { NativeBridge.previewOverride(handle, index, box.x, box.y, box.w, box.h, box.rotation) }
        }
        requestRender()
    }

    override fun clearOverride() {
        if (closed) return
        queueEvent { if (handle != 0L) guarded("clearOverride") { NativeBridge.previewClearOverride(handle) } }
        requestRender()
    }

    override fun reloadFiles() {
        if (closed) return
        queueEvent { if (handle != 0L) guarded("reloadFiles") { NativeBridge.previewReloadFiles(handle) } }
    }

    override fun redraw() {
        if (!closed) requestRender()
    }

    override fun onAttachedToWindow() {
        closed = false
        super.onAttachedToWindow()
    }

    override fun onDetachedFromWindow() {
        // The GL thread ends in super.onDetachedFromWindow and skips queued events then:
        // free the native preview (and its GL objects, while the context is current) first.
        closed = true
        val done = CountDownLatch(1)
        queueEvent {
            if (handle != 0L) {
                guarded("destroy") { NativeBridge.previewDestroy(handle) }
                handle = 0L
            }
            done.countDown()
        }
        if (!done.await(DESTROY_WAIT_MS, TimeUnit.MILLISECONDS)) Log.w(TAG, "the GL thread did not free the preview in time")
        synchronized(pending) {
            // Callers see "the preview is gone" (null), like after closing.
            pending.forEach { it.complete(null) }
            pending.clear()
        }
        super.onDetachedFromWindow()
    }

    private companion object {
        const val TAG = "MurkaEditor"
        const val DESTROY_WAIT_MS = 1000L
    }
}
