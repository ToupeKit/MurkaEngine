package com.kbs.murkaengine.player.core

import android.app.Activity
import android.app.ActivityManager
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.Process
import android.util.TypedValue
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import java.io.File
import org.json.JSONObject

/** What the native player is started with. */
class PlayerOptions(
    val saveDir: String,
    /** `[model, manufacturer, osVersion, cpu]` for `device.*` and `hardware.cpu`. */
    val device: Array<String>,
    val ramMb: Long,
    val dpi: Float,
    /** Editor runs stop at the first script error and limit script calls to 5 s. */
    val editorRun: Boolean,
    /** A project folder to run instead of the packed game (editor runs). */
    val projectDir: String? = null,
    /** The run log file of editor runs (murka-android `run_log.rs`). */
    val logFile: String? = null,
    /** "Run with collision outlines": every physics body's outline is drawn (editor runs). */
    val physicsDebug: Boolean = false,
)

/**
 * The editor-run extras of the starting Intent ([PlayerActivity.EXTRA_EDITOR_RUN] and the
 * others). They are only read when [trusted]: when no other app can start the activity, i.e.
 * the editor's own non-exported declaration in its `:game` process. An exported game declares
 * the activity as its exported launcher, so any app on the phone could start it with these
 * extras: they would point the run log over the game's own files (its saves), move its saves
 * or switch on editor-run behavior. There the extras are ignored and [NONE] is used.
 */
class RunExtras(
    val editorRun: Boolean,
    val projectDir: String?,
    val saveDir: String?,
    val logFile: String?,
    val orientation: String?,
    val physicsDebug: Boolean,
    val language: String?,
) {
    companion object {
        val NONE = RunExtras(false, null, null, null, null, false, null)

        /** Reads the extras through [string] and [flag] only when [trusted]. */
        fun read(trusted: Boolean, string: (String) -> String?, flag: (String) -> Boolean): RunExtras =
            if (!trusted) {
                NONE
            } else {
                RunExtras(
                    editorRun = flag(PlayerActivity.EXTRA_EDITOR_RUN),
                    projectDir = string(PlayerActivity.EXTRA_PROJECT_DIR),
                    saveDir = string(PlayerActivity.EXTRA_SAVE_DIR),
                    logFile = string(PlayerActivity.EXTRA_LOG_FILE),
                    orientation = string(PlayerActivity.EXTRA_ORIENTATION),
                    physicsDebug = flag(PlayerActivity.EXTRA_PHYSICS_DEBUG),
                    language = string(PlayerActivity.EXTRA_LANGUAGE)?.takeIf { it.isNotEmpty() },
                )
            }
    }
}

/**
 * Runs the game packed in the APK's `assets/game/` (docs/ARCHITECTURE.md §13).
 *
 * - Fullscreen and immersive, edge to edge and into display cutouts; the screen stays on.
 * - Rotation, resizing and multi-window do not recreate the activity (the manifest lists
 *   them in `configChanges`); the surface just changes size and the GL context stays. The
 *   orientation is locked to the project's (`display.orientation` in project.mproj) at run
 *   time as well, for hosts whose manifest cannot know it (the editor's game process).
 *   "auto" games use `fullUser`: they follow the phone on all four sides but respect the
 *   rotation lock (docs/m15.1.md §7); the engine reads the current orientation from the
 *   surface size (`screen.orientation`).
 * - Back: a running game gets it (`input(event)` key "back" and `func back()`) and never closes
 *   by itself, only through `game.exit`; without a running game the activity finishes at once.
 *   Editor runs ([EXTRA_EDITOR_RUN], set only by the editor's Run) are the one exception: when
 *   the game defines no `func back()` (checked per press by the engine, `Host::back`), Back
 *   finishes the activity and returns to the editor. Exported games never get that extra.
 *   The app stays leavable through Home and recents.
 *
 * Apps declare it in their manifest with the fully qualified name
 * `com.kbs.murkaengine.player.core.PlayerActivity`. Intent extra [EXTRA_EDITOR_RUN] (Boolean)
 * selects editor-run error handling.
 *
 * Editor runs (the editor declares this activity in its `:game` process,
 * docs/ARCHITECTURE.md §13.1) also pass [EXTRA_PROJECT_DIR] (the folder to run),
 * [EXTRA_SAVE_DIR], [EXTRA_LOG_FILE], [EXTRA_ORIENTATION] and optionally
 * [EXTRA_PHYSICS_DEBUG] (collision outlines). A script error then shows the
 * error screen (message, place, hints, "Back to editor"), and the process ends with the
 * activity, so every run starts in a fresh process. These extras are honored only where the
 * activity is not exported ([RunExtras]); an exported game ignores every extra.
 */
open class PlayerActivity : Activity() {

