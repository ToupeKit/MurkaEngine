package com.kbs.murkaengine.player.core

import android.content.res.AssetManager

/**
 * The natives of libmurka.so (engine/crates/murka-android/src/android/jni.rs), registered by
 * the library's JNI_OnLoad. A player is a handle (a native pointer, 0 = none).
 *
 * Threading (docs/ARCHITECTURE.md §5): every call with a handle, and [create] too, runs on
 * GLSurfaceView's GL thread. Errors and Rust panics arrive as [RuntimeException].
 */
object NativeBridge {
    init {
        System.loadLibrary("murka")
    }

    /** [drawFrame] results. */
    const val FRAME_RUNNING = 0
    const val FRAME_EXIT = 1
    const val FRAME_STOPPED = 2

    /** [orientation] results. */
    const val ORIENTATION_PORTRAIT = 0
    const val ORIENTATION_LANDSCAPE = 1

    /**
     * Opens the game packed in `assets/game/` (with its index `assets/game.index`).
     * [device] is `[model, manufacturer, osVersion, cpu]`.
     */
    @JvmStatic
    external fun create(
        assets: AssetManager,
        saveDir: String,
        device: Array<String>,
        ramMb: Long,
        dpi: Float,
        editorRun: Boolean,
    ): Long

    @JvmStatic external fun orientation(handle: Long): Int

    @JvmStatic external fun fpsLimit(handle: Long): Int

    /** A new EGL context is current (first start or after the context was lost). */
    @JvmStatic external fun surfaceCreated(handle: Long)

    @JvmStatic external fun surfaceChanged(handle: Long, width: Int, height: Int)

    @JvmStatic external fun surfaceDestroyed(handle: Long)

    /** Runs and draws one frame; returns FRAME_RUNNING, FRAME_EXIT or FRAME_STOPPED. */
    @JvmStatic external fun drawFrame(handle: Long): Int

    @JvmStatic external fun pause(handle: Long)

    @JvmStatic external fun resume(handle: Long)

    /** Whether the game handled Back (until input arrives in M8: never). */
    @JvmStatic external fun back(handle: Long): Boolean

    /** Flushes saves and frees the player; the handle is invalid afterwards. */
    @JvmStatic external fun destroy(handle: Long)
}
