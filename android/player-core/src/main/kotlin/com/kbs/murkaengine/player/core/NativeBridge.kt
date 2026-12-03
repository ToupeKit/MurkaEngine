package com.kbs.murkaengine.player.core

import android.content.res.AssetManager

/**
 * The natives of libmurka.so (engine/crates/murka-android/src/android/jni.rs), registered by
 * the library's JNI_OnLoad. A player is a handle (a native pointer, 0 = none). The editor
 * uses the same library ([checkProject]).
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

    /** [touch] phases. */
    const val TOUCH_DOWN = 0
    const val TOUCH_MOVE = 1
    const val TOUCH_UP = 2
    const val TOUCH_CANCEL = 3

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

    /**
     * Opens the project in the folder [projectDir] (editor runs: the project itself or its
     * run mirror). [assets] still gives the engine's default font. [logFile] ("" = none)
     * receives the run log the editor reads afterwards (murka-android `run_log.rs`).
     */
    @JvmStatic
    external fun createFromDir(
        assets: AssetManager,
        projectDir: String,
        saveDir: String,
        logFile: String,
        device: Array<String>,
        ramMb: Long,
        dpi: Float,
        editorRun: Boolean,
    ): Long

    /**
     * The error that stopped the game, as JSON (`file`, `line`, `col`, `message`, `hints`,
     * `trace`, `errors`, `text`), or "" while no error stopped it.
     */
    @JvmStatic external fun errorReport(handle: Long): String

    /**
     * Editor function (any thread, no handle): checks the project in [projectDir] like
     * `murka check`, with [texts] standing in for the files at [paths] (unsaved editor
     * texts). Returns the diagnostics as JSON (murka-core `CheckReport::to_json`).
     */
    @JvmStatic external fun checkProject(projectDir: String, paths: Array<String>, texts: Array<String>): String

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

    /**
     * One pointer of a touch event: [phase] is a TOUCH_* constant, [id] the pointer id,
     * [x]/[y] view pixels. The game sees it in its next frame.
     */
    @JvmStatic external fun touch(handle: Long, phase: Int, id: Int, x: Float, y: Float)

    /** A key went down (`KeyEvent.getKeyCode()`); keys the engine has no name for are ignored. */
    @JvmStatic external fun key(handle: Long, keyCode: Int)

    /**
     * Back: `true` while a game runs (it handles Back through `func back()`, or ignores
     * it; the system must not finish the activity); `false` when no game runs, and the
     * activity should close now.
     */
    @JvmStatic external fun back(handle: Long): Boolean

    /** Flushes saves and frees the player; the handle is invalid afterwards. */
    @JvmStatic external fun destroy(handle: Long)
}
