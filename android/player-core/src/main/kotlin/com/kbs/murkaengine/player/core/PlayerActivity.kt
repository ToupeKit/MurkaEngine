package com.kbs.murkaengine.player.core

import android.app.Activity
import android.app.ActivityManager
import android.content.pm.ActivityInfo
import android.graphics.Color
import android.graphics.Typeface
import android.os.Build
import android.os.Bundle
import android.util.TypedValue
import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager
import android.widget.ScrollView
import android.widget.TextView
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import java.io.File

/** What the native player is started with. */
class PlayerOptions(
    val saveDir: String,
    /** `[model, manufacturer, osVersion, cpu]` for `device.*` and `hardware.cpu`. */
    val device: Array<String>,
    val ramMb: Long,
    val dpi: Float,
    /** Editor runs stop at the first script error and limit script calls to 5 s. */
    val editorRun: Boolean,
)

/**
 * Runs the game packed in the APK's `assets/game/` (docs/ARCHITECTURE.md §13).
 *
 * - Fullscreen and immersive, edge to edge and into display cutouts; the screen stays on.
 * - Rotation, resizing and multi-window do not recreate the activity (the manifest lists
 *   them in `configChanges`); the surface just changes size. The orientation is locked to
 *   the project's (`display.orientation` in project.mproj) at run time as well, for hosts
 *   whose manifest cannot know it (the editor's game process).
 * - Back: a running game gets it (`input(event)` key "back" and `func back()`) and never closes
 *   by itself, only through `game.exit`; without a running game the activity finishes at once.
 *   The app stays leavable through Home and recents.
 *
 * Apps declare it in their manifest with the fully qualified name
 * `com.kbs.murkaengine.player.core.PlayerActivity`. Intent extra [EXTRA_EDITOR_RUN] (Boolean)
 * selects editor-run error handling.
 */
open class PlayerActivity : Activity() {

    private var gameView: GameView? = null
    private var backCallback: Any? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        drawIntoCutouts()
        val view = GameView(this, options())
        gameView = view
        setContentView(view)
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
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        // Before Android 11 the immersive flags are cleared when a dialog or the shade shows.
        if (hasFocus) hideSystemBars()
    }

    @Deprecated("Back before Android 13; later OnBackInvokedCallback is used")
    override fun onBackPressed() {
        val view = gameView
        if (view != null) view.backPressed() else finish()
    }

    /** Locks the screen to the game's orientation (180° turns stay allowed). */
    fun applyOrientation(orientation: Int) {
        val wanted = if (orientation == NativeBridge.ORIENTATION_LANDSCAPE) {
            ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        } else {
            ActivityInfo.SCREEN_ORIENTATION_SENSOR_PORTRAIT
        }
        if (requestedOrientation != wanted) requestedOrientation = wanted
    }

    /** The game could not be opened (a broken package): shows why instead of the game. */
    fun showError(message: String) {
        val text = TextView(this).apply {
            text = "The game cannot start:\n\n$message"
            setTextColor(Color.WHITE)
            setBackgroundColor(Color.rgb(0x1d, 0x2b, 0x3a))
            typeface = Typeface.MONOSPACE
            setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f)
            val pad = (24 * resources.displayMetrics.density).toInt()
            setPadding(pad, pad, pad, pad)
        }
        setContentView(ScrollView(this).apply { addView(text) })
    }

    private fun options(): PlayerOptions {
        val saves = File(filesDir, "saves")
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
            editorRun = intent?.getBooleanExtra(EXTRA_EDITOR_RUN, false) ?: false,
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
            val callback = OnBackInvokedCallback {
                val view = gameView
                if (view != null) view.backPressed() else finish()
            }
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

    companion object {
        /** Boolean extra: run with editor-run error handling (stop at the first error). */
        const val EXTRA_EDITOR_RUN = "com.kbs.murkaengine.EDITOR_RUN"
    }
}