    private var gameView: GameView? = null
    private var backCallback: Any? = null
    private var root: FrameLayout? = null
    private var errorShown = false
    private var editorRun = false
    private var extras = RunExtras.NONE

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        drawIntoCutouts()
        val starter = intent
        extras = RunExtras.read(
            trusted = starter != null && !isExported(),
            string = { starter?.getStringExtra(it) },
            flag = { starter?.getBooleanExtra(it, false) ?: false },
        )
        val options = options()
        editorRun = options.editorRun
        // The :game process loads its own libmurka.so: the engine's errors of an editor run
        // must be in the editor's language before the game compiles. Exported games have no
        // extra; their language comes from game.index (set by the engine on create).
        extras.language?.let { NativeBridge.setLanguage(it) }
        // The editor knows the project's orientation: lock it before the first frame.
        when (extras.orientation) {
            "landscape" -> applyOrientation(NativeBridge.ORIENTATION_LANDSCAPE)
            "portrait" -> applyOrientation(NativeBridge.ORIENTATION_PORTRAIT)
            "auto" -> applyOrientation(NativeBridge.ORIENTATION_AUTO)
        }
        val view = GameView(this, options)
        gameView = view
        val frame = FrameLayout(this)
        frame.addView(view, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
        root = frame
        setContentView(frame)
        hideSystemBars()
        registerBack()
    }

    override fun onResume() {
        super.onResume()
        gameView?.resumeGame()
    }

    override fun onPause() {
        gameView?.pauseGame()
        super.onPause()
    }

    override fun onDestroy() {
        unregisterBack()
        gameView?.destroyGame()
        gameView = null
        super.onDestroy()
        if (editorRun && isFinishing) {
            // Editor runs own the ":game" process: end it, so the next run starts fresh (no
            // leftover audio threads or native state) and its run log is complete.
            Handler(Looper.getMainLooper()).post { Process.killProcess(Process.myPid()) }
        }
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        // Before Android 11 the immersive flags are cleared when a dialog or the shade shows.
        if (hasFocus) hideSystemBars()
    }

    @Deprecated("Back before Android 13; later OnBackInvokedCallback is used")
    override fun onBackPressed() {
        onBack()
    }

    private fun onBack() {
        val view = gameView
        if (view != null && !errorShown) view.backPressed() else finish()
    }

    /**
     * Locks the screen to the game's orientation (180° turns stay allowed), or for auto games
     * lets it follow the phone (`fullUser`: the user's rotation lock is respected).
     */
    fun applyOrientation(orientation: Int) {
        val wanted = screenOrientationFor(orientation)
        if (requestedOrientation != wanted) requestedOrientation = wanted
    }

