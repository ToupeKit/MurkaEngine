package com.kbs.murkaengine.editor

import android.graphics.Color
import android.os.Bundle
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.appcompat.app.AppCompatActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kbs.murkaengine.editor.engine.EngineBridge
import com.kbs.murkaengine.editor.settings.AppLocale
import com.kbs.murkaengine.editor.settings.AppSettings
import com.kbs.murkaengine.editor.settings.LocalAppSettings
import com.kbs.murkaengine.editor.ui.EditorApp
import com.kbs.murkaengine.editor.ui.theme.MurkaTheme
import com.kbs.murkaengine.editor.ui.theme.isDark

/**
 * The editor's only activity. The launcher reaches it through one of the icon aliases
 * (`LauncherSaturnStars`, `LauncherSaturn`, `LauncherKitten`, `LauncherVolumetric` in the manifest).
 */
class MainActivity : AppCompatActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        // AppCompatActivity (not ComponentActivity): it applies the per-app language before
        // Android 13. The language itself is set up in EditorApplication (AppLocale.init).
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        // A language change recreates the activity (also one made in the system's per-app
        // language screen): the engine's messages follow it.
        EngineBridge.setLanguage(AppLocale.code)
        val app = application as EditorApplication
        setContent {
            val settings by app.settings.settings.collectAsStateWithLifecycle<AppSettings?>(initialValue = null)
            val current = settings ?: return@setContent
            val dark = current.isDark()
            // The app's own theme (not the system's) decides the color of the status bar icons.
            LaunchedEffect(dark) {
                val style = if (dark) {
                    SystemBarStyle.dark(Color.TRANSPARENT)
                } else {
                    SystemBarStyle.light(Color.TRANSPARENT, Color.TRANSPARENT)
                }
                enableEdgeToEdge(statusBarStyle = style, navigationBarStyle = style)
            }
            CompositionLocalProvider(LocalAppSettings provides current) {
                MurkaTheme(current) {
                    EditorApp(app)
                }
            }
        }
    }

    override fun onStop() {
        super.onStop()
        // The app may be closed in the background without asking: keep unsaved texts safe.
        (application as EditorApplication).autosaveAll()
    }
}
