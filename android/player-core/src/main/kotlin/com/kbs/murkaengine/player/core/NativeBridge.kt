package com.kbs.murkaengine.player.core

import android.content.res.AssetManager

/**
 * The natives of libmurka.so (engine/crates/murka-android/src/android/jni.rs), registered by
 * the library's JNI_OnLoad. A player is a handle (a native pointer, 0 = none). The editor
 * uses the same library ([checkProject], game export [exportRun]). Every external declared
 * here must exist in libmurka.so's RegisterNatives table and the other way round, so the
 * player template (R8 keeps these natives, consumer-rules.pro) always matches the library.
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

    /** `display.orientation = "auto"`: the game turns with the phone. */
    const val ORIENTATION_AUTO = 2

    /**
     * Opens the game packed in `assets/game/` (with its index `assets/game.index`).
     * [device] is `[model, manufacturer, osVersion, cpu]`. [physicsDebug] draws the
     * collision outlines (editor runs only; the engine ignores it otherwise).
     */
    @JvmStatic
    external fun create(
        assets: AssetManager,
        saveDir: String,
        device: Array<String>,
        ramMb: Long,
        dpi: Float,
        editorRun: Boolean,
        physicsDebug: Boolean,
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
        physicsDebug: Boolean,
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

    // ---- scene editor (docs/scene-editor.md §5.3) ----------------------------------------

    /**
     * Editor function (any thread, no handle): runs the scene editor's edit operation [op]
     * (data syntax) on [scene] of the project in [projectDir], with [texts] standing in for
     * the files at [paths]. Returns `{"ok":true,"files":{...}}` or `{"ok":false,...}`.
     */
    @JvmStatic
    external fun sceneEdit(projectDir: String, paths: Array<String>, texts: Array<String>, scene: String, op: String): String

    /** Editor function (any thread): where the project uses the object name [name]. */
    @JvmStatic
    external fun sceneUses(projectDir: String, paths: Array<String>, texts: Array<String>, scene: String, name: String): String

    /**
     * The scene preview of the project in [projectDir] (a handle). This and every other
     * `preview*` call run on the preview's GL thread.
     */
    @JvmStatic external fun previewCreate(assets: AssetManager, projectDir: String): Long

    /** A new EGL context is current (a second call: the old one was lost). */
    @JvmStatic external fun previewSurfaceCreated(handle: Long)

    @JvmStatic external fun previewSurfaceChanged(handle: Long, width: Int, height: Int)

    /** Reads [scene] with the unsaved [texts], rebuilds the preview; the scene document JSON. */
    @JvmStatic
    external fun previewLoad(handle: Long, paths: Array<String>, texts: Array<String>, scene: String): String

    /** Draws object [index] at a temporary box (a drag), without touching any text. */
    @JvmStatic
    external fun previewOverride(handle: Long, index: Int, x: Double, y: Double, w: Double, h: Double, rotation: Double)

    @JvmStatic external fun previewClearOverride(handle: Long)

    /** Forgets decoded pictures and fonts (after an import or a change on disk). */
    @JvmStatic external fun previewReloadFiles(handle: Long)

    /** Draws with the editor view: [cx], [cy] in game pixels, [s] screen pixels per game pixel. */
    @JvmStatic external fun previewDraw(handle: Long, cx: Double, cy: Double, s: Double)

    /** Frees the preview; the handle is invalid afterwards. */
    /** The grid drawn under the scene (step 0 = none); colors are ARGB ints. */
    @JvmStatic external fun previewSetGrid(
        handle: Long,
        step: Double,
        base: Double,
        weak: Int,
        strong: Int,
        axis: Int,
        linePx: Double,
        axisPx: Double,
    )

    @JvmStatic external fun previewDestroy(handle: Long)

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
     * activity should close now (also in editor runs when the game has no `func back()`).
     */
    @JvmStatic external fun back(handle: Long): Boolean

    /** Flushes saves and frees the player; the handle is invalid afterwards. */
    @JvmStatic external fun destroy(handle: Long)

    // ---- collision editor (docs/collision-editor.md §7) ----------------------------------

    /**
     * Editor function (any thread, no handle): the collision document JSON (§7.1) of a
     * `.mcol` [text]; its picture is looked up in [projectDir].
     */
    @JvmStatic external fun collisionRead(projectDir: String, text: String): String

    /**
     * Editor function (any thread): the editor's [model] (`.mcol` text) as canonical text with
     * its analysis, `{"ok":true,"text":...,"pieces":...,"problems":...}`, or
     * `{"ok":false,"message":...,"hints":[...]}`.
     */
    @JvmStatic external fun collisionWrite(projectDir: String, model: String): String

    /** Editor function (any thread): the pieces and problems of [model] (during drags). */
    @JvmStatic external fun collisionAnalyze(model: String): String

    /**
     * Decodes and traces [picture] of [projectDir] once (a handle); throws
     * [RuntimeException] with the reason when it cannot. Calls of one handle must not overlap.
     */
    @JvmStatic external fun collisionTraceOpen(projectDir: String, picture: String): Long

    /** The outlines and pieces at [detail] (0..100): `{"outlines":...,"points":n,"pieces":...}`. */
    @JvmStatic external fun collisionTrace(handle: Long, detail: Int): String

    /** Frees a trace handle; it is invalid afterwards. */
    @JvmStatic external fun collisionTraceClose(handle: Long)

    // ---- game export (docs/export.md §13.1) -----------------------------------------------

    /** [exportProgress] stages (`stage * 10000 + permille`). */
    const val EXPORT_STAGE_STARTING = 0
    const val EXPORT_STAGE_PACKING = 1
    const val EXPORT_STAGE_ENGINE = 2
    const val EXPORT_STAGE_SIGNING = 3
    const val EXPORT_STAGE_DONE = 4

    /** Editor function: a handle for one export (progress + cancel flag); close it with [exportClose]. */
    @JvmStatic external fun exportCreate(): Long

    /**
     * Editor function (blocks; a background thread): builds the APK described by [request]
     * (an `mexport 1` data document) and signs it. The passwords are only read; the caller
     * wipes the arrays afterwards. Returns `{"ok":true,"output":...}` or
     * `{"ok":false,"kind":...,"message":...,"hints":[...]}`.
     */
    @JvmStatic
    external fun exportRun(handle: Long, request: String, storePassword: CharArray?, keyPassword: CharArray?): String

    /** Any thread, while [exportRun] runs: `stage * 10000 + permille`. */
    @JvmStatic external fun exportProgress(handle: Long): Int

    /** Any thread: asks the running export to stop (it answers kind "cancelled"). */
    @JvmStatic external fun exportCancel(handle: Long)

    /** Frees the handle after [exportRun] returned; it is invalid afterwards. */
    @JvmStatic external fun exportClose(handle: Long)

    /** Editor function (any thread): the keys of the key file at [path], as JSON. */
    @JvmStatic external fun keystoreInspect(path: String, password: CharArray): String

    /**
     * Editor function (any thread, takes seconds): makes an RSA 2048 key with a self-signed
     * certificate `CN=<name>` valid for [days] days, written as PKCS#12 to [path] (never over
     * an existing file). Returns the new file's keys as JSON, or the error.
     */
    @JvmStatic
    external fun keystoreCreate(path: String, password: CharArray, alias: String, name: String, days: Int): String

    /**
     * The language of the engine's messages (compile and run-time errors, hints) in this
     * process: `en`, `ru` or `uk` (anything else is English), docs/m15.1.md §10.2. Every
     * process that loads libmurka.so sets it itself: the editor at start and after a language
     * change, the :game process from [PlayerActivity.EXTRA_LANGUAGE]. Any thread.
     */
    @JvmStatic external fun setLanguage(code: String)

    /**
     * The code of the engine's message language in this process: an exported game's is the
     * editor's language at export time (stored in `assets/game.index`), known after [create].
     */
    @JvmStatic external fun language(): String
}