    /**
     * The game could not be opened (a broken package) or the engine failed: shows why instead
     * of the game. The text covers the game view, which stays attached so that onDestroy can
     * still free the native player on its GL thread.
     */
    fun showError(message: String) {
        if (errorShown || isFinishing || isDestroyed) return
        errorShown = true
        val text = TextView(this).apply {
            text = "The game cannot start:\n\n$message"
            setTextColor(Color.WHITE)
            setBackgroundColor(Color.rgb(0x1d, 0x2b, 0x3a))
            typeface = Typeface.MONOSPACE
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
            val pad = (24 * resources.displayMetrics.density).toInt()
            setPadding(pad, pad, pad, pad)
        }
        val scroll = ScrollView(this).apply {
            setBackgroundColor(Color.rgb(0x1d, 0x2b, 0x3a))
            isFillViewport = true
            addView(text)
        }
        root?.addView(scroll, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
            ?: setContentView(scroll)
    }

    /**
     * The error screen of editor runs (docs/ARCHITECTURE.md §6.4) over the last frame:
     * [reportJson] is `NativeBridge.errorReport` (message, place, hints, trace), or null with
     * [rawMessage] when the project could not even be opened.
     */
    fun showErrorScreen(reportJson: String?, rawMessage: String?) {
        if (errorShown || isFinishing) return
        errorShown = true
        val dp = resources.displayMetrics.density
        fun px(v: Int) = (v * dp).toInt()
        fun text(value: String, sp: Float, color: Int, mono: Boolean = false, bold: Boolean = false) =
            TextView(this).apply {
                text = value
                setTextColor(color)
                setTextSize(TypedValue.COMPLEX_UNIT_SP, sp)
                typeface = when {
                    mono -> Typeface.MONOSPACE
                    bold -> Typeface.DEFAULT_BOLD
                    else -> Typeface.DEFAULT
                }
                setTextIsSelectable(true)
                setPadding(0, px(6), 0, px(6))
            }
        val onSurface = Color.rgb(0xEC, 0xE6, 0xF0)
        val muted = Color.rgb(0xC9, 0xC2, 0xD3)
        val errorColor = Color.rgb(0xFF, 0xB4, 0xAB)

        val column = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(px(24), px(24), px(24), px(24))
            background = GradientDrawable().apply {
                setColor(Color.rgb(0x2B, 0x29, 0x30))
                cornerRadius = px(28).toFloat()
            }
        }
        column.addView(text(uiString(R.string.murka_error_title), 22f, onSurface, bold = true))
        val report = reportJson?.takeIf { it.isNotBlank() }?.let { runCatching { JSONObject(it) }.getOrNull() }
        if (report != null) {
            val file = report.optString("file")
            val line = report.optInt("line")
            if (file.isNotEmpty() && line > 0) {
                column.addView(text(uiString(R.string.murka_error_location, file, line), 15f, muted))
            }
            column.addView(text(report.optString("message"), 18f, errorColor, bold = true))
            val hints = report.optJSONArray("hints")
            if (hints != null && hints.length() > 0) {
                val lines = (0 until hints.length()).joinToString("\n") { hints.optString(it) }
                column.addView(text(lines, 14f, onSurface, mono = true))
            }
            val trace = report.optJSONArray("trace")
            if (trace != null && trace.length() > 1) {
                column.addView(text(uiString(R.string.murka_error_trace), 14f, muted, bold = true))
                val lines = (0 until trace.length()).joinToString("\n") { i ->
                    val t = trace.getJSONObject(i)
                    "${t.optString("file")}:${t.optInt("line")}  ${t.optString("function")}"
                }
                column.addView(text(lines, 13f, muted, mono = true))
            }
            val more = report.optInt("errors") - 1
            if (more > 0) column.addView(text(uiString(R.string.murka_error_more, more), 14f, muted))
        } else {
            column.addView(text(rawMessage ?: "", 15f, errorColor, mono = true))
        }
        val back = Button(this).apply {
            text = uiString(R.string.murka_error_back)
            isAllCaps = false
            setTextColor(Color.rgb(0x38, 0x1E, 0x72))
            background = GradientDrawable().apply {
                setColor(Color.rgb(0xD0, 0xBC, 0xFF))
                cornerRadius = px(24).toFloat()
            }
            setPadding(px(24), px(12), px(24), px(12))
            setOnClickListener { finish() }
        }
        column.addView(
            back,
            LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT).apply {
                topMargin = px(16)
                gravity = Gravity.END
            },
        )
        val scroll = ScrollView(this).apply {
            setBackgroundColor(Color.argb(0xCC, 0, 0, 0))
            isFillViewport = true
            setPadding(px(24), px(24), px(24), px(24))
            val holder = FrameLayout(this@PlayerActivity)
            holder.addView(
                column,
                FrameLayout.LayoutParams(px(560).coerceAtMost(resources.displayMetrics.widthPixels - px(48)), ViewGroup.LayoutParams.WRAP_CONTENT, Gravity.CENTER),
            )
            addView(holder, ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT))
        }
        root?.addView(scroll, FrameLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT))
            ?: setContentView(scroll)
        back.requestFocus()
    }

    /**
     * Whether other apps may start this activity (an exported game's launcher). Unknown counts
     * as exported, so the editor-run extras are never trusted by mistake.
     */
    private fun isExported(): Boolean = try {
        val info = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            packageManager.getActivityInfo(componentName, PackageManager.ComponentInfoFlags.of(0))
        } else {
            @Suppress("DEPRECATION")
            packageManager.getActivityInfo(componentName, 0)
        }
        info.exported
    } catch (_: PackageManager.NameNotFoundException) {
        true
    }

    private fun options(): PlayerOptions {
        val saves = extras.saveDir?.let(::File) ?: File(filesDir, "saves")
        val cpu = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S &&
            Build.SOC_MODEL.isNotBlank() && Build.SOC_MODEL != Build.UNKNOWN
        ) {
            Build.SOC_MODEL
        } else {
            Build.HARDWARE
        }
        val memory = ActivityManager.MemoryInfo()
        (getSystemService(ACTIVITY_SERVICE) as ActivityManager).getMemoryInfo(memory)
        return PlayerOptions(
            saveDir = saves.absolutePath,
            device = arrayOf(Build.MODEL, Build.MANUFACTURER, Build.VERSION.RELEASE, cpu),
            ramMb = memory.totalMem / (1024 * 1024),
            dpi = physicalDpi(),
            editorRun = extras.editorRun,
            projectDir = extras.projectDir,
            logFile = extras.logFile,
            physicsDebug = extras.physicsDebug,
        )
    }

    /**
     * `screen.dpi`: the physical density. `xdpi`/`ydpi` are the real values, but some
     * devices report nonsense there; then the density bucket (`densityDpi`) is used.
     */
    private fun physicalDpi(): Float {
        val m = resources.displayMetrics
        val physical = (m.xdpi + m.ydpi) / 2f
        val bucket = m.densityDpi.toFloat()
        return if (physical > bucket * 0.5f && physical < bucket * 2f) physical else bucket
    }

    private fun drawIntoCutouts() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            val mode = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
            } else {
                WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
            }
            window.attributes = window.attributes.apply { layoutInDisplayCutoutMode = mode }
        }
    }

    /** Immersive mode: system bars hidden, a swipe from the edge shows them for a while. */
    private fun hideSystemBars() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            // Android 15+ (targetSdk 35+) is always edge to edge; before, opt in.
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.VANILLA_ICE_CREAM) {
                @Suppress("DEPRECATION")
                window.setDecorFitsSystemWindows(false)
            }
            window.insetsController?.let {
                it.hide(WindowInsets.Type.systemBars())
                it.systemBarsBehavior = WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            }
        } else {
            @Suppress("DEPRECATION")
            window.decorView.systemUiVisibility = (
                View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY or
                    View.SYSTEM_UI_FLAG_FULLSCREEN or
                    View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or
                    View.SYSTEM_UI_FLAG_LAYOUT_STABLE or
                    View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION or
                    View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                )
        }
    }

    /**
     * Android 13+: Back arrives through OnBackInvokedCallback (the manifest enables it; with
     * targetSdk 36 on Android 16 onBackPressed and KEYCODE_BACK are not delivered at all).
     */
    private fun registerBack() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            val callback = OnBackInvokedCallback { onBack() }
            onBackInvokedDispatcher.registerOnBackInvokedCallback(
                OnBackInvokedDispatcher.PRIORITY_DEFAULT,
                callback,
            )
            backCallback = callback
        }
    }

    private fun unregisterBack() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            (backCallback as? OnBackInvokedCallback)?.let {
                onBackInvokedDispatcher.unregisterOnBackInvokedCallback(it)
            }
            backCallback = null
        }
    }

    /**
     * A text of the error screen in the editor's language ([EXTRA_LANGUAGE]). The :game
     * process is not an AppCompat one, so before Android 13 it would otherwise show the
     * system's language. An exported game uses the language of the engine's messages, the
     * editor's at export time (docs/m15.1.md §10.2, answer 99c), so the screen and the error
     * in it match.
     */
    private fun uiString(id: Int, vararg args: Any): String {
        val tag = extras.language
            // The library may have failed to load (the error being shown): system language.
            ?: runCatching { NativeBridge.language() }.getOrNull()
        if (tag.isNullOrEmpty()) return getString(id, *args)
        val config = android.content.res.Configuration(resources.configuration)
        config.setLocale(java.util.Locale.forLanguageTag(tag))
        return createConfigurationContext(config).getString(id, *args)
    }

    companion object {
        /**
         * String extra: the editor's language code (`en`, `ru`, `uk`) for the engine's
         * messages and the error screen of editor runs (passed to [NativeBridge.setLanguage]).
         * Absent (exported games): the language stored in the game at export.
         */
        const val EXTRA_LANGUAGE = "com.kbs.murkaengine.LANGUAGE"

        /** Boolean extra: run with editor-run error handling (stop at the first error). */
        const val EXTRA_EDITOR_RUN = "com.kbs.murkaengine.EDITOR_RUN"

        /** String extra: run the project in this folder instead of the packed game. */
        const val EXTRA_PROJECT_DIR = "com.kbs.murkaengine.PROJECT_DIR"

        /** String extra: the folder for `save.data` (default `filesDir/saves`). */
        const val EXTRA_SAVE_DIR = "com.kbs.murkaengine.SAVE_DIR"

        /** String extra: the run log file the editor reads (editor runs). */
        const val EXTRA_LOG_FILE = "com.kbs.murkaengine.LOG_FILE"

        /** String extra: "landscape", "portrait" or "auto", applied before the game opens. */
        const val EXTRA_ORIENTATION = "com.kbs.murkaengine.ORIENTATION"

        /**
         * Boolean extra: "Run with collision outlines" (docs/collision-editor.md §9). Only
         * editor runs honor it; exported games never show the outlines.
         */
        const val EXTRA_PHYSICS_DEBUG = "com.kbs.murkaengine.PHYSICS_DEBUG"
    }
}

/** `ActivityInfo.SCREEN_ORIENTATION_*` for a [NativeBridge.orientation] result. */
fun screenOrientationFor(orientation: Int): Int = when (orientation) {
    NativeBridge.ORIENTATION_LANDSCAPE -> ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
    NativeBridge.ORIENTATION_AUTO -> ActivityInfo.SCREEN_ORIENTATION_FULL_USER
    else -> ActivityInfo.SCREEN_ORIENTATION_SENSOR_PORTRAIT
}
