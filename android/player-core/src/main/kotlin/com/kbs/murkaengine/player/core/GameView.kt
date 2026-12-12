package com.kbs.murkaengine.player.core

import android.annotation.SuppressLint
import android.opengl.GLES30
import android.opengl.GLSurfaceView
import android.os.Build
import android.util.Log
import android.view.KeyEvent
import android.view.MotionEvent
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
    /** FRAME_STOPPED was handled (GL thread). */
    private var stopHandled = false

    init {
        setEGLContextClientVersion(3)
        setEGLConfigChooser(8, 8, 8, 8, 0, 0)
        preserveEGLContextOnPause = true
        setRenderer(this)
        renderMode = RENDERMODE_CONTINUOUSLY
        // Keys (keyboards, gamepads) come to the focused view.
        isFocusable = true
        isFocusableInTouchMode = true
    }

    // ---- input (UI thread → GL thread) ---------------------------------------------------------

    /**
     * Passes each changed pointer to the game on the GL thread (docs/ARCHITECTURE.md §10):
     * DOWN/POINTER_DOWN and UP/POINTER_UP for the pointer of the action, MOVE for every
     * pointer (the latest sample; historical samples are not used in v1), CANCEL lifts all.
     * The event is recycled after this returns, so its values are copied first.
     */
    @SuppressLint("ClickableViewAccessibility") // a game surface has no click semantics
    override fun onTouchEvent(event: MotionEvent): Boolean {
        val phase = when (event.actionMasked) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> NativeBridge.TOUCH_DOWN
            MotionEvent.ACTION_MOVE -> NativeBridge.TOUCH_MOVE
            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> NativeBridge.TOUCH_UP
            MotionEvent.ACTION_CANCEL -> NativeBridge.TOUCH_CANCEL
            else -> return super.onTouchEvent(event)
        }
        val indices = if (phase == NativeBridge.TOUCH_MOVE) {
            0 until event.pointerCount
        } else {
            event.actionIndex..event.actionIndex
        }
        val count = indices.count()
        val ids = IntArray(count)
        val xs = FloatArray(count)
        val ys = FloatArray(count)
        for ((n, i) in indices.withIndex()) {
            ids[n] = event.getPointerId(i)
            xs[n] = event.getX(i)
            ys[n] = event.getY(i)
        }
        queueEvent {
            if (handle != 0L) {
                native("touch") { for (n in 0 until count) NativeBridge.touch(handle, phase, ids[n], xs[n], ys[n]) }
            }
        }
        return true
    }

    /** Keyboard and gamepad keys the engine has names for (Back has its own path). */
    override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
        if (!isGameKey(keyCode)) return super.onKeyDown(keyCode, event)
        if (event.repeatCount == 0) {
            queueEvent { if (handle != 0L) native("key") { NativeBridge.key(handle, keyCode) } }
        }
        return true
    }

    override fun onKeyUp(keyCode: Int, event: KeyEvent): Boolean =
        if (isGameKey(keyCode)) true else super.onKeyUp(keyCode, event)

    /** Mirrors `key_name` in murka-android's host.rs; volume, Back, Home stay with the system. */
    private fun isGameKey(keyCode: Int): Boolean = when (keyCode) {
        in KeyEvent.KEYCODE_0..KeyEvent.KEYCODE_9,
        in KeyEvent.KEYCODE_A..KeyEvent.KEYCODE_Z,
        KeyEvent.KEYCODE_DPAD_UP, KeyEvent.KEYCODE_DPAD_DOWN,
        KeyEvent.KEYCODE_DPAD_LEFT, KeyEvent.KEYCODE_DPAD_RIGHT,
        KeyEvent.KEYCODE_DPAD_CENTER, KeyEvent.KEYCODE_SPACE, KeyEvent.KEYCODE_ENTER -> true
        else -> false
    }

    // ---- GLSurfaceView.Renderer (GL thread) --------------------------------------------------

    override fun onSurfaceCreated(gl: GL10?, config: EGLConfig?) {
        if (handle == 0L && !stopped) {
            try {
                val dir = options.projectDir
                handle = if (dir != null) {
                    NativeBridge.createFromDir(
                        activity.assets,
                        dir,
                        options.saveDir,
                        options.logFile ?: "",
                        options.device,
                        options.ramMb,
                        options.dpi,
                        options.editorRun,
                        options.physicsDebug,
                    )
                } else {
                    NativeBridge.create(
                        activity.assets,
                        options.saveDir,
                        options.device,
                        options.ramMb,
                        options.dpi,
                        options.editorRun,
                        options.physicsDebug,
                    )
                }
            } catch (e: RuntimeException) {
                fail("the game cannot start", e)
                return
            } catch (e: LinkageError) {
                // libmurka.so cannot be loaded (a broken package): say so instead of crashing.
                fail("the engine library cannot be loaded", e)
                return
            }
            native("orientation") {
                val wanted = NativeBridge.orientation(handle)
                activity.runOnUiThread { activity.applyOrientation(wanted) }
            }
        }
        if (handle != 0L) native("surfaceCreated") { NativeBridge.surfaceCreated(handle) }
    }

    /**
     * The game cannot go on (GL thread): it stops for good and the activity shows [e]'s message.
     * The native player stays until [destroyGame] frees it.
     */
    private fun fail(what: String, e: Throwable) {
        Log.e(TAG, what, e)
        stopped = true
        val message = e.message ?: e.toString()
        activity.runOnUiThread {
            if (options.editorRun) activity.showErrorScreen(null, message) else activity.showError(message)
        }
    }

    /**
     * Runs a native call of a running game (GL thread). An error from libmurka.so (a Rust
     * panic arrives as [RuntimeException]) stops the game with its message on the screen
     * instead of an uncaught exception that would kill the whole process.
     */
    private inline fun native(what: String, call: () -> Unit) {
        if (stopped) return
        try {
            call()
        } catch (e: RuntimeException) {
            fail("NativeBridge.$what failed", e)
        }
    }

    override fun onSurfaceChanged(gl: GL10?, width: Int, height: Int) {
        appliedFrameRate = -1 // the frame rate hint belongs to the (possibly new) Surface
        if (handle != 0L) native("surfaceChanged") { NativeBridge.surfaceChanged(handle, width, height) }
    }

    override fun onDrawFrame(gl: GL10?) {
        if (handle == 0L || stopped) {
            // No game (it failed to open or stopped on an engine error): GLSurfaceView swaps
            // anyway, so show black (the error screen covers it).
            GLES30.glClearColor(0f, 0f, 0f, 1f)
            GLES30.glClear(GLES30.GL_COLOR_BUFFER_BIT)
            return
        }
        native("drawFrame") { frame() }
    }

    private fun frame() {
        when (NativeBridge.drawFrame(handle)) {
            NativeBridge.FRAME_EXIT -> if (!exitPosted) {
                exitPosted = true
                activity.runOnUiThread { activity.finish() }
            }
            // The game stopped with an error: the last frame stays; redraw only on request.
            // Editor runs show the error screen over it (docs/ARCHITECTURE.md §6.4).
            NativeBridge.FRAME_STOPPED -> if (!stopHandled) {
                stopHandled = true
                renderMode = RENDERMODE_WHEN_DIRTY
                if (options.editorRun) {
                    val report = NativeBridge.errorReport(handle)
                    activity.runOnUiThread { activity.showErrorScreen(report, null) }
                }
            }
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
        queueEvent { if (handle != 0L) native("surfaceDestroyed") { NativeBridge.surfaceDestroyed(handle) } }
        super.surfaceDestroyed(holder)
    }

    /** Activity.onPause: game time stops and saves are written, then the GL thread pauses. */
    fun pauseGame() {
        queueEvent { if (handle != 0L) native("pause") { NativeBridge.pause(handle) } }
        onPause()
    }

    /** Activity.onResume. */
    fun resumeGame() {
        onResume()
        queueEvent { if (handle != 0L) native("resume") { NativeBridge.resume(handle) } }
    }

    /**
     * Back: a running game gets it in its next frame (`func back()`) and quits only through
     * `game.exit` (FRAME_EXIT); without a running game the activity closes now. In editor
     * runs the engine also answers `false` when the game has no `func back()`.
     */
    fun backPressed() {
        queueEvent {
            var handled = false
            if (handle != 0L) native("back") { handled = NativeBridge.back(handle) }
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
                } catch (e: RuntimeException) {
                    // Freed or not, the handle is never used again; the activity is going.
                    Log.e(TAG, "NativeBridge.destroy failed", e)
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
