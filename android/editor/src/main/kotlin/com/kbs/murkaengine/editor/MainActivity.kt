package com.kbs.murkaengine.editor

import android.graphics.Color
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.kbs.murkaengine.editor.settings.AppSettings
import com.kbs.murkaengine.editor.settings.LocalAppSettings
import com.kbs.murkaengine.editor.ui.EditorApp
import com.kbs.murkaengine.editor.ui.theme.MurkaTheme
import com.kbs.murkaengine.editor.ui.theme.isDark

/**
 * The editor's only activity. The launcher reaches it through one of the icon aliases
 * (`LauncherSaturn`, `LauncherKitten`, `LauncherVolumetric` in the manifest).
 */
class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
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
