package com.kbs.murkaengine.player.core

import android.annotation.SuppressLint
import android.opengl.GLES30
import android.opengl.GLSurfaceView
import android.os.Build
import android.util.Log
import android.view.Surface
import android.view.SurfaceHolder
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import javax.microedition.khronos.egl.EGLConfig
import javax.microedition.khronos.opengles.GL10

/**
 * The game's surface: a GLSurfaceView with an OpenGL ES 3.0 context (RGBA8888, no depth or
 * stencil) that is kept while the activity is paused when the driver allows it
 * (`preserveEGLContextOnPause`). Its GL thread is the game thread: the native player is
 * created, driven and destroyed there (docs/ARCHITECTURE.md §5, §7.2, §7.5).
 *
 * `onSurfaceCreated` means a new EGL context: the first one, or a replacement after the old
 * one was lost (then the engine rebuilds its GL objects and re-uploads every texture).
 */
@SuppressLint("ViewConstructor")
class GameView(
    private val activity: PlayerActivity,
    private val options: PlayerOptions,
) : GLSurfaceView(activity), GLSurfaceView.Renderer {

    /** Native player handle; only touched on the GL thread. */
    private var handle = 0L
    private var exitPosted = false
    private var stopped = false
    private var appliedFrameRate = -1

    init {
        setEGLContextClientVersion(3)
        setEGLConfigChooser(8, 8, 8, 8, 0, 0)
        preserveEGLContextOnPause = true
        setRenderer(this)
        renderMode = RENDERMODE_CONTINUOUSLY
        // Back, and keys later (M8), come to the view.
        isFocusable = true
        isFocusableInTouchMode = true
    }

    // ---- GLSurfaceView.Renderer (GL thread) --------------------------------------------------

    override fun onSurfaceCreated(gl: GL10?, config: EGLConfig?) {
        if (handle == 0L && !stopped) {
            try {
                handle = NativeBridge.create(
                    activity.assets,
                    options.saveDir,
                    options.device,
                    options.ramMb,
                    options.dpi,
                    options.editorRun,
                )
            } catch (e: RuntimeException) {
                Log.e(TAG, "the game cannot start", e)
                stopped = true
                activity.runOnUiThread { activity.showError(e.message ?: e.toString()) }
                return
            }
            val wanted = NativeBridge.orientation(handle)
            activity.runOnUiThread { activity.applyOrientation(wanted) }
        }
        if (handle != 0L) NativeBridge.surfaceCreated(handle)
    }

    override fun onSurfaceChanged(gl: GL10?, width: Int, height: Int) {
        appliedFrameRate = -1 // the frame rate hint belongs to the (possibly new) Surface
        if (handle != 0L) NativeBridge.surfaceChanged(handle, width, height)
    }

    override fun onDrawFrame(gl: GL10?) {
        if (handle == 0L) {
            // No game (it failed to open): GLSurfaceView swaps anyway, so show black.
            GLES30.glClearColor(0f, 0f, 0f, 1f)
            GLES30.glClear(GLES30.GL_COLOR_BUFFER_BIT)
            return
        }
        when (NativeBridge.drawFrame(handle)) {
            NativeBridge.FRAME_EXIT -> if (!exitPosted) {
                exitPosted = true
                activity.runOnUiThread { activity.finish() }
            }
            // The game stopped with an error: the last frame stays; redraw only on request.
            NativeBridge.FRAME_STOPPED -> renderMode = RENDERMODE_WHEN_DIRTY
        }
        updateFrameRate(NativeBridge.fpsLimit(handle))
    }

    /**
     * Tells the display which frame rate the game wants (`game.fpsLimit`), so a 120 Hz screen
     * can switch to 60 Hz for a 60 fps game (Android 11+). The engine paces frames itself too.
     */
    private fun updateFrameRate(fps: Int) {
        if (fps == appliedFrameRate || Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return
        appliedFrameRate = fps
        val surface: Surface = holder.surface ?: return
        if (!surface.isValid) return
        try {
            surface.setFrameRate(fps.toFloat(), Surface.FRAME_RATE_COMPATIBILITY_DEFAULT)
        } catch (e: IllegalArgumentException) {
            Log.w(TAG, "setFrameRate($fps) refused", e)
        }
    }

    // ---- surface and lifecycle (UI thread) ---------------------------------------------------

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        // Runs on the GL thread before GLSurfaceView releases the EGL surface.
        queueEvent { if (handle != 0L) NativeBridge.surfaceDestroyed(handle) }
        super.surfaceDestroyed(holder)
    }

    /** Activity.onPause: game time stops and saves are written, then the GL thread pauses. */
    fun pauseGame() {
        queueEvent { if (handle != 0L) NativeBridge.pause(handle) }
        onPause()
    }

    /** Activity.onResume. */
    fun resumeGame() {
        onResume()
        queueEvent { if (handle != 0L) NativeBridge.resume(handle) }
    }

    /** Back: the game may use it (M8); otherwise the activity closes. */
    fun backPressed() {
        queueEvent {
            val handled = handle != 0L && NativeBridge.back(handle)
            if (!handled) activity.runOnUiThread { activity.finish() }
        }
    }

    /**
     * Activity.onDestroy: frees the native player on the GL thread and waits for it, so saves
     * are on disk before the process may die. Queued events still run while GLSurfaceView is
     * paused; the thread only ends when the view leaves its window, after onDestroy.
     */
    fun destroyGame() {
        val done = CountDownLatch(1)
        queueEvent {
            if (handle != 0L) {
                try {
                    NativeBridge.destroy(handle)
                } finally {
                    handle = 0L
                }
            }
            done.countDown()
        }
        if (!done.await(DESTROY_TIMEOUT_S, TimeUnit.SECONDS)) {
            Log.w(TAG, "the GL thread did not free the game in time")
        }
    }

    private companion object {
        const val TAG = "Murka"
        const val DESTROY_TIMEOUT_S = 2L
    }
}
